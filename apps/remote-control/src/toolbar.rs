//! The viewer's controls: the line's quality ("直连 · 6 ms", a click shows
//! the numbers), switch display, Ctrl+Alt+Del, release keyboard and mouse,
//! 画面 (resolution, frame rate and bitrate, see quality.rs), terminal,
//! full screen, 断开. In a window they sit in the middle of its title bar, which is drawn
//! here along with the minimise, maximise and close buttons (window.rs hands
//! In full screen they move into a floating bar at the top edge that shows for a
//! moment, then slides up into a slim top-edge pill handle; clicking the handle
//! expands the bar (hovering alone never auto-pops it), and dragging the handle
//! horizontally repositions both the handle and the expanded bar along the top edge.
//! It slides back up shortly after the pointer leaves or when clicking the remote
//! screen, and stays down while the numbers or menus are open, input is released,
//! the picture is paused, or once the session has ended.
//!
//! The numbers, the 画面 menu, the tips and the full-screen bar are in a layered window
//! owned by the session window (above it, gone with it), see-through and
//! click-through outside its shapes. It lives on the session window's thread
//! and message loop.

/// The menus for a Mac host, kept apart from the Windows ones.
mod mac_host;

use std::{
    cell::RefCell,
    collections::HashSet,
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
            MonitorFromWindow, ScreenToClient, UpdateWindow,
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
        VDRIVER_INSTALLING, VDRIVER_NOT_INSTALLED, WindowDesc,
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
pub const CAPTION: i32 = 34;
/// A caption button (minimise, maximise, close).
const CAP_W: i32 = 46;
/// Full-screen Apple-style floating Acrylic bar height and top float margin.
const BAR_H: i32 = 36;
const BAR_FLOAT_Y: i32 = 10;
const BAR_BTN_R: i32 = 5;
const BAR_TAB_W: i32 = 56;
const BAR_TAB_H: i32 = 4;
const BAR_TAB_Y: i32 = 4;
const BAR_TAB_PAD_X: i32 = 6;
const BAR_TAB_PAD_B: i32 = 4;
const BAR_TAB_DRAG_THRESHOLD: i32 = 8;
const STATS_W: i32 = 340;
const ROW_H: i32 = 22;
/// The 画面 menu: a row of chips per setting, its name on the left.
const MENU_ROW: i32 = 34;
const MENU_LABEL_W: i32 = 52;
const CHIP_H: i32 = 26;
/// The full-screen bar shows this long when full screen starts.
const FIRST_SHOW: Duration = Duration::from_millis(1500);
/// Goes up this long after the pointer left the expanded bar.
const LINGER: Duration = Duration::from_millis(700);
const TIP_DELAY: Duration = Duration::from_millis(500);
const POP_TIP_DELAY: Duration = Duration::from_millis(220);
const SLIDE: f32 = 0.26;

fn released_note() -> &'static str {
    tr("键鼠已释放，点画面继续", "Input released — click screen to resume")
}

/// What the last button does: a window of its own closes just itself, while the
/// main window ends the view it was opened from.
fn disconnect_label() -> &'static str {
    if window::detached() {
        tr("关闭", "Close")
    } else {
        tr("断开", "Disconnect")
    }
}

const TIMER_ANIMATE: usize = 1;
const TIMER_WATCH: usize = 2;
const WM_APP_UPDATE: u32 = WM_APP + 1;
const WM_APP_FOLLOW: u32 = WM_APP + 2;
const WM_APP_STATS: u32 = WM_APP + 3;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;

const CLOSE_HOT: u32 = 0xc42b1c;
const CLOSE_DOWN: u32 = 0xa82a1c;

/// Theme palette for the session window's title bar, floating Acrylic bar, and popups.
struct Pal {
    bar_bg: u32,
    pop_bg: u32,
    glass_tint: u32,
    glass_bar_a: f32,
    glass_pop_a: f32,
    glass_hover: (u32, f32),
    glass_down: (u32, f32),
    glass_open: (u32, f32),
    glass_sep: (u32, f32),
    glass_chip_bg: (u32, f32),
    glass_chip_hover: (u32, f32),
    glass_disc_bg: (u32, f32),
    glass_disc_hover: (u32, f32),
    glass_disc_down: (u32, f32),
    glass_slider_track: (u32, f32),
    glass_input_bg: (u32, f32),
    glass_input_focus: (u32, f32),
    glass_input_edge: (u32, f32),
    text: u32,
    text2: u32,
    text3: u32,
    sep: u32,
    hover: u32,
    down: u32,
    open: u32,
    chip_bg: u32,
    chip_hover: u32,
    chip_edge: u32,
    chip_on: u32,
    chip_on_hover: u32,
    chip_on_down: u32,
    chip_on_fg: u32,
    chip_on_sub: u32,
    slider_track: u32,
    slider_fill: u32,
    slider_knob: u32,
    slider_knob_drag: u32,
    radio_on: u32,
    radio_off: u32,
    primary: u32,
    primary_hover: u32,
    primary_down: u32,
    link: u32,
    green: u32,
    green_tint: u32,
    green_fg: u32,
    amber: u32,
    amber_tint: u32,
    amber_fg: u32,
    red: u32,
    red_tint: u32,
    red_fg: u32,
    disc_bg: u32,
    disc_hover: u32,
    disc_down: u32,
    disc_fg: u32,
    disc_hover_fg: u32,
    danger_bg: u32,
    danger_hover: u32,
    danger_down: u32,
    input_bg: u32,
    input_focus: u32,
    input_edge: u32,
    tag_host_bg: u32,
    tag_host_fg: u32,
    tag_temp_bg: u32,
    tag_temp_fg: u32,
    tag_auto_bg: u32,
    tag_auto_fg: u32,
}

const PAL_DARK: Pal = Pal {
    bar_bg: 0x1b1d24,
    pop_bg: 0x22252e,
    glass_tint: 0x0b0e17,
    glass_bar_a: 0.16,
    glass_pop_a: 0.24,
    glass_hover: (0xffffff, 0.11),
    glass_down: (0xffffff, 0.07),
    glass_open: (0xffffff, 0.16),
    glass_sep: (0xffffff, 0.09),
    glass_chip_bg: (0xffffff, 0.08),
    glass_chip_hover: (0xffffff, 0.15),
    glass_disc_bg: (0xff453a, 0.22),
    glass_disc_hover: (0xe03b31, 0.94),
    glass_disc_down: (0xc42d24, 0.96),
    glass_slider_track: (0xffffff, 0.17),
    glass_input_bg: (0x000000, 0.28),
    glass_input_focus: (0x000000, 0.38),
    glass_input_edge: (0xffffff, 0.14),
    text: 0xf5f5f7,
    text2: 0xb4b8c4,
    text3: 0x828694,
    sep: 0x323540,
    hover: 0x2e313c,
    down: 0x252730,
    open: 0x313440,
    chip_bg: 0x31343f,
    chip_hover: 0x3c404d,
    chip_edge: 0x424654,
    chip_on: 0xf2f2f4,
    chip_on_hover: 0xffffff,
    chip_on_down: 0xe2e3e6,
    chip_on_fg: 0x16171b,
    chip_on_sub: 0x4d505b,
    slider_track: 0x3d404d,
    slider_fill: 0xf0f1f5,
    slider_knob: 0xffffff,
    slider_knob_drag: 0xffffff,
    radio_on: 0xf5f5f7,
    radio_off: 0x858996,
    primary: 0x3484e0,
    primary_hover: 0x4694ee,
    primary_down: 0x2872c8,
    link: 0x6cb6ff,
    green: 0x30d158,
    green_tint: 0x1f3829,
    green_fg: 0x6ee59a,
    amber: 0xffb340,
    amber_tint: 0x3c301c,
    amber_fg: 0xffc865,
    red: 0xff453a,
    red_tint: 0x3f2327,
    red_fg: 0xff756c,
    disc_bg: 0x3c2327,
    disc_hover: 0xe03b31,
    disc_down: 0xc42d24,
    disc_fg: 0xff756c,
    disc_hover_fg: 0xffffff,
    danger_bg: 0x44292d,
    danger_hover: 0x573035,
    danger_down: 0x3b2226,
    input_bg: 0x1a1c23,
    input_focus: 0x1f222b,
    input_edge: 0x3c3f4c,
    tag_host_bg: 0x313440,
    tag_host_fg: 0xe6e7ec,
    tag_temp_bg: 0x35304a,
    tag_temp_fg: 0xc8baff,
    tag_auto_bg: 0x1f3829,
    tag_auto_fg: 0x7ce39c,
};

const PAL_LIGHT: Pal = Pal {
    bar_bg: 0xf3f4f7,
    pop_bg: 0xf7f8fb,
    glass_tint: 0xffffff,
    glass_bar_a: 0.38,
    glass_pop_a: 0.48,
    glass_hover: (0x000000, 0.065),
    glass_down: (0x000000, 0.11),
    glass_open: (0x000000, 0.095),
    glass_sep: (0x000000, 0.08),
    glass_chip_bg: (0x000000, 0.055),
    glass_chip_hover: (0x000000, 0.10),
    glass_disc_bg: (0xff3b30, 0.14),
    glass_disc_hover: (0xe0352b, 0.94),
    glass_disc_down: (0xc42820, 0.96),
    glass_slider_track: (0x000000, 0.14),
    glass_input_bg: (0xffffff, 0.62),
    glass_input_focus: (0xffffff, 0.85),
    glass_input_edge: (0x000000, 0.14),
    text: 0x1d1d1f,
    text2: 0x4f525c,
    text3: 0x767985,
    sep: 0xdcdde3,
    hover: 0xe4e6ed,
    down: 0xd9dce4,
    open: 0xe1e4ec,
    chip_bg: 0xedeff4,
    chip_hover: 0xe2e5ec,
    chip_edge: 0xd7dae3,
    chip_on: 0x1d1d1f,
    chip_on_hover: 0x2e3038,
    chip_on_down: 0x14151a,
    chip_on_fg: 0xffffff,
    chip_on_sub: 0xc6c8d0,
    slider_track: 0xd8dbe3,
    slider_fill: 0x1d1d1f,
    slider_knob: 0xffffff,
    slider_knob_drag: 0x1d1d1f,
    radio_on: 0x1d1d1f,
    radio_off: 0x8e919c,
    primary: 0x167be8,
    primary_hover: 0x2888f2,
    primary_down: 0x0d68cc,
    link: 0x0066d6,
    green: 0x28b44c,
    green_tint: 0xe3f6e8,
    green_fg: 0x1e8e3e,
    amber: 0xf08c00,
    amber_tint: 0xfff3de,
    amber_fg: 0xb86200,
    red: 0xe0352b,
    red_tint: 0xfdebec,
    red_fg: 0xd92d20,
    disc_bg: 0xfdebec,
    disc_hover: 0xe0352b,
    disc_down: 0xc42820,
    disc_fg: 0xd92d20,
    disc_hover_fg: 0xffffff,
    danger_bg: 0xfdebec,
    danger_hover: 0xfad7da,
    danger_down: 0xf5c4c8,
    input_bg: 0xf1f3f7,
    input_focus: 0xffffff,
    input_edge: 0xd0d4de,
    tag_host_bg: 0xe4e6ec,
    tag_host_fg: 0x2c2e34,
    tag_temp_bg: 0xede6ff,
    tag_temp_fg: 0x6d47d9,
    tag_auto_bg: 0xdff5e5,
    tag_auto_fg: 0x1e8e3e,
};

fn pal_window() -> &'static Pal {
    if theme::light() { &PAL_LIGHT } else { &PAL_DARK }
}

fn pal_full_bar() -> &'static Pal {
    pal_window()
}

/// Popups always follow the active Light/Dark theme to stay unified across windowed and full-screen modes.
fn pal_popup(_full: bool) -> &'static Pal {
    pal_window()
}

/// Title-bar colour for the session window's DWM frame.
pub fn caption_bg() -> u32 {
    pal_window().bar_bg
}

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
    Quality,
    Audio,
    More,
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
    AudioEnabled(bool),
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
            Chip::AudioEnabled(e) => a.enabled == e,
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
            Chip::AudioEnabled(e) => audio::config::choose(|c| c.enabled = e),
            Chip::AudioLossless(l) => audio::config::choose(|c| c.lossless = l),
            Chip::AudioCh(ch) => audio::config::choose(|c| c.channels = ch),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MonAction {
    SelectMonitor(usize, String),
    SetMonitorDpi(String, u16),
    ToggleRememberMonitorDpi,
    /// Open a window of its own for this display: (its id, the name shown here).
    Detach(String, String, bool),
    CloseVirtual(String),
    PullWindow(u64),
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
    TogglePrivacy,
    ToggleAutoPrivacy,
    ToggleLockOnDisconnect,
    ToggleRememberVdisplays,
    MoreGameMouse,
    MoreSendSas,
    MoreTerminal,
    MoreOpenGuide,
    MoreBackFromGuide,
    /// Mac host: the list of Mac shortcuts in the ··· menu.
    MoreOpenMacKeys,
    MoreBackFromMacKeys,
    /// Mac host: send `mac_keys::SHORTCUTS[i]`.
    SendMacShortcut(usize),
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

const IN_CAPTION: Metrics = Metrics { font: 12, badge_h: 24, icon_w: 30, icon_h: 26, min_end_w: 50, end_h: 24, sep_h: 14 };
const IN_BAR: Metrics = Metrics { font: 12, badge_h: 26, icon_w: 30, icon_h: 26, min_end_w: 48, end_h: 26, sep_h: 14 };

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
    remembered_dpi: u16,
    remember_monitor_dpi: bool,
    windows: Vec<WindowDesc>,
    vdriver_status: u8,
    vdriver_error: String,
    vdisplay_error: Option<String>,
    privacy_screen: bool,
    private_popout_primary: Option<String>,
    private_switch: bool,
    privacy_allowed: bool,
    privacy_auto: bool,
    lock_on_disconnect: bool,
    remember_vdisplays: bool,
    remembered_vdisplay_count: usize,
    vdisplay_memory_supported: bool,
    privacy_pending: Option<bool>,
    privacy_error: Option<String>,
    no_display: bool,
    audio_enabled: bool,
    audio_mute_host: bool,
    /// The host is a Mac: its own menus (`mac_host`).
    host_mac: bool,
}

fn look() -> Look {
    let i = INFO.lock().unwrap();
    let badge = if i.badge.is_empty() { tr("正在连接…", "Connecting…").to_string() } else { i.badge.clone() };
    let input = window::input();
    let (monitor_idx, monitor_list) = window::monitors_list();
    let (vdriver_status, vdriver_error) = window::vdriver_status();
    let pref = quality::current_device_id().map(|dev| quality::vdisp_pref(&dev)).unwrap_or_default();
    let remembered_dpi = monitor_list.get(monitor_idx).map(|m| window::active_monitor_dpi(&m.id, &pref)).unwrap_or(0);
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
        remembered_dpi,
        remember_monitor_dpi: pref.remember_monitor_dpi,
        windows: window::remote_windows(),
        vdriver_status,
        vdriver_error,
        vdisplay_error: window::vdisplay_error(),
        privacy_screen: window::privacy_screen(),
        private_popout_primary: crate::view::private_popout_primary(),
        private_switch: window::can_switch_private(),
        privacy_allowed: window::privacy_allowed(),
        privacy_auto: pref.auto_privacy,
        lock_on_disconnect: pref.lock_on_disconnect,
        remember_vdisplays: pref.remember_vdisplays,
        remembered_vdisplay_count: pref.remembered_vdisplays.len(),
        vdisplay_memory_supported: window::vdisplay_memory_supported(),
        privacy_pending: window::pending_privacy(),
        privacy_error: window::privacy_error(),
        no_display: window::no_display(),
        audio_enabled: audio::config::viewer_enabled(),
        audio_mute_host: audio::config::host_muted(),
        host_mac: quality::host_mac(),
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
    /// The ··· more utilities menu is open.
    more_menu: bool,
    /// The 使用指南 sub-view inside the ··· menu is open.
    more_guide: bool,
    /// Mac host: the Mac shortcuts sub-view inside the ··· menu is open.
    more_mac_keys: bool,
    mon_view: MonView,
    no_disp_create_open: bool,
    mon_preset: MonPreset,
    mon_w_buf: String,
    mon_h_buf: String,
    mon_hz_buf: String,
    mon_field: Option<CreateField>,
    mon_synced_dev: String,
    mon_hits: Vec<(MonAction, RECT)>,
    mon_closing: HashSet<String>,
    mon_hover: Option<usize>,
    mon_hover_since: Option<Instant>,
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
    /// Owned floating windows: `pop_hwnd` (menus/cards), `tip_hwnd` (tooltip), `tab_hwnd` (collapsed grabber).
    pop_hwnd: HWND,
    tip_hwnd: HWND,
    tab_hwnd: HWND,
    bar_glass: bool,
    pop_glass: bool,
    tip_glass: bool,
    last_light: bool,
    last_trans: bool,
    /// Full-screen bar controls in `bar_hwnd`'s client pixels.
    parts: Vec<(Part, RECT)>,
    /// Current screen rects of the full-screen bar and active popup (for `near()`).
    bar_screen: RECT,
    panel_screen: Option<RECT>,
    /// Tooltip text currently displayed in `tip_hwnd`.
    tip_text: String,
    /// Horizontal center ratio (`0.0..=1.0`, default `0.5`) of the fullscreen handle & bar.
    tab_x_ratio: f32,
    tab_hover: bool,
    tab_pressed: bool,
    tab_dragging: bool,
    tab_drag_start_x: i32,
    tab_drag_start_ratio: f32,
    /// Whether the collapsed fullscreen handle has already been painted
    /// for `collapsed_geom` `(origin.x, origin.y, client_w, dpi)`.
    collapsed_drawn: bool,
    collapsed_geom: (i32, i32, i32, i32),
    /// Last `(tone, badge, hold)` painted by the 1 Hz stats tick.
    last_stats_bar: Option<(Tone, String, bool)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The latest numbers (any thread).
pub fn update(tone: Tone, badge: String, rows: Vec<(String, String)>, hold: bool) {
    *INFO.lock().unwrap() = Info { tone, badge, rows, hold };
    post(WM_APP_STATS);
}

/// The session ended: `why` in red, until the window closes (any thread).
pub fn closed(why: &str) {
    {
        let mut i = INFO.lock().unwrap();
        i.tone = Tone::Bad;
        i.badge = why.to_string();
        i.hold = true;
    }
    post(WM_APP_STATS);
}

/// Draw again: capture, displays, title or full screen changed (any thread).
pub fn refresh() {
    post(WM_APP_UPDATE);
}

/// The session window moved or changed size.
pub fn follow() {
    post(WM_APP_FOLLOW);
}

/// Closes any open title-bar / floating-bar popup (session window's thread).
/// Also collapses an open full-screen floating bar immediately on canvas click
/// without consuming the click (only returns `true` if a popup menu was closed).
fn prune_mon_closing(st: &mut State, look: &Look) {
    if st.mon_closing.is_empty() {
        return;
    }
    if look.vdisplay_error.is_some() {
        st.mon_closing.clear();
        return;
    }
    st.mon_closing.retain(|id| look.monitor_list.iter().any(|m| m.is_virtual && m.id == *id));
}

fn dismiss_popup_state(s: &mut State) -> bool {
    let closed = std::mem::take(&mut s.stats)
        | std::mem::take(&mut s.menu)
        | std::mem::take(&mut s.audio_menu)
        | std::mem::take(&mut s.monitor_menu)
        | std::mem::take(&mut s.more_menu);
    if closed {
        s.more_guide = false;
        s.more_mac_keys = false;
        s.sliders.clear();
        s.slider_hover = None;
        s.slider_drag = None;
        s.mon_view = MonView::List;
        s.mon_field = None;
        s.mon_hover = None;
        s.mon_hover_since = None;
        s.mon_pressed = None;
        s.mon_closing.clear();
    }
    closed
}

pub fn dismiss() -> bool {
    let mut stop_win_watch = false;
    let mut collapse_bar = false;
    let look = look();
    let closed = with(|s| {
        stop_win_watch = s.monitor_menu;
        let closed = dismiss_popup_state(s);
        if s.full && s.open && !look.hold && !look.released && !look.no_display && s.slider_drag.is_none() {
            let now = Instant::now();
            s.started = now.checked_sub(FIRST_SHOW).unwrap_or(now);
            s.last_near = now.checked_sub(LINGER).unwrap_or(now);
            s.open = false;
            s.hover = None;
            s.pressed = None;
            s.r_pressed = None;
            s.collapsed_drawn = false;
            collapse_bar = true;
        }
        closed
    })
    .unwrap_or(false);
    if collapse_bar {
        let hwnd = toolbar();
        if !hwnd.is_invalid() {
            with(|s| start_animation(hwnd, s));
        }
    }
    if closed {
        window::release_mouse_capture();
        if stop_win_watch {
            window::request_remote_windows(false);
        }
        changed();
    }
    closed
}

/// Whether any title-bar / floating-bar popup is currently open.
pub fn has_popup() -> bool {
    with(|s| s.stats || s.menu || s.audio_menu || s.monitor_menu || s.more_menu).unwrap_or(false)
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

pub fn on_privacy_changed() {
    post(WM_APP_UPDATE);
    if let Some(owner) = with(|s| (!s.full).then_some(s.owner)).flatten()
        && !owner.0.is_null()
    {
        invalidate_caption(owner);
    }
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
        let bar_class = w!("remote-control-toolbar");
        let pop_class = w!("remote-control-toolbar-pop");
        let tip_class = w!("remote-control-toolbar-tip");
        let tab_class = w!("remote-control-toolbar-tab");
        let arrow = LoadCursorW(None, IDC_ARROW)?;
        for (cls, proc, cur) in [
            (bar_class, Some(wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), Some(arrow)),
            (pop_class, Some(pop_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), Some(arrow)),
            (tip_class, Some(tip_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), None),
            (tab_class, Some(tab_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), None),
        ] {
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: inst.into(),
                lpszClassName: cls,
                hCursor: cur.unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }
        let glass_style = WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN;
        let glass_ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            glass_ex,
            bar_class,
            &HSTRING::from("remote control toolbar"),
            glass_style,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let pop_hwnd = CreateWindowExW(
            glass_ex,
            pop_class,
            &HSTRING::from("remote control menu"),
            glass_style,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let tip_hwnd = CreateWindowExW(
            glass_ex | WS_EX_TRANSPARENT,
            tip_class,
            &HSTRING::from(""),
            glass_style,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let tab_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            tab_class,
            &HSTRING::from(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let bar_glass = theme::floating_backdrop(hwnd);
        let pop_glass = theme::floating_backdrop(pop_hwnd);
        let tip_glass = theme::floating_backdrop(tip_hwnd);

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
            more_menu: false,
            more_guide: false,
            more_mac_keys: false,
            mon_view: MonView::List,
            no_disp_create_open: false,
            mon_preset: MonPreset::Follow,
            mon_w_buf: DEFAULT_WIDTH.to_string(),
            mon_h_buf: DEFAULT_HEIGHT.to_string(),
            mon_hz_buf: DEFAULT_HZ.to_string(),
            mon_field: None,
            mon_synced_dev: String::new(),
            mon_hits: Vec::new(),
            mon_closing: HashSet::new(),
            mon_hover: None,
            mon_hover_since: None,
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
            pop_hwnd,
            tip_hwnd,
            tab_hwnd,
            bar_glass,
            pop_glass,
            tip_glass,
            last_light: theme::light(),
            last_trans: theme::transparency_enabled(),
            parts: Vec::new(),
            bar_screen: RECT::default(),
            panel_screen: None,
            tip_text: String::new(),
            tab_x_ratio: 0.5,
            tab_hover: false,
            tab_pressed: false,
            tab_dragging: false,
            tab_drag_start_x: 0,
            tab_drag_start_ratio: 0.5,
            collapsed_drawn: false,
            collapsed_geom: (0, 0, 0, 0),
            last_stats_bar: None,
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

#[derive(Clone, Copy)]
struct SyncDirty {
    bar: bool,
    pop: bool,
    tip: bool,
}

impl SyncDirty {
    const ALL: Self = Self { bar: true, pop: true, tip: true };
    const BAR_AND_TIP: Self = Self { bar: true, pop: false, tip: true };
    const TIP_ONLY: Self = Self { bar: false, pop: false, tip: true };
    const MOVE_ONLY: Self = Self { bar: false, pop: false, tip: false };
}

/// Something shown changed: sync floating glass windows and, in windowed mode, repaint the title bar.
fn changed() {
    let hwnd = toolbar();
    sync_ui(hwnd, SyncDirty::ALL);
    if let Some((owner, full)) = with(|s| (s.owner, s.full))
        && !full
    {
        invalidate_caption(owner);
    }
}

/// Periodic network stats tick (`update`/`closed`): only repaint the bar when its
/// badge/tone/hold actually changed, and only repaint `pop_hwnd` when the stats
/// panel itself is open so static settings panels never redraw or churn Z-order.
fn stats_changed() {
    let hwnd = toolbar();
    let look = look();
    let (owner, full, bar_changed, stats_open) = with(|s| {
        let sig = (look.tone, look.badge.clone(), look.hold);
        let bar_changed = s.last_stats_bar.as_ref() != Some(&sig);
        s.last_stats_bar = Some(sig);
        (s.owner, s.full, bar_changed, s.stats)
    })
    .unwrap_or((HWND::default(), false, true, false));
    if bar_changed || stats_open {
        sync_ui(hwnd, SyncDirty { bar: full && bar_changed, pop: stats_open, tip: false });
        if !full && bar_changed && !owner.0.is_null() {
            invalidate_caption(owner);
        }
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
    if look.host_mac && let Some(t) = mac_host::tip(part, look) {
        return Some(t);
    }
    Some(match part {
        Part::Badge | Part::Disconnect => return None,
        Part::Monitor => {
            let (current, count) = window::monitors();
            if count == 0 {
                tr("屏幕：无可用屏幕", "Displays: none available").into()
            } else if window::detached() {
                if is_en() {
                    format!("Display {}/{count} (switch display for this window)", current + 1)
                } else {
                    format!("屏幕 {}/{count}（切换此窗口显示的屏幕）", current + 1)
                }
            } else if is_en() {
                format!("Display {}/{count} (switch, virtual displays)", current + 1)
            } else {
                format!("屏幕 {}/{count}（切屏、虚拟屏）", current + 1)
            }
        }
        Part::Quality => tr("画面：分辨率、帧率、码率", "Display: resolution, frame rate, bitrate").into(),
        Part::Audio => {
            let main = if look.audio_enabled {
                tr("声音：点开调音量，右键静音", "Audio: click for settings, right-click to mute")
            } else {
                tr("声音：已静音（点开设置，右键恢复）", "Audio: muted (click for settings, right-click to unmute)")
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
        Part::More => {
            if window::detached() {
                tr("更多：Ctrl+Alt+Del、终端、指南", "More: Ctrl+Alt+Del, terminal, guide").into()
            } else {
                let base = tr("更多：隐私屏、锁屏、Ctrl+Alt+Del、终端", "More: privacy screen, auto-lock, Ctrl+Alt+Del, terminal");
                if look.privacy_screen {
                    if is_en() {
                        format!("Privacy screen ON (physical display off) · {base}")
                    } else {
                        format!("隐私屏已开启 · {base}")
                    }
                } else {
                    base.into()
                }
            }
        }
        Part::Full if look.full => tr("退出全屏", "Exit full screen").into(),
        Part::Full => tr("全屏", "Full screen").into(),
    })
}

/// Compact badge text in full-screen when healthy (e.g. "3 ms" instead of "局域网直连 · 3 ms").
fn badge_text(look: &Look) -> &str {
    if look.full && look.tone == Tone::Good && !look.hold {
        look.badge.rsplit_once(" · ").map_or(look.badge.as_str(), |(_, tail)| tail)
    } else {
        &look.badge
    }
}

/// Reserves at least 3-digit latency width ("888 ms") so the top bar does not
/// jump horizontally when RTT fluctuates across 1/2/3 digits (e.g. 99 ms <-> 100 ms).
fn stable_badge_width(c: &Canvas, text: &str, font: HFONT) -> i32 {
    let w = c.text_width(text, font);
    if let Some(before_ms) = text.strip_suffix(" ms") {
        let prefix = before_ms.trim_end_matches(|ch: char| ch.is_ascii_digit());
        if prefix.len() < before_ms.len() {
            let sample = format!("{prefix}888 ms");
            return w.max(c.text_width(&sample, font));
        }
    }
    w
}

fn has_tip(part: Part) -> bool {
    !matches!(part, Part::Badge | Part::Disconnect)
}

fn tone_color(t: Tone, pal: &Pal) -> u32 {
    match t {
        Tone::Good => pal.green,
        Tone::Fair => pal.amber,
        Tone::Bad => pal.red,
    }
}

fn tone_badge(t: Tone, pal: &Pal) -> (u32, u32) {
    match t {
        Tone::Good => (pal.green_tint, pal.green_fg),
        Tone::Fair => (pal.amber_tint, pal.amber_fg),
        Tone::Bad => (pal.red_tint, pal.red_fg),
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
    let bw = px(22) + badge_w + px(10);
    parts.push((Part::Badge, rect(x, t, x + bw, b)));
    if look.full {
        x += bw + px(6);
    } else {
        x += bw + px(6);
        seps.push(x);
        x += px(7);
    }
    // A new window can freely switch displays on its own, while session-wide
    // audio stays on the main window so audio is never duplicated.
    let icons: &[Part] = if window::detached() {
        &[Part::Monitor, Part::Quality, Part::More, Part::Full]
    } else {
        &[Part::Monitor, Part::Quality, Part::Audio, Part::More, Part::Full]
    };
    let (t, b) = span(m.icon_h);
    for &p in icons {
        let w = px(m.icon_w);
        parts.push((p, rect(x, t, x + w, b)));
        x += w + px(2);
    }
    if look.full {
        x += px(6);
    } else {
        x += px(4);
        seps.push(x);
        x += px(7);
    }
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
    more_menu: bool,
    /// The controls react (the bar is down).
    live: bool,
    pal: &'a Pal,
}

/// The controls, `dy` pixels down from where `lay` has them.
fn paint_parts(c: &Canvas, lay: &Layout, dy: i32, h: i32, m: &Metrics, look: &Look, p: &Paint) {
    let px = p.px;
    let pal = p.pal;
    let glass = c.is_glass();
    let btext = badge_text(look);
    for (part, r) in &lay.parts {
        let r = moved(r, 0, dy);
        let pill_r = if glass { px(BAR_BTN_R) } else { (r.right - r.left).min(r.bottom - r.top) / 2 };
        let hot = p.live && p.hover == Some(Hot::Part(*part));
        let down = hot && p.pressed == Some(Hot::Part(*part));
        match part {
            Part::Badge => {
                let alert = look.hold || look.tone != Tone::Good;
                let fg = if alert {
                    let (tint, tfg) = tone_badge(look.tone, pal);
                    if glass {
                        let tc = tone_color(look.tone, pal);
                        let a = if down {
                            0.16
                        } else if hot || p.stats {
                            0.28
                        } else if theme::light() {
                            0.14
                        } else {
                            0.22
                        };
                        c.round_alpha(&r, pill_r, Some((rgb(tc), a)), None);
                    } else {
                        let fill = if down {
                            mix(tint, pal.bar_bg, 0.25)
                        } else if hot || p.stats {
                            mix(tint, tfg, 0.16)
                        } else {
                            tint
                        };
                        c.round(&r, pill_r, Some(rgb(fill)), None);
                    }
                    tfg
                } else {
                    if glass {
                        let bg = if down {
                            Some(pal.glass_down)
                        } else if hot {
                            Some(pal.glass_hover)
                        } else if p.stats {
                            Some(pal.glass_open)
                        } else {
                            None
                        };
                        if let Some((col, a)) = bg {
                            c.round_alpha(&r, pill_r, Some((rgb(col), a)), None);
                        }
                    } else {
                        let fill = if down {
                            Some(pal.down)
                        } else if hot {
                            Some(pal.hover)
                        } else if p.stats {
                            Some(pal.open)
                        } else {
                            None
                        };
                        if let Some(fill) = fill {
                            c.round(&r, pill_r, Some(rgb(fill)), None);
                        }
                    }
                    pal.text
                };
                let cy = (r.top + r.bottom) / 2;
                let dot_x = r.left + px(12);
                if look.full && !alert {
                    if glass {
                        c.circle_alpha(dot_x, cy, px(6), Some((rgb(tone_color(look.tone, pal)), 0.22)), None);
                    } else {
                        let halo = mix(pal.bar_bg, tone_color(look.tone, pal), 0.26);
                        c.circle(dot_x, cy, px(6), Some(rgb(halo)), None);
                    }
                }
                c.circle(dot_x, cy, px(4).min(px(3) + 1), Some(rgb(tone_color(look.tone, pal))), None);
                c.text(&rect(r.left + px(22), r.top, r.right - px(6), r.bottom), btext, p.font, rgb(fg), false);
            }
            Part::Disconnect => {
                let fg = if hot { pal.disc_hover_fg } else { pal.disc_fg };
                if glass {
                    let (col, a) = match (hot, down) {
                        (true, true) => pal.glass_disc_down,
                        (true, false) => pal.glass_disc_hover,
                        _ => pal.glass_disc_bg,
                    };
                    c.round_alpha(&r, pill_r, Some((rgb(col), a)), None);
                } else {
                    let fill = match (hot, down) {
                        (true, true) => pal.disc_down,
                        (true, false) => pal.disc_hover,
                        _ => pal.disc_bg,
                    };
                    c.round(&r, pill_r, Some(rgb(fill)), None);
                }
                c.text(&r, disconnect_label(), p.font, rgb(fg), true);
            }
            _ => {
                let open = (*part == Part::Quality && p.menu)
                    || (*part == Part::Audio && p.audio_menu)
                    || (*part == Part::Monitor && p.monitor_menu)
                    || (*part == Part::More && p.more_menu);
                if glass {
                    let bg = if down {
                        Some(pal.glass_down)
                    } else if hot {
                        Some(pal.glass_hover)
                    } else if open {
                        Some(pal.glass_open)
                    } else {
                        None
                    };
                    if let Some((col, a)) = bg {
                        c.round_alpha(&r, pill_r, Some((rgb(col), a)), None);
                    }
                } else {
                    let fill = if down {
                        Some(pal.down)
                    } else if hot {
                        Some(pal.hover)
                    } else if open {
                        Some(pal.open)
                    } else {
                        None
                    };
                    if let Some(fill) = fill {
                        c.round(&r, pill_r, Some(rgb(fill)), None);
                    }
                }
                let color = if *part == Part::More && look.privacy_screen {
                    pal.green
                } else if hot || open {
                    pal.text
                } else {
                    pal.text2
                };
                icon(c, *part, &r, p.pf, rgb(color), look, pal);
                if *part == Part::More && look.privacy_screen {
                    c.circle(r.right - px(5), r.top + px(5), px(3), Some(rgb(pal.green)), None);
                }
            }
        }
    }
    let cy = h / 2 + dy;
    for s in &lay.seps {
        if glass {
            c.fill_alpha(&rect(*s, cy - px(m.sep_h) / 2, *s + 1, cy + px(m.sep_h) / 2), rgb(pal.glass_sep.0), pal.glass_sep.1);
        } else {
            c.fill(&rect(*s, cy - px(m.sep_h) / 2, *s + 1, cy + px(m.sep_h) / 2), rgb(pal.sep));
        }
    }
    if let Some(n) = lay.note {
        c.text(&moved(&n, 0, dy), released_note(), p.font, rgb(pal.amber), false);
    }
}

/// The title bar of the session window `hwnd` (its WM_PAINT).
pub fn paint_caption(hwnd: HWND) {
    let px = gdi::scale(hwnd);
    let pf = |v: f32| v * px(96) as f32 / 96.0;
    let pal = pal_window();
    let h = px(CAPTION);
    let mut c = Canvas::begin_top(hwnd, rgb(pal.bar_bg), h);
    let look = look();
    if look.full {
        return;
    }
    let name_f = c.font(px(13), false);
    let f = c.font(px(IN_CAPTION.font), false);
    let name = window::name();
    let name_w = c.text_width(&name, name_f);
    let badge_w = stable_badge_width(&c, &look.badge, f);
    let end_w = px(IN_CAPTION.min_end_w).max(c.text_width(disconnect_label(), f) + px(22));
    let note_w = c.text_width(released_note(), f);
    let active = unsafe { GetForegroundWindow() } == hwnd;
    let left = px(14);
    let w = c.size.right;
    let cw = px(CAP_W);
    let mut lay = layout(&px, &IN_CAPTION, h, 0, badge_w, end_w, note_w, &look);
    // Centred flat in the title bar; a narrow window shifts left of the caption
    // buttons, never overlapping them (device name truncates with ellipsis).
    let controls_w = lay.parts.last().map_or(0, |(_, r)| r.right);
    let dx = ((w - controls_w) / 2).max(left + name_w + px(14)).min(w - cw * 3 - px(8) - lay.right);
    lay.shift(dx);
    let controls_left = lay.parts.first().map_or(w - cw * 3 - px(8), |(_, r)| r.left);
    let name_max_w = (controls_left - left - px(12)).max(px(32));
    c.text(&rect(left, 0, left + (name_w + 2).min(name_max_w), h), &name, name_f, rgb(if active { pal.text } else { pal.text2 }), false);
    let (hover, pressed, stats, menu, audio_menu, monitor_menu, more_menu) = with(|s| {
        (s.hover.map(|h| h.0), s.pressed, s.stats, s.menu, s.audio_menu, s.monitor_menu, s.more_menu)
    })
    .unwrap_or((None, None, false, false, false, false, false));
    let paint = Paint { px: &px, pf: &pf, font: f, hover, pressed, stats, menu, audio_menu, monitor_menu, more_menu, live: true, pal };
    paint_parts(&c, &lay, 0, h, &IN_CAPTION, &look, &paint);

    let caps = [(Hot::Min, rect(w - cw * 3, 0, w - cw * 2, h)), (Hot::Max, rect(w - cw * 2, 0, w - cw, h)), (Hot::Close, rect(w - cw, 0, w, h))];
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    for (k, r) in &caps {
        // The caption buttons win over controls a narrow window pushes under them.
        c.fill(r, rgb(pal.bar_bg));
        let hot = hover == Some(*k);
        paint_cap(&c, *k, r, hot, hot && pressed == Some(*k), zoomed, active, &pf, pal);
    }
    c.fill(&rect(0, h - 1, w, h), rgb(pal.sep));
    let mut hits: Vec<(Hot, RECT)> = caps.to_vec();
    hits.extend(lay.parts.iter().filter(|(_, r)| r.right <= w - cw * 3).map(|(p, r)| (Hot::Part(*p), *r)));
    let need_follow = with(|s| {
        let changed = s.caption != hits;
        s.caption = hits;
        changed && (s.stats || s.menu || s.audio_menu || s.monitor_menu || s.more_menu || s.tip_shown || window::no_display())
    })
    .unwrap_or(false);
    if need_follow {
        post(WM_APP_FOLLOW);
    }
}

/// A caption button with its glyph, drawn like Windows 11's.
#[allow(clippy::too_many_arguments)]
fn paint_cap(c: &Canvas, k: Hot, r: &RECT, hot: bool, down: bool, zoomed: bool, active: bool, pf: &dyn Fn(f32) -> f32, pal: &Pal) {
    let close = k == Hot::Close;
    if hot {
        let bg = match (close, down) {
            (true, false) => CLOSE_HOT,
            (true, true) => CLOSE_DOWN,
            (false, false) => pal.hover,
            (false, true) => pal.down,
        };
        c.fill(r, rgb(bg));
    }
    let color = rgb(if hot && close {
        0xffffff
    } else if active || hot {
        pal.text
    } else {
        pal.text2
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
    let (changed, hide_tip) = with(|s| {
        if s.hover.map(|h| h.0) == k {
            return (false, false);
        }
        s.hover = k.map(|k| (k, Instant::now()));
        s.pressed = s.pressed.filter(|p| Some(*p) == k);
        s.r_pressed = s.r_pressed.filter(|p| Some(*p) == k);
        (true, s.tip_shown)
    })
    .unwrap_or((false, false));
    if changed {
        invalidate_caption(owner);
        if hide_tip {
            sync_ui(toolbar(), SyncDirty::TIP_ONLY);
        }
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
            if was == Some(Hot::Part(Part::Audio)) && k == was && !window::detached() {
                audio::config::toggle_enabled();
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
    let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.bar_bg));
    let f = c.font(px(m.font), false);
    let tf = c.font(px(13), false);
    let key_w = look.rows.iter().map(|r| c.text_width(&r.0, tf)).max().unwrap_or(0);
    let value_w = look.rows.iter().map(|r| c.text_width(&r.1, tf)).max().unwrap_or(0);
    Measured {
        badge_w: stable_badge_width(&c, badge_text(look), f),
        end_w: px(m.min_end_w).max(c.text_width(disconnect_label(), f) + px(22)),
        note_w: c.text_width(released_note(), f),
        tip_w: tip_text.map_or(0, |t| c.text_width(t, tf)),
        key_w,
        value_w,
    }
}

fn due_tip(st: &State, look: &Look) -> Option<(Part, String)> {
    match st.hover {
        Some((Hot::Part(p), since))
            if since.elapsed() >= TIP_DELAY
                && !st.stats
                && !st.menu
                && !st.audio_menu
                && !st.monitor_menu
                && !st.more_menu =>
        {
            tip(p, look).map(|t| (p, t))
        }
        _ => None,
    }
}

fn mon_action_tip(action: &MonAction) -> Option<String> {
    match action {
        MonAction::Detach(..) => Some(tr("在新窗口中打开此屏幕", "Open this display in a new window").into()),
        MonAction::CloseVirtual(_) => Some(tr("关闭并移除此虚拟屏", "Close and remove this virtual display").into()),
        _ => None,
    }
}

fn due_pop_tip(st: &State) -> Option<(RECT, String)> {
    if !st.monitor_menu || st.mon_pressed.is_some() {
        return None;
    }
    let idx = st.mon_hover?;
    let since = st.mon_hover_since?;
    if since.elapsed() < POP_TIP_DELAY {
        return None;
    }
    let (action, br) = st.mon_hits.get(idx)?;
    let text = mon_action_tip(action)?;
    Some((*br, text))
}

fn panel_size(px: &dyn Fn(i32) -> i32, look: &Look, key_w: i32, value_w: i32) -> (i32, i32) {
    (px(STATS_W).max(key_w + value_w + px(32 + 24)), px(14) * 2 + px(ROW_H) * look.rows.len() as i32)
}

fn paint_panel(c: &Canvas, r: &RECT, px: &dyn Fn(i32) -> i32, f: HFONT, look: &Look, value_w: i32, pal: &Pal) {
    if !c.is_glass() {
        c.round(r, px(12), Some(rgb(pal.pop_bg)), None);
    }
    for (i, (k, v)) in look.rows.iter().enumerate() {
        let y = r.top + px(14) + px(ROW_H) * i as i32;
        let row = rect(r.left + px(16), y, r.right - px(16), y + px(ROW_H));
        c.text(&row, k, f, rgb(pal.text2), false);
        c.text(&rect(row.right - value_w - 2, y, row.right, y + px(ROW_H)), v, f, rgb(pal.text), false);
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
    build_menu(px, Vec::new(), Vec::new(), rows, menu_footer())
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
    let top_rows = vec![(
        tr("传回本机", "Remote audio"),
        vec![
            (Chip::AudioEnabled(true), tr("开启", "On").into()),
            (Chip::AudioEnabled(false), tr("静音", "Muted").into()),
        ],
    )];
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
    build_menu(px, top_rows, sliders, rows, audio_menu_footer())
}

fn build_menu(
    px: &dyn Fn(i32) -> i32,
    top_rows: Vec<(&'static str, Vec<(Chip, String)>)>,
    slider_specs: Vec<(SliderId, &'static str)>,
    rows: Vec<(&'static str, Vec<(Chip, String)>)>,
    footer_text: String,
) -> Menu {
    let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.pop_bg));
    let f = c.font(px(13), false);
    let pad = px(16);
    let max_label_w = top_rows
        .iter()
        .map(|(l, _)| *l)
        .chain(rows.iter().map(|(l, _)| *l))
        .chain(slider_specs.iter().map(|(_, l)| *l))
        .map(|l| c.text_width(l, f))
        .max()
        .unwrap_or(0);
    let label_w = px(MENU_LABEL_W).max(max_label_w + px(14));
    let x0 = pad + label_w;
    let (mut labels, mut chips) = (Vec::new(), Vec::new());
    let mut y = px(10);
    let mut right = 0;
    for (label, row) in top_rows {
        labels.push((label, rect(pad, y, x0, y + px(MENU_ROW))));
        let mut x = x0;
        let top = y + (px(MENU_ROW) - px(CHIP_H)) / 2;
        for (chip, text) in row {
            let w = c.text_width(&text, f) + px(22);
            chips.push((chip, text, rect(x, top, x + w, top + px(CHIP_H))));
            x += w + px(6);
        }
        right = right.max(x - px(6));
        y += px(MENU_ROW);
    }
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
            let w = c.text_width(&text, f) + px(22);
            chips.push((chip, text, rect(x, top, x + w, top + px(CHIP_H))));
            x += w + px(6);
        }
        right = right.max(x - px(6));
        y += px(MENU_ROW);
    }
    y += px(6);
    let line = y;
    y += px(8);
    let fw = c.text_width(&footer_text, f);
    let footer = (footer_text, rect(pad, y, pad + fw + 2, y + px(ROW_H)));
    y += px(ROW_H) + px(10);
    let val_w = c.text_width("100%", f) + px(4);
    let min_slider_right = if !slider_ys.is_empty() { x0 + px(130) + px(10) + val_w } else { 0 };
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
    pal: &Pal,
) -> (Vec<(Chip, RECT)>, Vec<(SliderId, SliderRects)>) {
    let (dx, dy) = (at.x, at.y);
    let glass = c.is_glass();
    if !glass {
        let r = rect(dx, dy, dx + m.size.0, dy + m.size.1);
        c.round(&r, px(12), Some(rgb(pal.pop_bg)), None);
    }
    for (label, lr) in &m.labels {
        c.text(&moved(lr, dx, dy), label, f, rgb(pal.text2), false);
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
        if glass {
            c.round_alpha(&tr, px(2), Some((rgb(pal.glass_slider_track.0), pal.glass_slider_track.1)), None);
        } else {
            c.round(&tr, px(2), Some(rgb(pal.slider_track)), None);
        }
        if fill_x > tr.left {
            c.round_alpha(&rect(tr.left, tr.top, fill_x, tr.bottom), px(2), Some((rgb(pal.slider_fill), 0.92)), None);
        }
        let dragging = st.slider_drag == Some(s.id);
        let hovering = st.slider_hover == Some(s.id);
        let active = dragging || hovering;
        let knob_r = if active { px(7) } else { px(6) };
        let host_muted = s.id == SliderId::Host && vol == 0;
        let knob_fill = if dragging {
            rgb(pal.slider_knob_drag)
        } else if host_muted {
            rgb(pal.amber)
        } else if vol > 0 || active {
            rgb(pal.slider_knob)
        } else {
            rgb(pal.text2)
        };
        let knob_rim = if glass && !theme::light() {
            None
        } else if glass {
            Some((rgb(0x000000), 0.16, 1))
        } else {
            Some((rgb(pal.sep), 1.0, 1))
        };
        c.circle_alpha(fill_x, cy, knob_r, Some((knob_fill, 1.0)), knob_rim);
        let val_col = if host_muted {
            rgb(pal.amber_fg)
        } else if vol > 0 {
            rgb(pal.text)
        } else {
            rgb(pal.text2)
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
        let chip_r = (cr.bottom - cr.top) / 2;
        if glass {
            if on {
                let fill = match (hot, down) {
                    (_, true) => pal.chip_on_down,
                    (true, false) => pal.chip_on_hover,
                    _ => pal.chip_on,
                };
                c.round_alpha(&cr, chip_r, Some((rgb(fill), 0.94)), None);
            } else {
                let (col, a) = if hot { pal.glass_chip_hover } else { pal.glass_chip_bg };
                c.round_alpha(&cr, chip_r, Some((rgb(col), a)), None);
            }
        } else {
            let fill = match (on, hot, down) {
                (true, _, true) => pal.chip_on_down,
                (true, true, _) => pal.chip_on_hover,
                (true, false, _) => pal.chip_on,
                (false, true, false) => pal.chip_hover,
                _ => pal.chip_bg,
            };
            c.round(&cr, chip_r, Some(rgb(fill)), if on { None } else { Some((rgb(pal.chip_edge), 1)) });
        }
        c.text(&cr, text, f, rgb(if on { pal.chip_on_fg } else { pal.text }), true);
        hits.push((*chip, cr));
    }
    if glass {
        c.fill_alpha(
            &rect(dx + px(16), dy + m.line, dx + m.size.0 - px(16), dy + m.line + 1),
            rgb(pal.glass_sep.0),
            pal.glass_sep.1,
        );
    } else {
        c.fill(&rect(dx + px(16), dy + m.line, dx + m.size.0 - px(16), dy + m.line + 1), rgb(pal.sep));
    }
    c.text(&moved(&m.footer.1, dx, dy), &m.footer.0, f, rgb(pal.text3), false);
    (hits, slider_hits)
}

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
    SubtleIcon,
    Primary,
    Danger,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActionIconKind {
    Popout,
    PullWindow,
    GameMouse,
    SendSas,
    Terminal,
    Guide,
    /// Mac host: Force Quit.
    ForceQuit,
}

enum MonElem {
    Fill { r: RECT, radius: i32, fill: Option<u32>, outline: Option<(u32, i32)> },
    Radio { cx: i32, cy: i32, r: i32, active: bool },
    PlusIcon { cx: i32, cy: i32, half: i32, color: u32 },
    ActionIcon { cx: i32, cy: i32, kind: ActionIconKind, color: u32 },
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

#[allow(clippy::too_many_arguments)]
fn append_vd_create_panel(
    c: &Canvas,
    f_sm: HFONT,
    f_xs: HFONT,
    px: &dyn Fn(i32) -> i32,
    st: &State,
    pal: &Pal,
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
    let chip_r = ch / 2;

    // Row 1: 规格 (自动 + 分辨率·刷新率 | 自定义)
    *y += px(4);
    elems.push(MonElem::Text {
        r: rect(row_l, *y, lb_r, *y + ch),
        text: tr("规格", "Spec").into(),
        color: pal.text2,
        center: false,
        font: MonFont::Small,
    });
    let follow = quality::follow_vdisplay_spec();
    let auto_lbl = tr("自动", "Auto");
    let auto_spec = format!("{}×{} · {}Hz", follow.width, follow.height, follow.hz);
    let auto_lbl_w = c.text_width(auto_lbl, f_sm);
    let auto_spec_w = c.text_width(&auto_spec, f_xs);
    let auto_w = px(11) + auto_lbl_w + px(5) + auto_spec_w + px(11);
    let follow_on = st.mon_preset == MonPreset::Follow;
    elems.push(MonElem::Button {
        r: rect(val_l, *y, val_l + auto_w, *y + ch),
        radius: chip_r,
        text: String::new(),
        action: MonAction::SetPreset(MonPreset::Follow),
        style: BtnStyle::Chip,
        active: follow_on,
        disabled: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Text {
        r: rect(val_l + px(11), *y, val_l + px(11) + auto_lbl_w + 2, *y + ch),
        text: auto_lbl.into(),
        color: if follow_on { pal.chip_on_fg } else { pal.text },
        center: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Text {
        r: rect(val_l + px(11) + auto_lbl_w + px(5), *y, val_l + auto_w - px(8), *y + ch),
        text: auto_spec,
        color: if follow_on { pal.chip_on_sub } else { pal.text2 },
        center: false,
        font: MonFont::Tiny,
    });

    let cust_lbl = tr("自定义", "Custom");
    let cust_w = c.text_width(cust_lbl, f_sm) + px(20);
    let cx = val_l + auto_w + px(6);
    elems.push(MonElem::Button {
        r: rect(cx, *y, cx + cust_w, *y + ch),
        radius: chip_r,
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
            color: pal.text2,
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
            let cw = c.text_width(&lbl, f_sm) + px(20);
            if rx > val_l && rx + cw > val_r {
                rx = val_l;
                *y += ch + px(5);
            }
            elems.push(MonElem::Button {
                r: rect(rx, *y, rx + cw, *y + ch),
                radius: chip_r,
                text: lbl,
                action: MonAction::PickRes(pw, ph),
                style: BtnStyle::Chip,
                active: cur_w == Some(pw) && cur_h == Some(ph),
                disabled: false,
                font: MonFont::Small,
            });
            rx += cw + px(5);
        }
        *y += ch + px(5);

        // Row 3: [W] × [H]
        *y += px(4);
        let nw = px(64);
        let xw = px(18);
        elems.push(MonElem::Input {
            r: rect(val_l, *y, val_l + nw, *y + ch),
            text: st.mon_w_buf.clone(),
            field: CreateField::Width,
        });
        elems.push(MonElem::Text {
            r: rect(val_l + nw, *y, val_l + nw + xw, *y + ch),
            text: "×".into(),
            color: pal.text2,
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
            color: pal.text2,
            center: false,
            font: MonFont::Small,
        });
        let hz_presets: [u16; 5] = [60, 120, 144, 165, 240];
        let mut hx = val_l;
        for hz in hz_presets {
            let lbl = hz.to_string();
            let cw = c.text_width(&lbl, f_sm) + px(20);
            if hx > val_l && hx + cw > val_r {
                hx = val_l;
                *y += ch + px(5);
            }
            elems.push(MonElem::Button {
                r: rect(hx, *y, hx + cw, *y + ch),
                radius: chip_r,
                text: lbl,
                action: MonAction::PickHz(hz),
                style: BtnStyle::Chip,
                active: cur_hz == Some(hz),
                disabled: false,
                font: MonFont::Small,
            });
            hx += cw + px(5);
        }
        *y += ch + px(5);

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
            color: pal.text2,
            center: false,
            font: MonFont::Small,
        });
        *y += ch + px(4);

        // Row 6: live validation error
        if let Some(err) = validate_mon_draft(st) {
            elems.push(MonElem::Text {
                r: rect(val_l, *y, val_r, *y + px(16)),
                text: err,
                color: pal.red_fg,
                center: false,
                font: MonFont::Tiny,
            });
        }
        *y += px(16);
    }

    // Bottom button row
    let form_err = validate_mon_draft(st);
    *y += px(8);
    let bh = px(28);
    let cancel_txt = tr("取消", "Cancel");
    let create_txt = tr("创建", "Create");
    let cancel_w = c.text_width(cancel_txt, f_sm) + px(24);
    let create_w = c.text_width(create_txt, f_sm) + px(28);
    let foot_r = val_r - cancel_w - px(8) - create_w - px(8);
    elems.push(MonElem::Text {
        r: rect(row_l, *y, foot_r, *y + bh),
        text: tr("断开 2 分钟后删除", "Removed 2 min after disconnect").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    elems.push(MonElem::Button {
        r: rect(val_r - create_w - px(8) - cancel_w, *y, val_r - create_w - px(8), *y + bh),
        radius: bh / 2,
        text: cancel_txt.into(),
        action: cancel_action,
        style: BtnStyle::Ghost,
        active: false,
        disabled: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Button {
        r: rect(val_r - create_w, *y, val_r, *y + bh),
        radius: bh / 2,
        text: create_txt.into(),
        action: MonAction::CreateSubmit,
        style: BtnStyle::Primary,
        active: false,
        disabled: form_err.is_some(),
        font: MonFont::Small,
    });
    *y += bh + px(2);
}

// Preserve ordinary selection on peers with no stable IDs. If a display was
// unplugged or reordered since painting the menu, never use another one's index.
fn resolve_monitor_row(list: &[MonitorDesc], old_index: usize, id: &str) -> Option<usize> {
    if list.get(old_index).is_some_and(|m| m.id == id) {
        return Some(old_index);
    }
    if id.is_empty() {
        return None;
    }
    list.iter().position(|m| m.id == id)
}

fn monitor_menu_layout(px: &dyn Fn(i32) -> i32, st: &State, look: &Look, pal: &Pal) -> MonLayout {
    if look.host_mac {
        return mac_host::monitor_menu_layout(px, st, look, pal);
    }
    let popouts_supported = !window::detached() && crate::view::can_detach_display();
    monitor_menu_layout_inner(px, st, look, pal, popouts_supported)
}

fn monitor_menu_layout_inner(
    px: &dyn Fn(i32) -> i32,
    st: &State,
    look: &Look,
    pal: &Pal,
    popouts_supported: bool,
) -> MonLayout {
    let private = look.privacy_screen || look.privacy_pending == Some(true);
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f = c.font(px(13), false);
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);
    let pad = px(8);
    let close_txt = tr("关闭", "Close");
    let closing_txt = tr("关闭中", "Closing");
    let protected_txt = tr("保护中", "Protected");
    let any_closing = !st.mon_closing.is_empty()
        && look.monitor_list.iter().any(|m| m.is_virtual && st.mon_closing.contains(&m.id));
    let mut close_w = c.text_width(close_txt, f_xs);
    if look.privacy_screen {
        close_w = close_w.max(c.text_width(protected_txt, f_xs));
    }
    if any_closing {
        close_w = close_w.max(c.text_width(closing_txt, f_xs));
    }
    close_w += px(18);

    struct RowInfo {
        idx: usize,
        name: String,
        tag: Option<(&'static str, u32, u32)>,
        spec: String,
        is_virtual: bool,
        /// No window shows it yet, so it can be opened in one.
        detach: bool,
        /// A window for it was opened and is still connecting.
        opening: bool,
        /// Its window could not be opened a moment ago.
        failed: bool,
    }

    let is_detached = window::detached();
    let detach_w = px(26);
    let opening_txt = tr("正在打开…", "Opening…");
    let opening_w = c.text_width(opening_txt, f_xs) + px(18);
    let failed_txt = tr("没能打开", "Could not open");
    let failed_w = c.text_width(failed_txt, f_xs) + px(18);
    let has_close_col = !is_detached && look.input && look.monitor_list.iter().any(|m| m.is_virtual);
    let close_col = if has_close_col { close_w + px(8) } else { 0 };
    let (opening, failed) = if popouts_supported {
        let mut opening = window::opening_ids();
        opening.extend(crate::view::pending_popouts());
        (opening, window::failed_ids())
    } else {
        Default::default()
    };

    let mut rows: Vec<RowInfo> = Vec::new();
    let mut row_names: Vec<String> = Vec::new();
    let mut phys_n = 0usize;
    let mut virt_n = 0usize;
    let mut need_w = if is_detached { px(320) } else { px(376) };
    for (idx, mon) in look.monitor_list.iter().enumerate() {
        let (name, tag) = if mon.is_virtual {
            virt_n += 1;
            let name = if is_en() {
                format!("Virtual {virt_n}")
            } else {
                format!("虚拟屏 {virt_n}")
            };
            let tag = match mon.kind {
                VDISP_KIND_AUTO => (tr("自动", "Auto"), pal.tag_auto_bg, pal.tag_auto_fg),
                VDISP_KIND_PERSISTENT => (tr("常驻", "Pinned"), pal.tag_host_bg, pal.tag_host_fg),
                _ => (tr("临时", "Temp"), pal.tag_temp_bg, pal.tag_temp_fg),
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
        let mut spec = format!("{}×{} · {}Hz", mon.width, mon.height, mon.hz);
        if mon.dpi_percent != 0 { spec.push_str(&format!(" · {}%", mon.dpi_percent)); }
        let tag_w = tag.map_or(0, |(t, _, _)| px(6) + c.text_width(t, f_xs) + px(14));
        let is_opening = popouts_supported && opening.contains(&mon.id);
        let did_fail = popouts_supported && !is_opening && failed.contains(&mon.id);
        let detach = popouts_supported && look.privacy_pending != Some(false)
            && !mon.id.is_empty() && !is_opening && !did_fail
            && (!private || crate::view::private_target(mon, look.monitor_idx == idx, look.private_popout_primary.as_deref()));
        let detach_need = if detach {
            px(8) + detach_w
        } else if is_opening {
            px(8) + opening_w
        } else if did_fail {
            px(8) + failed_w
        } else {
            0
        };
        let row_need = pad * 2
            + px(10)
            + px(13)
            + px(10)
            + c.text_width(&name, f)
            + tag_w
            + px(16)
            + c.text_width(&spec, f_sm)
            + close_col
            + detach_need
            + px(8);
        need_w = need_w.max(row_need);
        row_names.push(name.clone());
        rows.push(RowInfo { idx, name, tag, spec, is_virtual: mon.is_virtual, detach, opening: is_opening, failed: did_fail });
    }
    let w = need_w.min(px(450));
    let mut elems = Vec::new();
    let mut y = pad;

    if let Some(err) = look.privacy_error.as_ref().or(look.vdisplay_error.as_ref()) {
        let bh = px(26);
        let dismiss_w = px(22);
        elems.push(MonElem::Fill {
            r: rect(pad + px(4), y, w - pad - px(4), y + bh),
            radius: px(8),
            fill: Some(pal.red_tint),
            outline: Some((pal.red, 1)),
        });
        elems.push(MonElem::Text {
            r: rect(pad + px(12), y, w - pad - dismiss_w - px(6), y + bh),
            text: err.clone(),
            color: pal.red_fg,
            center: false,
            font: MonFont::Small,
        });
        elems.push(MonElem::Button {
            r: rect(w - pad - dismiss_w - px(4), y + px(2), w - pad - px(6), y + bh - px(2)),
            radius: px(6),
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
                let back_w = px(24);
                elems.push(MonElem::Button {
                    r: rect(pad + px(4), y + px(2), pad + px(4) + back_w, y + mh_h - px(2)),
                    radius: px(6),
                    text: String::new(),
                    action: MonAction::BackToList,
                    style: BtnStyle::Row,
                    active: false,
                    disabled: false,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(4), y + px(1), pad + px(4) + back_w, y + mh_h - px(3)),
                    text: "‹".into(),
                    color: pal.text,
                    center: true,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(4) + back_w + px(4), y, w - pad - px(8), y + mh_h),
                    text: tr("新建虚拟屏", "New virtual display").into(),
                    color: pal.text2,
                    center: false,
                    font: MonFont::Small,
                });
                y += mh_h + px(2);
                append_vd_create_panel(&c, f_sm, f_xs, px, st, pal, w, pad, &mut y, MonAction::BackToList, &mut elems);
            }
            VDRIVER_INSTALLING => {
                let mh_h = px(26);
                elems.push(MonElem::Text {
                    r: rect(pad + px(8), y, w - pad - px(8), y + mh_h),
                    text: tr("新建虚拟屏", "New virtual display").into(),
                    color: pal.text3,
                    center: false,
                    font: MonFont::Small,
                });
                y += mh_h + px(4);
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - px(10), y + px(22)),
                    text: tr("正在远程安装虚拟屏驱动…", "Installing virtual display driver…").into(),
                    color: pal.text,
                    center: false,
                    font: MonFont::Regular,
                });
                y += px(24);
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - px(10), y + px(18)),
                    text: tr("对方电脑上不会弹窗", "No prompt on remote PC").into(),
                    color: pal.text3,
                    center: false,
                    font: MonFont::Tiny,
                });
                y += px(24);
            }
            _ => {
                // nodriver or failed
                let mh_h = px(26);
                let back_w = px(24);
                elems.push(MonElem::Button {
                    r: rect(pad + px(4), y + px(2), pad + px(4) + back_w, y + mh_h - px(2)),
                    radius: px(6),
                    text: String::new(),
                    action: MonAction::BackToList,
                    style: BtnStyle::Row,
                    active: false,
                    disabled: false,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(4), y + px(1), pad + px(4) + back_w, y + mh_h - px(3)),
                    text: "‹".into(),
                    color: pal.text,
                    center: true,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(4) + back_w + px(4), y, w - pad - px(8), y + mh_h),
                    text: tr("新建虚拟屏", "New virtual display").into(),
                    color: pal.text2,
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
                    color: if look.vdriver_status == VDRIVER_FAILED { pal.red_fg } else { pal.text },
                    center: false,
                    font: MonFont::Regular,
                });
                y += px(28);
                let btxt = if look.vdriver_status == VDRIVER_FAILED {
                    tr("重试安装", "Retry install")
                } else {
                    tr("远程安装", "Install driver")
                };
                let bw = c.text_width(btxt, f_sm) + px(26);
                let bh = px(28);
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - bw - px(16), y + bh),
                    text: tr("安装后即可新建虚拟屏", "Install to add virtual displays").into(),
                    color: pal.text2,
                    center: false,
                    font: MonFont::Tiny,
                });
                if look.input {
                    elems.push(MonElem::Button {
                        r: rect(w - pad - px(6) - bw, y, w - pad - px(6), y + bh),
                        radius: bh / 2,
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
        return MonLayout { size: (w, y + pad), radius: px(12), elems };
    }

    // List view
    let mh_h = px(26);
    elems.push(MonElem::Text {
        r: rect(pad + px(8), y, w - pad - px(8), y + mh_h),
        text: tr("显示器", "Displays").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Small,
    });
    y += mh_h;

    if rows.is_empty() {
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, w - pad - px(10), y + px(28)),
            text: tr("当前没有可用屏幕", "No displays available").into(),
            color: pal.text2,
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
                radius: px(8),
                text: String::new(),
                action: MonAction::SelectMonitor(row.idx, look.monitor_list[row.idx].id.clone()),
                style: BtnStyle::Row,
                active: false,
                disabled: look.privacy_screen && !active &&
                    !(look.private_switch && look.monitor_list.iter().all(|m| m.is_virtual)),
                font: MonFont::Regular,
            });
            let radio_cx = pad + px(10) + px(6);
            let radio_cy = y + rh / 2;
            elems.push(MonElem::Radio { cx: radio_cx, cy: radio_cy, r: px(6), active });

            let name_l = pad + px(10) + px(13) + px(10);
            let name_w = c.text_width(&row.name, f);
            elems.push(MonElem::Text {
                r: rect(name_l, y, name_l + name_w + 2, y + rh),
                text: row.name.clone(),
                color: pal.text,
                center: false,
                font: MonFont::Regular,
            });
            // What follows the name starts where the tag ends.
            let mut left_end = name_l + name_w;
            if let Some((tag_txt, tag_bg, tag_fg)) = row.tag {
                let tw = c.text_width(tag_txt, f_xs) + px(14);
                let th = px(18);
                let tl = name_l + name_w + px(6);
                let tt = y + (rh - th) / 2;
                elems.push(MonElem::Fill {
                    r: rect(tl, tt, tl + tw, tt + th),
                    radius: th / 2,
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
                left_end = tl + tw;
            }

            if !is_detached && row.is_virtual && look.input {
                let ch = px(22);
                let cl = w - pad - px(8) - close_w;
                let ct = y + (rh - ch) / 2;
                let id = look.monitor_list[row.idx].id.clone();
                let protected = look.privacy_screen && look.monitor_idx == row.idx;
                let closing = !protected && st.mon_closing.contains(&id);
                let disabled = protected || closing;
                let text = if protected {
                    protected_txt
                } else if closing {
                    closing_txt
                } else {
                    close_txt
                };
                elems.push(MonElem::Button {
                    r: rect(cl, ct, cl + close_w, ct + ch),
                    radius: ch / 2,
                    text: text.into(),
                    action: MonAction::CloseVirtual(id),
                    style: if disabled { BtnStyle::Ghost } else { BtnStyle::Danger },
                    active: false,
                    disabled,
                    font: MonFont::Tiny,
                });
            }
            if row.detach {
                let bh = px(22);
                let bl = w - pad - px(8) - close_col - detach_w;
                let bt = y + (rh - bh) / 2;
                let id = look.monitor_list[row.idx].id.clone();
                elems.push(MonElem::Button {
                    r: rect(bl, bt, bl + detach_w, bt + bh),
                    radius: px(6),
                    text: String::new(),
                    action: MonAction::Detach(id, row.name.clone(), private),
                    style: BtnStyle::SubtleIcon,
                    active: false,
                    disabled: false,
                    font: MonFont::Tiny,
                });
            } else if row.opening {
                let bh = px(22);
                let bl = w - pad - px(8) - close_col - opening_w;
                let bt = y + (rh - bh) / 2;
                elems.push(MonElem::Button {
                    r: rect(bl, bt, bl + opening_w, bt + bh),
                    radius: bh / 2,
                    text: opening_txt.into(),
                    action: MonAction::SelectMonitor(row.idx, look.monitor_list[row.idx].id.clone()),
                    style: BtnStyle::Ghost,
                    active: false,
                    disabled: true,
                    font: MonFont::Tiny,
                });
            } else if row.failed {
                let bh = px(22);
                let bl = w - pad - px(8) - close_col - failed_w;
                let bt = y + (rh - bh) / 2;
                elems.push(MonElem::Button {
                    r: rect(bl, bt, bl + failed_w, bt + bh),
                    radius: bh / 2,
                    text: failed_txt.into(),
                    action: MonAction::SelectMonitor(row.idx, look.monitor_list[row.idx].id.clone()),
                    style: BtnStyle::Ghost,
                    active: false,
                    disabled: true,
                    font: MonFont::Tiny,
                });
            }
            let right_edge = w
                - pad
                - px(8)
                - close_col
                - if row.detach {
                    detach_w + px(8)
                } else if row.opening {
                    opening_w + px(8)
                } else if row.failed {
                    failed_w + px(8)
                } else {
                    0
                };
            let spec_l = left_end + px(8);
            elems.push(MonElem::Text {
                r: rect(spec_l, y, right_edge.max(spec_l), y + rh),
                text: row.spec,
                color: pal.text2,
                center: false,
                font: MonFont::Small,
            });
            y += rh;
        }
    }

    if look.input && let Some(mon) = look.monitor_list.get(look.monitor_idx)
        && !mon.id.is_empty() && (mon.dpi_min_percent != 0 || look.remembered_dpi != 0)
    {
        let left = pad + px(6);
        let right = w - left;
        let h = px(24);
        let sw_w = px(28);
        let sw_h = px(16);
        let knob_d = px(12);
        let sw_r = right;
        let sw_l = sw_r - sw_w;
        let rem_txt = tr("记住缩放", "Remember");
        let rem_w = c.text_width(rem_txt, f_sm);
        let rem_l = sw_l - px(6) - rem_w;
        elems.push(MonElem::Text {
            r: rect(left, y, rem_l - px(10), y + h), text: tr("当前屏缩放", "Current display scale").into(),
            color: pal.text2, center: false, font: MonFont::Small,
        });
        elems.push(MonElem::Button {
            r: rect(rem_l - px(6), y, sw_r + px(2), y + h),
            radius: px(6),
            text: String::new(),
            action: MonAction::ToggleRememberMonitorDpi,
            style: BtnStyle::Row,
            active: false,
            disabled: false,
            font: MonFont::Small,
        });
        elems.push(MonElem::Text {
            r: rect(rem_l, y, sw_l - px(6), y + h),
            text: rem_txt.into(),
            color: if look.remember_monitor_dpi { pal.text } else { pal.text2 },
            center: false,
            font: MonFont::Small,
        });
        let sw_t = y + (h - sw_h) / 2;
        elems.push(MonElem::Fill {
            r: rect(sw_l, sw_t, sw_r, sw_t + sw_h),
            radius: sw_h / 2,
            fill: Some(if look.remember_monitor_dpi { pal.green } else { pal.slider_track }),
            outline: None,
        });
        let knob_x = if look.remember_monitor_dpi { sw_r - px(2) - knob_d } else { sw_l + px(2) };
        elems.push(MonElem::Fill {
            r: rect(knob_x, sw_t + px(2), knob_x + knob_d, sw_t + px(2) + knob_d),
            radius: knob_d / 2,
            fill: Some(pal.slider_knob),
            outline: None,
        });
        y += h;
        let mut x = left;
        for dpi in std::iter::once(0).chain(crate::proto::DPI_SCALE_STEPS.iter().copied()
            .filter(|v| mon.dpi_min_percent != 0 && (mon.dpi_min_percent..=mon.dpi_max_percent).contains(v)))
        {
            let text = if dpi == 0 { tr("还原", "Restore").into() } else { format!("{dpi}%") };
            let width = c.text_width(&text, f_sm) + px(16);
            if x + width > right { x = left; y += h + px(4); }
            elems.push(MonElem::Button {
                r: rect(x, y, x + width, y + h), radius: h / 2, text,
                action: MonAction::SetMonitorDpi(mon.id.clone(), dpi),
                style: BtnStyle::Chip, active: look.remembered_dpi == dpi, disabled: false, font: MonFont::Small,
            });
            x += width + px(4);
        }
        y += h + px(4);
    }

    if !is_detached {
        y += px(4);
        elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
        y += px(5);

        // + 新建虚拟屏 row
        let add_h = px(34);
        let full = virt_count >= MAX_VIRTUAL_DISPLAYS;
        let can_add = look.input && !full;
        let add_txt = tr("新建虚拟屏", "New virtual display");
        let add_col = if can_add { pal.link } else { pal.text3 };
        elems.push(MonElem::Button {
            r: rect(pad, y, w - pad, y + add_h),
            radius: px(8),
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
                color: pal.text3,
                center: false,
                font: MonFont::Tiny,
            });
        }
        y += add_h;

        if look.input {
            let mem_h = px(34);
            let mem_disabled = !look.vdisplay_memory_supported && !look.remember_vdisplays;
            let sw_w = px(28);
            let sw_h = px(16);
            let sw_r = w - pad - px(8);
            let sw_l = sw_r - sw_w;
            let knob_d = px(12);
            elems.push(MonElem::Button {
                r: rect(pad, y, w - pad, y + mem_h),
                radius: px(8),
                text: String::new(),
                action: MonAction::ToggleRememberVdisplays,
                style: BtnStyle::Row,
                active: false,
                disabled: mem_disabled,
                font: MonFont::Small,
            });
            let mem_aux: Option<String> = if !look.vdisplay_memory_supported {
                Some(tr("对方尚未确认支持", "Host support unconfirmed").to_string())
            } else if look.remember_vdisplays && look.remembered_vdisplay_count > 0 {
                let n = look.remembered_vdisplay_count;
                Some(tr("已记住 {n} 块", "{n} saved").replace("{n}", &n.to_string()))
            } else {
                None
            };
            let mem_aux_w = mem_aux.as_deref().map_or(0, |t| c.text_width(t, f_xs) + px(8));
            elems.push(MonElem::Text {
                r: rect(pad + px(10), y, sw_l - px(8) - mem_aux_w, y + mem_h),
                text: tr("连接此电脑时恢复虚拟屏", "Restore virtual displays").into(),
                color: if mem_disabled { pal.text3 } else { pal.text2 },
                center: false,
                font: MonFont::Small,
            });
            if let Some(aux) = mem_aux {
                let tw = c.text_width(&aux, f_xs);
                elems.push(MonElem::Text {
                    r: rect(sw_l - px(8) - tw - 2, y, sw_l - px(8), y + mem_h),
                    text: aux,
                    color: pal.text3,
                    center: false,
                    font: MonFont::Tiny,
                });
            }
            let sw_t = y + (mem_h - sw_h) / 2;
            elems.push(MonElem::Fill {
                r: rect(sw_l, sw_t, sw_r, sw_t + sw_h),
                radius: sw_h / 2,
                fill: Some(if look.remember_vdisplays { pal.green } else { pal.slider_track }),
                outline: None,
            });
            let knob_x = if look.remember_vdisplays { sw_r - px(2) - knob_d } else { sw_l + px(2) };
            elems.push(MonElem::Fill {
                r: rect(knob_x, sw_t + px(2), knob_x + knob_d, sw_t + px(2) + knob_d),
                radius: knob_d / 2,
                fill: Some(pal.slider_knob),
                outline: None,
            });
            y += mem_h;
        }
    }

    // Other displays' open windows: click an individual app to pull it onto the current display.
    let other_wins: Vec<&WindowDesc> = if !is_detached && look.input && look.monitor_list.len() > 1 {
        look.windows
            .iter()
            .filter(|win| {
                let m = win.monitor as usize;
                m != look.monitor_idx && m < look.monitor_list.len() && !win.title.is_empty()
            })
            .take(6)
            .collect()
    } else {
        Vec::new()
    };
    if !other_wins.is_empty() {
        y += px(4);
        elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
        y += px(5);
        let wh_h = px(24);
        elems.push(MonElem::Text {
            r: rect(pad + px(8), y, w - pad - px(8), y + wh_h),
            text: tr("其他屏的窗口（点选拉到此屏）", "Other displays (click to pull here)").into(),
            color: pal.text3,
            center: false,
            font: MonFont::Small,
        });
        y += wh_h;

        let icon_cx = pad + px(10) + px(6);
        let text_l = pad + px(10) + px(13) + px(10);
        for win in other_wins {
            let rh = px(32);
            elems.push(MonElem::Button {
                r: rect(pad, y, w - pad, y + rh),
                radius: px(8),
                text: String::new(),
                action: MonAction::PullWindow(win.hwnd),
                style: BtnStyle::Row,
                active: false,
                disabled: false,
                font: MonFont::Regular,
            });
            elems.push(MonElem::ActionIcon {
                cx: icon_cx,
                cy: y + rh / 2,
                kind: ActionIconKind::PullWindow,
                color: pal.link,
            });

            let src_name = row_names.get(win.monitor as usize).map(String::as_str).unwrap_or("");
            let pill_w = if src_name.is_empty() { 0 } else { c.text_width(src_name, f_xs) + px(14) };
            let text_r = if pill_w > 0 {
                let th = px(18);
                let pl = w - pad - px(8) - pill_w;
                let pt = y + (rh - th) / 2;
                elems.push(MonElem::Fill {
                    r: rect(pl, pt, pl + pill_w, pt + th),
                    radius: th / 2,
                    fill: Some(pal.tag_host_bg),
                    outline: None,
                });
                elems.push(MonElem::Text {
                    r: rect(pl, pt, pl + pill_w, pt + th),
                    text: src_name.into(),
                    color: pal.text2,
                    center: true,
                    font: MonFont::Tiny,
                });
                pl - px(10)
            } else {
                w - pad - px(8)
            };

            let app = if win.app_name.is_empty() { win.title.as_str() } else { win.app_name.as_str() };
            let app_w = c.text_width(app, f);
            let show_sub = !win.title.is_empty() && win.title != app;
            let app_r = if show_sub { (text_l + app_w + 2).min(text_r) } else { text_r };
            elems.push(MonElem::Text {
                r: rect(text_l, y, app_r, y + rh),
                text: app.into(),
                color: pal.text,
                center: false,
                font: MonFont::Regular,
            });
            if show_sub && app_r + px(24) < text_r {
                elems.push(MonElem::Text {
                    r: rect(app_r + px(6), y, text_r, y + rh),
                    text: win.title.clone(),
                    color: pal.text2,
                    center: false,
                    font: MonFont::Small,
                });
            }
            y += rh;
        }
    }

    // Footer shortcut hint
    y += px(4);
    let ft_txt = tr("Ctrl+Alt+Shift+→ 切到下一块", "Ctrl+Alt+Shift+→ Next display");
    elems.push(MonElem::Text {
        r: rect(pad + px(10), y, w - pad - px(10), y + px(18)),
        text: ft_txt.into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    y += px(20);

    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

fn more_guide_layout(px: &dyn Fn(i32) -> i32, pal: &Pal) -> MonLayout {
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);
    let pad = px(6);

    let shortcuts: [(&str, &str); 5] = [
        (tr("释放键鼠（切回本机）", "Release mouse & keyboard"), "Ctrl+Alt+Shift+Z"),
        (tr("退出游戏鼠标", "Leave game mouse"), tr("长按 Esc", "Hold Esc")),
        (tr("退出远程会话", "Close remote session"), "Ctrl+Alt+Shift+Q"),
        (tr("切换远端显示器", "Switch remote display"), "Ctrl+Alt+Shift+←/→/1-9"),
        (tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"), "Ctrl+Alt+End"),
    ];
    let tips: [&str; 2] = [
        tr("全屏：点击顶部白条展开工具栏，可左右拖动", "Fullscreen: click top pill to expand, drag to move"),
        tr("切回本机：窗口模式点窗外；释放后点画面恢复", "Switch back: click outside; click canvas to resume"),
    ];

    let mut need_w = px(324);
    for (label, key) in &shortcuts {
        let lw = c.text_width(label, f_sm);
        let kw = c.text_width(key, f_xs) + px(14);
        need_w = need_w.max(pad * 2 + px(16) + lw + px(16) + kw + px(8));
    }
    for tip in &tips {
        need_w = need_w.max(pad * 2 + px(24) + c.text_width(tip, f_xs));
    }
    let w = need_w.min(px(380));
    let mut elems = Vec::new();
    let mut y = pad;

    // Header: ‹  使用指南
    let mh_h = px(26);
    let back_w = px(24);
    elems.push(MonElem::Button {
        r: rect(pad + px(4), y + px(2), pad + px(4) + back_w, y + mh_h - px(2)),
        radius: px(6),
        text: String::new(),
        action: MonAction::MoreBackFromGuide,
        style: BtnStyle::Row,
        active: false,
        disabled: false,
        font: MonFont::Bold,
    });
    elems.push(MonElem::Text {
        r: rect(pad + px(4), y + px(1), pad + px(4) + back_w, y + mh_h - px(3)),
        text: "‹".into(),
        color: pal.text,
        center: true,
        font: MonFont::Bold,
    });
    elems.push(MonElem::Text {
        r: rect(pad + px(4) + back_w + px(4), y, w - pad - px(8), y + mh_h),
        text: tr("使用指南", "User guide").into(),
        color: pal.text,
        center: false,
        font: MonFont::Bold,
    });
    y += mh_h + px(4);
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += px(8);

    // Shortcuts section
    elems.push(MonElem::Text {
        r: rect(pad + px(10), y, w - pad - px(10), y + px(16)),
        text: tr("常用快捷键", "Shortcuts").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    y += px(20);

    let rh = px(28);
    let pill_h = px(20);
    for (label, key) in shortcuts {
        let kw = c.text_width(key, f_xs) + px(12);
        let kl = w - pad - px(8) - kw;
        let kt = y + (rh - pill_h) / 2;
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, kl - px(8), y + rh),
            text: label.into(),
            color: pal.text,
            center: false,
            font: MonFont::Small,
        });
        elems.push(MonElem::Fill {
            r: rect(kl, kt, kl + kw, kt + pill_h),
            radius: px(6),
            fill: Some(pal.hover),
            outline: None,
        });
        elems.push(MonElem::Text {
            r: rect(kl, kt, kl + kw, kt + pill_h),
            text: key.into(),
            color: pal.text2,
            center: true,
            font: MonFont::Tiny,
        });
        y += rh;
    }

    y += px(4);
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += px(8);

    // Tips section
    elems.push(MonElem::Text {
        r: rect(pad + px(10), y, w - pad - px(10), y + px(16)),
        text: tr("操作提示", "Tips").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    y += px(18);
    for tip in tips {
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, w - pad - px(10), y + px(20)),
            text: format!("· {tip}"),
            color: pal.text2,
            center: false,
            font: MonFont::Tiny,
        });
        y += px(20);
    }

    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

fn more_menu_layout(px: &dyn Fn(i32) -> i32, st: &State, look: &Look, pal: &Pal) -> MonLayout {
    if look.host_mac {
        return mac_host::more_menu_layout(px, st, look, pal);
    }
    if st.more_guide {
        return more_guide_layout(px, pal);
    }
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f = c.font(px(13), false);
    let f_xs = c.font(px(11), false);
    let pad = px(6);
    let mut items: Vec<(ActionIconKind, &str, Option<&str>, MonAction)> = Vec::new();
    if look.input {
        items.push((
            ActionIconKind::GameMouse,
            tr("游戏鼠标", "Game mouse"),
            Some(window::game_mouse_how_to_leave()),
            MonAction::MoreGameMouse,
        ));
    }
    if look.input {
        items.push((
            ActionIconKind::SendSas,
            tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"),
            Some("Ctrl+Alt+End"),
            MonAction::MoreSendSas,
        ));
    }
    items.push((
        ActionIconKind::Terminal,
        tr("打开远程终端", "Open remote terminal"),
        Some("PowerShell"),
        MonAction::MoreTerminal,
    ));
    items.push((
        ActionIconKind::Guide,
        tr("使用指南", "User guide"),
        Some(tr("快捷键 ›", "Shortcuts ›")),
        MonAction::MoreOpenGuide,
    ));

    let is_detached = window::detached();
    let mut need_w = if look.input && !is_detached { px(286) } else { px(236) };
    for (_, title, hint, _) in &items {
        let hint_w = hint.map_or(0, |h| px(16) + c.text_width(h, f_xs));
        need_w = need_w.max(pad * 2 + px(36) + c.text_width(title, f) + hint_w + px(14));
    }
    let w = need_w.min(px(340));
    let mut elems = Vec::new();
    let mut y = pad;

    if !is_detached && let Some(err) = look.privacy_error.as_ref() {
        let bh = px(26);
        let dismiss_w = px(22);
        elems.push(MonElem::Fill {
            r: rect(pad + px(4), y, w - pad - px(4), y + bh),
            radius: px(8),
            fill: Some(pal.red_tint),
            outline: None,
        });
        elems.push(MonElem::Text {
            r: rect(pad + px(12), y, w - pad - px(8) - dismiss_w, y + bh),
            text: err.clone(),
            color: pal.red_fg,
            center: false,
            font: MonFont::Tiny,
        });
        elems.push(MonElem::Button {
            r: rect(w - pad - px(6) - dismiss_w, y + px(2), w - pad - px(6), y + bh - px(2)),
            radius: px(6),
            text: "×".into(),
            action: MonAction::DismissErr,
            style: BtnStyle::Row,
            active: false,
            disabled: false,
            font: MonFont::Small,
        });
        y += bh + px(6);
    }

    // Privacy & auto-lock section at top of More (`...`) menu (main window only).
    if look.input && !is_detached {
        let pv_top_h = px(44);
        let sw_row_h = px(30);
        let pv_h = pv_top_h + if look.privacy_allowed { sw_row_h * 2 } else { 0 };
        let btn_txt = match look.privacy_pending {
            Some(true) => tr("正在开启…", "Turning on…"),
            Some(false) => tr("正在关闭…", "Turning off…"),
            None if look.privacy_screen => tr("关闭", "Turn off"),
            None => tr("开启", "Turn on"),
        };
        let btn_w = c.text_width(btn_txt, f_xs) + px(22);
        let btn_h = px(24);
        let btn_l = w - pad - px(8) - btn_w;
        let btn_t = y + (pv_top_h - btn_h) / 2;
        elems.push(MonElem::Fill {
            r: rect(pad + px(4), y, w - pad - px(4), y + pv_h),
            radius: px(8),
            fill: Some(if look.privacy_screen { pal.green_tint } else { pal.hover }),
            outline: look.privacy_screen.then_some((pal.green, 1)),
        });
        elems.push(MonElem::Text {
            r: rect(pad + px(12), y + px(5), btn_l - px(8), y + px(23)),
            text: if look.privacy_screen { tr("隐私屏已开启", "Privacy screen on") } else { tr("隐私屏", "Privacy screen") }.into(),
            color: if look.privacy_screen { pal.green_fg } else if look.privacy_allowed { pal.text } else { pal.text2 },
            center: false,
            font: MonFont::Bold,
        });
        let pv_sub = if !look.privacy_allowed {
            tr("仅免确认设备（我的设备）可用", "Only auto-accept devices (My devices)")
        } else if look.privacy_screen {
            tr("断开后自动锁屏并恢复对方显示", "Locks PC and restores display on disconnect")
        } else {
            tr("开启后，对方屏幕熄屏且本地键鼠失效", "Blacks out remote screen and blocks local input")
        };
        elems.push(MonElem::Text {
            r: rect(pad + px(12), y + px(23), btn_l - px(8), y + px(39)),
            text: pv_sub.into(),
            color: if look.privacy_screen { pal.green_fg } else { pal.text3 },
            center: false,
            font: MonFont::Tiny,
        });
        elems.push(MonElem::Button {
            r: rect(btn_l, btn_t, btn_l + btn_w, btn_t + btn_h),
            radius: btn_h / 2,
            text: btn_txt.into(),
            action: MonAction::TogglePrivacy,
            style: if look.privacy_screen { BtnStyle::Danger } else { BtnStyle::Chip },
            active: !look.privacy_screen && look.privacy_allowed && look.privacy_pending.is_none(),
            disabled: !look.privacy_allowed || look.privacy_pending.is_some(),
            font: MonFont::Tiny,
        });
        if look.privacy_allowed {
            let sw_w = px(28);
            let sw_h = px(16);
            let sw_r = w - pad - px(12);
            let sw_l = sw_r - sw_w;
            let knob_d = px(12);

            // Row 1: Auto-enable privacy screen on connect (per-host).
            let ay = y + pv_top_h;
            elems.push(MonElem::Line { l: pad + px(12), r: w - pad - px(12), y: ay });
            elems.push(MonElem::Button {
                r: rect(pad + px(4), ay, w - pad - px(4), ay + sw_row_h),
                radius: px(6),
                text: String::new(),
                action: MonAction::ToggleAutoPrivacy,
                style: BtnStyle::Row,
                active: false,
                disabled: false,
                font: MonFont::Tiny,
            });
            let sw_t1 = ay + (sw_row_h - sw_h) / 2;
            elems.push(MonElem::Text {
                r: rect(pad + px(12), ay + px(4), sw_l - px(8), ay + sw_row_h - px(4)),
                text: tr("连接此电脑时自动开启", "Auto-enable on connect").into(),
                color: pal.text2,
                center: false,
                font: MonFont::Small,
            });
            elems.push(MonElem::Fill {
                r: rect(sw_l, sw_t1, sw_r, sw_t1 + sw_h),
                radius: sw_h / 2,
                fill: Some(if look.privacy_auto { pal.green } else { pal.slider_track }),
                outline: None,
            });
            let knob_x1 = if look.privacy_auto { sw_r - px(2) - knob_d } else { sw_l + px(2) };
            elems.push(MonElem::Fill {
                r: rect(knob_x1, sw_t1 + px(2), knob_x1 + knob_d, sw_t1 + px(2) + knob_d),
                radius: knob_d / 2,
                fill: Some(pal.slider_knob),
                outline: None,
            });

            // Row 2: Lock host on disconnect (per-host; forced on while privacy screen is active).
            let ly = ay + sw_row_h;
            let lock_effective = look.privacy_screen || look.lock_on_disconnect;
            elems.push(MonElem::Line { l: pad + px(12), r: w - pad - px(12), y: ly });
            elems.push(MonElem::Button {
                r: rect(pad + px(4), ly, w - pad - px(4), ly + sw_row_h),
                radius: px(6),
                text: String::new(),
                action: MonAction::ToggleLockOnDisconnect,
                style: BtnStyle::Row,
                active: false,
                disabled: look.privacy_screen,
                font: MonFont::Tiny,
            });
            let sw_t2 = ly + (sw_row_h - sw_h) / 2;
            elems.push(MonElem::Text {
                r: rect(pad + px(12), ly + px(4), sw_l - px(8), ly + sw_row_h - px(4)),
                text: if look.privacy_screen {
                    tr("断开后自动锁屏（隐私屏已强制开启）", "Auto-lock on disconnect (forced by privacy)")
                } else {
                    tr("断开后自动锁屏（不开隐私屏也生效）", "Auto-lock on disconnect (even without privacy)")
                }
                .into(),
                color: if look.privacy_screen { pal.text3 } else { pal.text2 },
                center: false,
                font: MonFont::Small,
            });
            elems.push(MonElem::Fill {
                r: rect(sw_l, sw_t2, sw_r, sw_t2 + sw_h),
                radius: sw_h / 2,
                fill: Some(if lock_effective { pal.green } else { pal.slider_track }),
                outline: None,
            });
            let knob_x2 = if lock_effective { sw_r - px(2) - knob_d } else { sw_l + px(2) };
            elems.push(MonElem::Fill {
                r: rect(knob_x2, sw_t2 + px(2), knob_x2 + knob_d, sw_t2 + px(2) + knob_d),
                radius: knob_d / 2,
                fill: Some(pal.slider_knob),
                outline: None,
            });
        }
        y += pv_h + px(6);
        elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
        y += px(4);
    }

    let rh = px(34);
    for (icon_kind, title, hint, action) in items {
        elems.push(MonElem::Button {
            r: rect(pad, y, w - pad, y + rh),
            radius: px(8),
            text: String::new(),
            action,
            style: BtnStyle::Row,
            active: false,
            disabled: false,
            font: MonFont::Regular,
        });
        elems.push(MonElem::ActionIcon {
            cx: pad + px(16),
            cy: y + rh / 2,
            kind: icon_kind,
            color: pal.text2,
        });
        let right_r = if let Some(h) = hint {
            let hw = c.text_width(h, f_xs);
            elems.push(MonElem::Text {
                r: rect(w - pad - px(10) - hw - 2, y, w - pad - px(10), y + rh),
                text: h.into(),
                color: pal.text3,
                center: false,
                font: MonFont::Tiny,
            });
            w - pad - px(10) - hw - px(12)
        } else {
            w - pad - px(10)
        };
        elems.push(MonElem::Text {
            r: rect(pad + px(34), y, right_r, y + rh),
            text: title.into(),
            color: pal.text,
            center: false,
            font: MonFont::Regular,
        });
        y += rh;
    }
    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

fn no_display_card_layout(px: &dyn Fn(i32) -> i32, st: &State, look: &Look, pal: &Pal) -> MonLayout {
    if look.host_mac {
        return mac_host::no_display_card_layout(px, look, pal);
    }
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f = c.font(px(13), false);
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);

    if look.vdriver_status == VDRIVER_INSTALLED && look.input && st.no_disp_create_open {
        let w = px(440);
        let pad_x = px(16);
        let mut elems = Vec::new();
        let mut y = px(18);
        elems.push(MonElem::Text {
            r: rect(pad_x + px(6), y, w - pad_x - px(6), y + px(22)),
            text: tr("对方没有显示器，新建一块虚拟屏", "Remote PC has no display — create one").into(),
            color: pal.text,
            center: false,
            font: MonFont::Bold,
        });
        y += px(28);
        if let Some(err) = &look.vdisplay_error {
            elems.push(MonElem::Text {
                r: rect(pad_x + px(6), y, w - pad_x - px(6), y + px(18)),
                text: err.clone(),
                color: pal.red_fg,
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
            pal,
            w,
            pad_x,
            &mut y,
            MonAction::CancelNoDisplayCreate,
            &mut elems,
        );
        return MonLayout { size: (w, y + px(14)), radius: px(14), elems };
    }

    // Centered hint card
    let w = px(352);
    let pad = px(22);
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
        color: pal.text,
        center: true,
        font: MonFont::Bold,
    });
    y += px(26);
    elems.push(MonElem::Text {
        r: rect(pad, y, w - pad, y + px(18)),
        text: sub.into(),
        color: if look.vdriver_status == VDRIVER_FAILED { pal.red_fg } else { pal.text2 },
        center: true,
        font: MonFont::Small,
    });
    y += px(22);

    if let Some(err) = &look.vdisplay_error {
        elems.push(MonElem::Text {
            r: rect(pad, y, w - pad, y + px(18)),
            text: err.clone(),
            color: pal.red_fg,
            center: true,
            font: MonFont::Tiny,
        });
        y += px(20);
    }

    if let Some((btxt, action)) = btn {
        y += px(10);
        let bh = px(32);
        let is_add = matches!(action, MonAction::OpenNoDisplayCreate);
        let txt_w = c.text_width(btxt, f);
        let plus_span = if is_add { px(14) } else { 0 };
        let content_w = plus_span + txt_w;
        let bw = (content_w + px(34)).min(w - pad * 2);
        let bl = (w - bw) / 2;
        elems.push(MonElem::Button {
            r: rect(bl, y, bl + bw, y + bh),
            radius: bh / 2,
            text: if is_add { String::new() } else { btxt.into() },
            action,
            style: BtnStyle::Primary,
            active: false,
            disabled: false,
            font: MonFont::Regular,
        });
        if is_add {
            let start_x = bl + (bw - content_w) / 2;
            elems.push(MonElem::PlusIcon {
                cx: start_x + px(4),
                cy: y + bh / 2,
                half: px(4),
                color: 0xffffff,
            });
            elems.push(MonElem::Text {
                r: rect(start_x + plus_span, y, bl + bw - px(8), y + bh),
                text: btxt.into(),
                color: 0xffffff,
                center: false,
                font: MonFont::Regular,
            });
        }
        y += bh;
    }

    MonLayout { size: (w, y + pad), radius: px(14), elems }
}

fn paint_action_icon(c: &Canvas, px: &dyn Fn(i32) -> i32, cx: i32, cy: i32, kind: ActionIconKind, color: u32) {
    let s = px(16) as f32 / 16.0;
    let (ox, oy) = (cx as f32 - 7.0 * s, cy as f32 - 7.0 * s);
    let pt = |x: f32, y: f32| (ox + x * s, oy + y * s);
    let sw = 1.4 * s;
    let col = rgb(color);
    let ln = |pts: &[(f32, f32)]| c.lines(&pts.iter().map(|&(x, y)| pt(x, y)).collect::<Vec<_>>(), sw, col);
    match kind {
        ActionIconKind::Popout => {
            // Apple SF Symbols `arrow.up.forward.square`-inspired pop-out icon.
            let psw = 1.35 * s;
            let pln = |pts: &[(f32, f32)]| c.lines(&pts.iter().map(|&(x, y)| pt(x, y)).collect::<Vec<_>>(), psw, col);
            pln(&[
                (6.2, 2.5),
                (3.4, 2.5),
                (2.5, 3.4),
                (2.5, 10.6),
                (3.4, 11.5),
                (10.6, 11.5),
                (11.5, 10.6),
                (11.5, 7.8),
            ]);
            pln(&[(8.1, 2.5), (11.5, 2.5), (11.5, 5.9)]);
            pln(&[(6.4, 7.6), (11.3, 2.7)]);
        }
        ActionIconKind::PullWindow => {
            // Compact window box with pull-in arrow.
            ln(&[(2.0, 2.5), (12.0, 2.5), (12.0, 11.5), (2.0, 11.5), (2.0, 2.5)]);
            ln(&[(2.0, 5.2), (12.0, 5.2)]);
            ln(&[(8.8, 7.2), (5.4, 9.6)]);
            ln(&[(5.4, 7.2), (5.4, 9.6), (7.8, 9.6)]);
        }
        ActionIconKind::GameMouse => {
            ln(&[(7.0, 1.0), (7.0, 5.0)]);
            ln(&[(7.0, 9.0), (7.0, 13.0)]);
            ln(&[(1.0, 7.0), (5.0, 7.0)]);
            ln(&[(9.0, 7.0), (13.0, 7.0)]);
        }
        ActionIconKind::SendSas => {
            // Keyboard glyph.
            ln(&[(1.5, 3.5), (12.5, 3.5), (12.5, 10.5), (1.5, 10.5), (1.5, 3.5)]);
            ln(&[(3.8, 7.0), (3.9, 7.0)]);
            ln(&[(6.0, 7.0), (6.1, 7.0)]);
            ln(&[(8.2, 7.0), (10.5, 7.0)]);
        }
        ActionIconKind::Terminal => {
            // Terminal >_ glyph.
            ln(&[(1.5, 2.5), (12.5, 2.5), (12.5, 11.5), (1.5, 11.5), (1.5, 2.5)]);
            ln(&[(3.8, 5.5), (6.0, 7.2), (3.8, 8.9)]);
            ln(&[(7.2, 9.2), (10.2, 9.2)]);
        }
        ActionIconKind::Guide => {
            // Open book / guide glyph.
            ln(&[(1.8, 3.0), (6.4, 3.8), (6.4, 11.4), (1.8, 10.6), (1.8, 3.0)]);
            ln(&[(12.2, 3.0), (7.6, 3.8), (7.6, 11.4), (12.2, 10.6), (12.2, 3.0)]);
        }
        ActionIconKind::ForceQuit => {
            // Stop sign with a cross.
            ln(&[(4.8, 1.5), (9.2, 1.5), (12.5, 4.8), (12.5, 9.2), (9.2, 12.5), (4.8, 12.5), (1.5, 9.2), (1.5, 4.8), (4.8, 1.5)]);
            ln(&[(5.0, 5.0), (9.0, 9.0)]);
            ln(&[(9.0, 5.0), (5.0, 9.0)]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_mon_layout(
    c: &mut Canvas,
    m: &MonLayout,
    at: POINT,
    px: &dyn Fn(i32) -> i32,
    f: HFONT,
    f_sm: HFONT,
    st: &State,
    pal: &Pal,
    hits_out: &mut Vec<(MonAction, RECT)>,
) {
    let f_bold = c.font_weight(px(14), 600);
    let f_xs = c.font(px(11), false);
    let pick_font = |mf: MonFont| match mf {
        MonFont::Regular => f,
        MonFont::Bold => f_bold,
        MonFont::Small => f_sm,
        MonFont::Tiny => f_xs,
    };
    let (dx, dy) = (at.x, at.y);
    let glass = c.is_glass();
    if !glass {
        let r = rect(dx, dy, dx + m.size.0, dy + m.size.1);
        c.round(&r, m.radius, Some(rgb(pal.pop_bg)), None);
    }
    for elem in &m.elems {
        match elem {
            MonElem::Fill { r: er, radius, fill, outline } => {
                if glass {
                    let fa = if *fill == Some(pal.tag_host_bg) {
                        if theme::light() { (0x000000, 0.065) } else { (0xffffff, 0.10) }
                    } else if *fill == Some(pal.tag_temp_bg) {
                        if theme::light() { (0x6d47d9, 0.12) } else { (0x9c82ff, 0.20) }
                    } else if *fill == Some(pal.tag_auto_bg) {
                        if theme::light() { (0x28b44c, 0.13) } else { (0x30d158, 0.18) }
                    } else if *fill == Some(pal.red_tint) {
                        if theme::light() { (0xe0352b, 0.13) } else { (0xff453a, 0.20) }
                    } else {
                        (fill.unwrap_or(0), 0.72)
                    };
                    c.round_alpha(
                        &moved(er, dx, dy),
                        *radius,
                        fill.map(|_| (rgb(fa.0), fa.1)),
                        outline.map(|(col, w)| (rgb(col), 0.55, w)),
                    );
                } else {
                    c.round(&moved(er, dx, dy), *radius, fill.map(rgb), outline.map(|(col, w)| (rgb(col), w)));
                }
            }
            MonElem::Radio { cx, cy, r: cr, active } => {
                let ring = if *active { pal.radio_on } else { pal.radio_off };
                c.circle(dx + cx, dy + cy, *cr, None, Some((rgb(ring), px(2).max(1))));
                if *active {
                    c.circle(dx + cx, dy + cy, px(2).max(2), Some(rgb(pal.radio_on)), None);
                }
            }
            MonElem::PlusIcon { cx, cy, half, color } => {
                let (x, y, h) = ((dx + cx) as f32, (dy + cy) as f32, *half as f32);
                let sw = (px(16) as f32 / 16.0) * 1.6;
                c.lines(&[(x - h, y), (x + h, y)], sw, rgb(*color));
                c.lines(&[(x, y - h), (x, y + h)], sw, rgb(*color));
            }
            MonElem::ActionIcon { cx, cy, kind, color } => {
                paint_action_icon(c, px, dx + cx, dy + cy, *kind, *color);
            }
            MonElem::Line { l, r: lr, y } => {
                if glass {
                    c.fill_alpha(&rect(dx + l, dy + y, dx + lr, dy + y + 1), rgb(pal.glass_sep.0), pal.glass_sep.1);
                } else {
                    c.fill(&rect(dx + l, dy + y, dx + lr, dy + y + 1), rgb(pal.sep));
                }
            }
            MonElem::Text { r: tr_, text, color, center, font } => {
                c.text(&moved(tr_, dx, dy), text, pick_font(*font), rgb(*color), *center);
            }
            MonElem::Button { r: br, radius, text, action, style, active, disabled, font } => {
                let dr = moved(br, dx, dy);
                let idx = hits_out.len();
                let hot = !*disabled && st.mon_hover == Some(idx);
                let down = hot && st.mon_pressed == Some(idx);
                let text_col = if glass {
                    match style {
                        BtnStyle::Row => {
                            if hot {
                                c.round_alpha(&dr, *radius, Some((rgb(pal.glass_hover.0), pal.glass_hover.1)), None);
                            }
                            pal.text
                        }
                        BtnStyle::Chip => {
                            if *active {
                                let bg = match (hot, down) {
                                    (_, true) => pal.chip_on_down,
                                    (true, false) => pal.chip_on_hover,
                                    _ => pal.chip_on,
                                };
                                c.round_alpha(&dr, *radius, Some((rgb(bg), 0.94)), None);
                                pal.chip_on_fg
                            } else {
                                let (col, a) = if hot { pal.glass_chip_hover } else { pal.glass_chip_bg };
                                c.round_alpha(&dr, *radius, Some((rgb(col), a)), None);
                                pal.text
                            }
                        }
                        BtnStyle::Ghost => {
                            if hot {
                                c.round_alpha(&dr, *radius, Some((rgb(pal.glass_hover.0), pal.glass_hover.1)), None);
                            }
                            if hot { pal.text } else { pal.text2 }
                        }
                        BtnStyle::SubtleIcon => {
                            let (col, a) = if down {
                                if theme::light() { (0x000000, 0.14) } else { (0xffffff, 0.21) }
                            } else if hot {
                                pal.glass_chip_hover
                            } else {
                                pal.glass_chip_bg
                            };
                            let rim = if theme::light() {
                                (rgb(0x000000), if hot { 0.10 } else { 0.06 }, 1)
                            } else {
                                (rgb(0xffffff), if hot { 0.14 } else { 0.08 }, 1)
                            };
                            c.round_alpha(&dr, *radius, Some((rgb(col), a)), Some(rim));
                            if hot { pal.text } else { pal.text2 }
                        }
                        BtnStyle::Primary => {
                            if *disabled {
                                c.round_alpha(&dr, *radius, Some((rgb(pal.primary), 0.35)), None);
                                pal.text2
                            } else {
                                let bg = match (hot, down) {
                                    (_, true) => pal.primary_down,
                                    (true, false) => pal.primary_hover,
                                    _ => pal.primary,
                                };
                                c.round_alpha(&dr, *radius, Some((rgb(bg), 0.95)), None);
                                0xffffff
                            }
                        }
                        BtnStyle::Danger => {
                            let (col, a) = match (hot, down) {
                                (_, true) => pal.glass_disc_down,
                                (true, false) => pal.glass_disc_hover,
                                _ => pal.glass_disc_bg,
                            };
                            c.round_alpha(&dr, *radius, Some((rgb(col), a)), None);
                            if hot { 0xffffff } else { pal.red_fg }
                        }
                    }
                } else {
                    let (fill, tc): (Option<u32>, u32) = match style {
                        BtnStyle::Row => (if hot { Some(pal.hover) } else { None }, pal.text),
                        BtnStyle::Chip => {
                            let bg = match (*active, hot, down) {
                                (true, _, true) => pal.chip_on_down,
                                (true, true, _) => pal.chip_on_hover,
                                (true, false, _) => pal.chip_on,
                                (false, true, _) => pal.chip_hover,
                                (false, false, _) => pal.chip_bg,
                            };
                            (Some(bg), if *active { pal.chip_on_fg } else { pal.text })
                        }
                        BtnStyle::Ghost => {
                            let bg = if hot { Some(pal.hover) } else { None };
                            let tc = if hot { pal.text } else { pal.text2 };
                            (bg, tc)
                        }
                        BtnStyle::SubtleIcon => {
                            let bg = match (hot, down) {
                                (_, true) => pal.down,
                                (true, false) => pal.chip_hover,
                                _ => pal.chip_bg,
                            };
                            (Some(bg), if hot { pal.text } else { pal.text2 })
                        }
                        BtnStyle::Primary => {
                            if *disabled {
                                (Some(mix(pal.pop_bg, pal.primary, 0.40)), mix(pal.pop_bg, 0xffffff, 0.45))
                            } else {
                                let bg = match (hot, down) {
                                    (_, true) => pal.primary_down,
                                    (true, false) => pal.primary_hover,
                                    _ => pal.primary,
                                };
                                (Some(bg), 0xffffff)
                            }
                        }
                        BtnStyle::Danger => {
                            let bg = match (hot, down) {
                                (_, true) => pal.danger_down,
                                (true, false) => pal.danger_hover,
                                _ => pal.danger_bg,
                            };
                            (Some(bg), pal.red_fg)
                        }
                    };
                    if fill.is_some() {
                        let outline = if (matches!(style, BtnStyle::Chip) && !*active)
                            || matches!(style, BtnStyle::SubtleIcon)
                        {
                            Some((rgb(pal.chip_edge), 1))
                        } else {
                            None
                        };
                        c.round(&dr, *radius, fill.map(rgb), outline);
                    }
                    tc
                };
                if !text.is_empty() {
                    c.text(&dr, text, pick_font(*font), rgb(text_col), true);
                }
                if matches!(style, BtnStyle::SubtleIcon) && matches!(action, MonAction::Detach(..)) {
                    paint_action_icon(c, px, (dr.left + dr.right) / 2, (dr.top + dr.bottom) / 2, ActionIconKind::Popout, text_col);
                }
                if !*disabled {
                    hits_out.push((action.clone(), dr));
                }
            }
            MonElem::Input { r: ir, text, field } => {
                let dr = moved(ir, dx, dy);
                let focused = st.mon_field == Some(*field);
                if glass {
                    let (bg, bga) = if focused { pal.glass_input_focus } else { pal.glass_input_bg };
                    let rim = if focused { (rgb(pal.primary), 0.90, 1) } else { (rgb(pal.glass_input_edge.0), pal.glass_input_edge.1, 1) };
                    if focused {
                        c.round_alpha(&rect(dr.left - 2, dr.top - 2, dr.right + 2, dr.bottom + 2), px(10), None, Some((rgb(pal.primary), 0.25, 2)));
                    }
                    c.round_alpha(&dr, px(8), Some((rgb(bg), bga)), Some(rim));
                } else {
                    let bg = if focused { pal.input_focus } else { pal.input_bg };
                    let outline = if focused { (pal.primary, 1) } else { (pal.input_edge, 1) };
                    if focused {
                        c.round(
                            &rect(dr.left - 2, dr.top - 2, dr.right + 2, dr.bottom + 2),
                            px(10),
                            None,
                            Some((rgb(mix(pal.pop_bg, pal.primary, 0.25)), 2)),
                        );
                    }
                    c.round(&dr, px(8), Some(rgb(bg)), Some((rgb(outline.0), outline.1)));
                }
                let shown = if focused { format!("{text}|") } else { text.clone() };
                c.text(&dr, &shown, f_sm, rgb(pal.text), true);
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
    window::clear_vdisplay_error();
    if !window::try_send_ctrl(Msg::VirtualDisplayCreate {
        width: w,
        height: h,
        hz,
        dpi_percent: follow.dpi_percent,
        auto: is_no_display,
    }) {
        window::set_vdisplay_error(tr("连接已断开，未发送创建请求", "Disconnected; display creation was not sent").into());
        return;
    }
    st.mon_field = None;
    st.monitor_menu = false;
    st.mon_view = MonView::List;
    st.no_disp_create_open = false;
    window::request_remote_windows(false);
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
}

fn run_mon_action(st: &mut State, action: MonAction) {
    match action {
        MonAction::SetMonitorDpi(id, dpi) => window::set_monitor_dpi(id, dpi),
        MonAction::ToggleRememberMonitorDpi => {
            if !window::input() {
                return;
            }
            window::toggle_remember_monitor_dpi();
        }
        MonAction::SelectMonitor(idx, id) => {
            let (_, list) = window::monitors_list();
            let Some(index) = resolve_monitor_row(&list, idx, &id) else { return };
            window::select_monitor_index(index);
            st.monitor_menu = false;
            st.mon_view = MonView::List;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_hover_since = None;
            st.mon_pressed = None;
            if !window::detached() {
                window::request_remote_windows(false);
            }
        }
        MonAction::Detach(id, label, private) => {
            crate::view::detach_display(id, label, private);
            st.monitor_menu = false;
            st.mon_view = MonView::List;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_hover_since = None;
            st.mon_pressed = None;
            window::request_remote_windows(false);
        }
        MonAction::CloseVirtual(id) => {
            if st.mon_closing.contains(&id) {
                return;
            }
            if window::privacy_screen() {
                let (current, list) = window::monitors_list();
                if list.get(current).is_some_and(|m| m.id == id) {
                    return;
                }
            }
            window::clear_vdisplay_error();
            if window::try_send_ctrl(Msg::VirtualDisplayClose { id: id.clone() }) {
                st.mon_closing.insert(id);
            } else {
                window::set_vdisplay_error(tr("连接已断开，未发送关闭请求", "Disconnected; display closure was not sent").into());
            }
        }
        MonAction::PullWindow(hwnd) => {
            let (cur, _) = window::monitors_list();
            window::move_window_to_monitor(hwnd, cur);
            st.monitor_menu = false;
            st.mon_view = MonView::List;
            st.mon_field = None;
            window::request_remote_windows(false);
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
            window::clear_privacy_error();
        }
        MonAction::TogglePrivacy => {
            if !window::privacy_allowed() {
                return;
            }
            // A Mac covers its displays itself; no driver to install first.
            if !window::privacy_screen() && !quality::host_mac() && window::vdriver_status().0 != VDRIVER_INSTALLED {
                st.more_menu = false;
                st.monitor_menu = true;
                st.mon_view = MonView::Create;
                st.mon_hover = None;
                st.mon_pressed = None;
            } else {
                window::clear_vdisplay_error();
                window::request_privacy_screen(!window::privacy_screen());
            }
        }
        MonAction::ToggleAutoPrivacy => {
            if !window::privacy_allowed() {
                return;
            }
            quality::toggle_auto_privacy();
        }
        MonAction::ToggleLockOnDisconnect => {
            if !window::privacy_allowed() || window::privacy_screen() {
                return;
            }
            let on = quality::toggle_lock_on_disconnect();
            window::send_ctrl(Msg::SetLockOnDisconnect { on });
        }
        MonAction::ToggleRememberVdisplays => {
            if !window::input() || window::detached() {
                return;
            }
            window::toggle_remember_vdisplays();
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
        MonAction::MoreGameMouse => {
            st.more_menu = false;
            window::request_game_mouse(); // activate after this popup has closed
        }
        MonAction::MoreSendSas => {
            st.more_menu = false;
            st.more_guide = false;
            window::send_sas();
        }
        MonAction::MoreTerminal => {
            st.more_menu = false;
            st.more_guide = false;
            crate::term::open_for_session();
        }
        MonAction::MoreOpenGuide => {
            st.more_guide = true;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::MoreBackFromGuide => {
            st.more_guide = false;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::MoreOpenMacKeys => {
            st.more_mac_keys = true;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::MoreBackFromMacKeys => {
            st.more_mac_keys = false;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::SendMacShortcut(i) => {
            if let Some(k) = crate::mac_keys::SHORTCUTS.get(i) {
                st.more_menu = false;
                st.more_mac_keys = false;
                window::send_chord(k.scans);
            }
        }
    }
}

fn paint_tip(c: &Canvas, r: &RECT, px: &dyn Fn(i32) -> i32, f: HFONT, text: &str, pal: &Pal) {
    if !c.is_glass() {
        c.round(r, px(8), Some(rgb(pal.pop_bg)), None);
    }
    c.text(r, text, f, rgb(pal.text), true);
}

fn owner_geom(owner: HWND) -> (i32, i32, i32, i32) {
    let (origin, client_w) = owner_top(owner);
    let dpi = gdi::scale(owner)(96);
    (origin.x, origin.y, client_w, dpi)
}

struct TabPlan {
    pos: POINT,
    w: i32,
    h: i32,
    pill_w: i32,
    pill_h: i32,
    pill_y: i32,
    alpha: f32,
    active: bool,
}

struct SyncPlan {
    pop_hwnd: HWND,
    tip_hwnd: HWND,
    tab_hwnd: HWND,
    theme_changed: bool,
    tip_changed: bool,
    start_anim: bool,
    bar: Option<RECT>,
    pop: Option<RECT>,
    tip: Option<RECT>,
    tab: Option<TabPlan>,
}

/// Computes the left X coordinate for a top-edge element of width `w` anchored
/// at `ratio` (`0.0..=1.0`) within `[origin_x, origin_x + client_w]`, clamped
/// with `margin` padding from both edges.
fn anchored_left(origin_x: i32, client_w: i32, w: i32, ratio: f32, margin: i32) -> i32 {
    let min_l = origin_x + margin;
    let max_l = (origin_x + client_w - margin - w).max(min_l);
    let center = origin_x as f32 + client_w as f32 * ratio.clamp(0.0, 1.0);
    let ideal = (center - w as f32 / 2.0).round() as i32;
    ideal.clamp(min_l, max_l)
}

/// Updates the normalized horizontal center ratio after dragging by `dx` pixels.
fn dragged_tab_ratio(start_ratio: f32, dx: i32, client_w: i32, tab_w: i32, margin: i32) -> f32 {
    if client_w <= 0 {
        return start_ratio.clamp(0.0, 1.0);
    }
    let min_center = (margin + tab_w / 2) as f32;
    let max_center = (client_w - margin - tab_w / 2).max(margin + tab_w / 2) as f32;
    let start_center = (client_w as f32 * start_ratio.clamp(0.0, 1.0)).clamp(min_center, max_center);
    let next_center = (start_center + dx as f32).clamp(min_center, max_center);
    (next_center / client_w as f32).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowOp {
    /// Set final bounds while still hidden before showing.
    pre_bounds: bool,
    /// Show the hidden window and bring it to the top of owned popups once.
    show_top: bool,
    /// Move/resize an already-visible window without touching Z-order.
    reposition: Option<SET_WINDOW_POS_FLAGS>,
    /// Repaint the window synchronously.
    paint: bool,
}

fn plan_window_op(was_visible: bool, cur: Option<RECT>, target: RECT, repaint: bool) -> WindowOp {
    let (w, h) = ((target.right - target.left).max(1), (target.bottom - target.top).max(1));
    let (moved, resized) = match cur {
        Some(c) => (c.left != target.left || c.top != target.top, (c.right - c.left) != w || (c.bottom - c.top) != h),
        None => (true, true),
    };
    if !was_visible {
        return WindowOp {
            pre_bounds: moved || resized,
            show_top: true,
            reposition: None,
            paint: true,
        };
    }
    let reposition = if moved || resized {
        let mut flags = SWP_NOACTIVATE | SWP_NOZORDER;
        if !moved {
            flags |= SWP_NOMOVE;
        }
        if !resized {
            flags |= SWP_NOSIZE;
        }
        Some(flags)
    } else {
        None
    };
    WindowOp {
        pre_bounds: false,
        show_top: false,
        reposition,
        paint: repaint || resized,
    }
}

fn show(hwnd: HWND, on: bool) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        if IsWindowVisible(hwnd).as_bool() != on {
            let _ = ShowWindow(hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

fn place_and_paint(hwnd: HWND, r: RECT, repaint: bool) {
    if hwnd.0.is_null() {
        return;
    }
    let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
    unsafe {
        let was_visible = IsWindowVisible(hwnd).as_bool();
        let mut cur = RECT::default();
        let cur = GetWindowRect(hwnd, &mut cur).is_ok().then_some(cur);
        let op = plan_window_op(was_visible, cur, r, repaint);
        if op.pre_bounds {
            let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
        }
        if op.show_top {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
        if let Some(flags) = op.reposition {
            let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h, flags);
        }
        if op.paint {
            let _ = InvalidateRect(Some(hwnd), None, false);
            let _ = UpdateWindow(hwnd);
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

fn plan_sync(st: &mut State) -> Option<SyncPlan> {
    sync_mon_pref(st);
    let look = look();
    prune_mon_closing(st, &look);
    if st.stats && look.rows.is_empty() {
        st.stats = false;
    }
    let cur_light = theme::light();
    let cur_trans = theme::transparency_enabled();
    let theme_changed = cur_light != st.last_light || cur_trans != st.last_trans;
    if theme_changed {
        st.last_light = cur_light;
        st.last_trans = cur_trans;
        st.collapsed_drawn = false;
    }
    if look.full != st.full {
        st.full = look.full;
        st.collapsed_drawn = false;
        st.hover = None;
        st.pressed = None;
        st.r_pressed = None;
        st.tab_hover = false;
        st.tab_pressed = false;
        st.tab_dragging = false;
        if look.full {
            let now = Instant::now();
            st.started = now;
            st.last_near = now;
            st.open = true;
            st.t = 1.0;
        }
    }

    let px = gdi::scale(st.owner);
    let pal_pop = pal_popup(look.full);
    let mut start_anim = false;

    if look.full {
        let is_collapsed = st.t == 0.0
            && !look.hold
            && !look.released
            && !look.no_display
            && !st.menu
            && !st.audio_menu
            && !st.monitor_menu
            && !st.more_menu
            && !st.stats
            && st.hover.is_none();
        let geom = owner_geom(st.owner);
        if is_collapsed && st.collapsed_drawn && st.collapsed_geom == geom {
            return None;
        }
        if (look.hold || look.released || look.no_display) && !st.open {
            st.open = true;
            st.last_frame = Instant::now();
            start_anim = true;
        }

        let tip_due = due_tip(st, &look);
        let pop_tip_due = if tip_due.is_none() { due_pop_tip(st) } else { None };
        let tip_str = tip_due
            .as_ref()
            .map(|t| t.1.as_str())
            .or_else(|| pop_tip_due.as_ref().map(|t| t.1.as_str()));
        let m = measure(&px, &IN_BAR, &look, tip_str);
        let h = px(BAR_H);
        let fy = px(BAR_FLOAT_Y);
        let lay = layout(&px, &IN_BAR, h, px(6), m.badge_w, m.end_w, m.note_w, &look);
        let bar_w = lay.right + if lay.note.is_some() { px(12) } else { px(6) };

        let (origin, client_w) = owner_top(st.owner);
        let bar_l = anchored_left(origin.x, client_w, bar_w, st.tab_x_ratio, px(12));
        let e = eased(st.t);
        let off = ((1.0 - e) * (fy + h + px(14)) as f32).round() as i32;
        let bar_t = origin.y + fy - off;
        let bar_rect = rect(bar_l, bar_t, bar_l + bar_w, bar_t + h);
        st.bar_screen = bar_rect;
        st.parts = lay.parts;

        let show_bar = e > 0.02;
        let bar = show_bar.then_some(bar_rect);

        let (pop_size, has_pop) = popup_size(&px, st, &look, m.key_w, m.value_w, pal_pop);
        let pop = if has_pop && show_bar {
            let (pw, ph) = pop_size;
            let pl = anchored_left(origin.x, client_w, pw, st.tab_x_ratio, px(6));
            let pt = bar_rect.bottom + px(8);
            let work = work_area(st.owner);
            let pr = clamp_rect(rect(pl, pt, pl + pw, pt + ph), &work, px(6));
            Some(pr)
        } else {
            None
        };
        st.panel_screen = pop;
        if pop.is_none() {
            st.chips.clear();
            st.sliders.clear();
            st.mon_hits.clear();
        }

        let mut tip_changed = false;
        let tip = if show_bar
            && let Some((p, text)) = tip_due
            && let Some((_, br)) = st.parts.iter().find(|(q, _)| *q == p)
        {
            let tw = m.tip_w + px(18);
            let tl = bar_rect.left + (br.left + br.right) / 2 - tw / 2;
            let tt = bar_rect.bottom + px(8);
            let work = work_area(st.owner);
            tip_changed = st.tip_text != text;
            st.tip_text = text;
            st.tip_shown = true;
            Some(clamp_rect(rect(tl, tt, tl + tw, tt + px(26)), &work, px(6)))
        } else if let Some((br, text)) = pop_tip_due
            && let Some(pop_rect) = pop
        {
            let tw = m.tip_w + px(18);
            let th = px(26);
            let work = work_area(st.owner);
            let tl = pop_rect.left + (br.left + br.right) / 2 - tw / 2;
            let below = pop_rect.top + br.bottom + px(6);
            let tt = if below + th <= work.bottom - px(6) {
                below
            } else {
                pop_rect.top + br.top - px(6) - th
            };
            tip_changed = st.tip_text != text;
            st.tip_text = text;
            st.tip_shown = true;
            Some(clamp_rect(rect(tl, tt, tl + tw, tt + th), &work, px(6)))
        } else {
            st.tip_shown = false;
            st.tip_text.clear();
            None
        };

        let tab_a = (1.0 - e * 1.4).clamp(0.0, 1.0);
        let tab_active = st.tab_hover || st.tab_pressed || st.tab_dragging;
        let tab = (tab_a > 0.01).then(|| {
            let pill_h = px(if tab_active { BAR_TAB_H + 1 } else { BAR_TAB_H }).max(3);
            let pill_w = px(if tab_active { BAR_TAB_W + 6 } else { BAR_TAB_W });
            let pill_y = px(BAR_TAB_Y);
            let pad_x = px(BAR_TAB_PAD_X);
            let pad_b = px(BAR_TAB_PAD_B);
            let w = px(BAR_TAB_W + 6) + pad_x * 2;
            let h = pill_y + px(BAR_TAB_H + 1).max(3) + pad_b;
            let x = anchored_left(origin.x, client_w, w, st.tab_x_ratio, px(16));
            TabPlan {
                pos: POINT { x, y: origin.y },
                w,
                h,
                pill_w,
                pill_h,
                pill_y,
                alpha: tab_a,
                active: tab_active,
            }
        });

        if is_collapsed {
            st.collapsed_drawn = true;
            st.collapsed_geom = geom;
        } else {
            st.collapsed_drawn = false;
        }

        Some(SyncPlan {
            pop_hwnd: st.pop_hwnd,
            tip_hwnd: st.tip_hwnd,
            tab_hwnd: st.tab_hwnd,
            theme_changed,
            tip_changed,
            start_anim,
            bar,
            pop,
            tip,
            tab,
        })
    } else {
        st.collapsed_drawn = false;
        st.parts.clear();
        st.bar_screen = RECT::default();

        let tip_due = due_tip(st, &look);
        let pop_tip_due = if tip_due.is_none() { due_pop_tip(st) } else { None };
        let tip_str = tip_due
            .as_ref()
            .map(|t| t.1.as_str())
            .or_else(|| pop_tip_due.as_ref().map(|t| t.1.as_str()));
        let m = measure(&px, &IN_CAPTION, &look, tip_str);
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
        let (origin, client_w) = owner_top(owner);

        let pop = if st.stats && !look.rows.is_empty() {
            find(Hot::Part(Part::Badge)).map(|b| {
                let (w, h) = panel_size(&px, &look, m.key_w, m.value_w);
                let top = b.bottom + px(8);
                clamp_rect(rect(b.left - px(6), top, b.left - px(6) + w, top + h), &work, px(6))
            })
        } else if st.menu {
            find(Hot::Part(Part::Quality)).map(|b| {
                let (w, h) = menu_layout(&px).size;
                let l = (b.left - px(6)).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
                clamp_rect(rect(l, b.bottom + px(8), l + w, b.bottom + px(8) + h), &work, px(6))
            })
        } else if st.audio_menu {
            find(Hot::Part(Part::Audio)).map(|b| {
                let (w, h) = audio_menu_layout(&px).size;
                let l = (b.left - px(6)).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
                clamp_rect(rect(l, b.bottom + px(8), l + w, b.bottom + px(8) + h), &work, px(6))
            })
        } else if st.monitor_menu {
            find(Hot::Part(Part::Monitor)).map(|b| {
                let (w, h) = monitor_menu_layout(&px, st, &look, pal_pop).size;
                let l = (b.left - px(6)).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
                clamp_rect(rect(l, b.bottom + px(8), l + w, b.bottom + px(8) + h), &work, px(6))
            })
        } else if st.more_menu {
            find(Hot::Part(Part::More)).map(|b| {
                let (w, h) = more_menu_layout(&px, st, &look, pal_pop).size;
                let l = ((b.left + b.right) / 2 - w / 2).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
                clamp_rect(rect(l, b.bottom + px(8), l + w, b.bottom + px(8) + h), &work, px(6))
            })
        } else if look.no_display {
            let mut p = POINT::default();
            let mut cr = RECT::default();
            unsafe {
                let _ = ClientToScreen(owner, &mut p);
                let _ = GetClientRect(owner, &mut cr);
            }
            let (cw, ch) = no_display_card_layout(&px, st, &look, pal_pop).size;
            let cap_h = px(CAPTION);
            let cx = p.x + ((cr.right - cw) / 2).max(0);
            let cy = p.y + cap_h + (((cr.bottom - cap_h) - ch) / 2).max(px(24));
            Some(clamp_rect(rect(cx, cy, cx + cw, cy + ch), &work, px(6)))
        } else {
            None
        };
        st.panel_screen = pop;
        if pop.is_none() {
            st.chips.clear();
            st.sliders.clear();
            st.mon_hits.clear();
        }

        let mut tip_changed = false;
        let tip = if let Some((p, text)) = tip_due
            && let Some(r) = find(Hot::Part(p))
        {
            let tw = m.tip_w + px(18);
            let tl = (r.left + r.right) / 2 - tw / 2;
            tip_changed = st.tip_text != text;
            st.tip_text = text;
            st.tip_shown = true;
            Some(clamp_rect(rect(tl, r.bottom + px(8), tl + tw, r.bottom + px(8) + px(26)), &work, px(6)))
        } else if let Some((br, text)) = pop_tip_due
            && let Some(pop_rect) = pop
        {
            let tw = m.tip_w + px(18);
            let th = px(26);
            let tl = pop_rect.left + (br.left + br.right) / 2 - tw / 2;
            let below = pop_rect.top + br.bottom + px(6);
            let tt = if below + th <= work.bottom - px(6) {
                below
            } else {
                pop_rect.top + br.top - px(6) - th
            };
            tip_changed = st.tip_text != text;
            st.tip_text = text;
            st.tip_shown = true;
            Some(clamp_rect(rect(tl, tt, tl + tw, tt + th), &work, px(6)))
        } else {
            st.tip_shown = false;
            st.tip_text.clear();
            None
        };

        Some(SyncPlan {
            pop_hwnd: st.pop_hwnd,
            tip_hwnd: st.tip_hwnd,
            tab_hwnd: st.tab_hwnd,
            theme_changed,
            tip_changed,
            start_anim: false,
            bar: None,
            pop,
            tip,
            tab: None,
        })
    }
}

fn popup_size(
    px: &dyn Fn(i32) -> i32,
    st: &State,
    look: &Look,
    key_w: i32,
    value_w: i32,
    pal: &Pal,
) -> ((i32, i32), bool) {
    if st.menu {
        (menu_layout(px).size, true)
    } else if st.audio_menu {
        (audio_menu_layout(px).size, true)
    } else if st.monitor_menu {
        (monitor_menu_layout(px, st, look, pal).size, true)
    } else if st.more_menu {
        (more_menu_layout(px, st, look, pal).size, true)
    } else if st.stats && !look.rows.is_empty() {
        (panel_size(px, look, key_w, value_w), true)
    } else if look.no_display {
        (no_display_card_layout(px, st, look, pal).size, true)
    } else {
        ((0, 0), false)
    }
}

fn draw_tab_window(tab_hwnd: HWND, tab: &TabPlan) {
    if tab_hwnd.0.is_null() {
        return;
    }
    let c = Canvas::offscreen(tab.w, tab.h, rgb(0x000000));
    let pw = tab.pill_w as f32;
    let ph = tab.pill_h as f32;
    let pl = (tab.w as f32 - pw) / 2.0;
    let pt = tab.pill_y as f32;
    let tr = [pl, pt, pl + pw, pt + ph];
    let trad = ph / 2.0;
    // Soft 1px dark rim around the frosted white pill so it remains legible
    // over both bright maximized browser titlebars and dark wallpapers.
    let rim = [pl - 1.0, pt - 1.0, pl + pw + 1.0, pt + ph + 1.0];
    let rim_rad = trad + 1.0;
    let fill_max = if tab.active { 0.92 } else { 0.54 };
    let rim_max = if tab.active { 0.30 } else { 0.20 };
    // Keep alpha >= 1/255 across the slim hit-box so UpdateLayeredWindow
    // routes clicks anywhere on the top-edge target to tab_wndproc.
    let hit_floor = if tab.alpha > 0.5 { 1.0 / 255.0 } else { 0.0 };
    c.present_layered_with(tab_hwnd, tab.pos.x, tab.pos.y, |x, y, _| {
        let fill_cov = coverage(tr, trad, x, y) * tab.alpha;
        let rim_cov = (coverage(rim, rim_rad, x, y) * tab.alpha - fill_cov).max(0.0);
        let fa = fill_cov * fill_max;
        let ra = rim_cov * rim_max;
        let a = (fa + ra).clamp(hit_floor, 1.0);
        let r = 248.0 * fa + 18.0 * ra;
        let g = 249.0 * fa + 20.0 * ra;
        let b = 252.0 * fa + 26.0 * ra;
        ([r, g, b], a)
    });
    unsafe {
        if !IsWindowVisible(tab_hwnd).as_bool() {
            let _ = SetWindowPos(
                tab_hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

fn sync_ui(hwnd: HWND, dirty: SyncDirty) {
    let Some(plan) = with(plan_sync).flatten() else {
        return;
    };
    if plan.theme_changed {
        theme::refresh_floating_backdrop(hwnd);
        theme::refresh_floating_backdrop(plan.pop_hwnd);
        theme::refresh_floating_backdrop(plan.tip_hwnd);
    }
    if plan.start_anim {
        unsafe {
            SetTimer(Some(hwnd), TIMER_ANIMATE, 15, None);
        }
    }
    let bar_paint = dirty.bar || plan.theme_changed;
    let pop_paint = dirty.pop || plan.theme_changed;
    let tip_paint = dirty.tip || plan.theme_changed || plan.tip_changed;
    match plan.bar {
        Some(r) => place_and_paint(hwnd, r, bar_paint),
        None => show(hwnd, false),
    }
    match plan.pop {
        Some(r) => place_and_paint(plan.pop_hwnd, r, pop_paint),
        None => show(plan.pop_hwnd, false),
    }
    match plan.tip {
        Some(r) => place_and_paint(plan.tip_hwnd, r, tip_paint),
        None => show(plan.tip_hwnd, false),
    }
    match plan.tab {
        Some(ref tab) => draw_tab_window(plan.tab_hwnd, tab),
        None => show(plan.tab_hwnd, false),
    }
}

fn paint_bar_window(hwnd: HWND) {
    let look = look();
    with(|st| {
        let px = gdi::scale(st.owner);
        let k = (px(96) as f32 / 96.0).max(1.0);
        let pf = |v: f32| v * k;
        let pal = pal_full_bar();
        let (tint, tint_a) = if st.bar_glass && theme::transparency_enabled() {
            (pal.glass_tint, pal.glass_bar_a)
        } else {
            (pal.bar_bg, 1.0)
        };
        let mut c = Canvas::begin_glass(hwnd, rgb(tint), tint_a);
        let m = measure(&px, &IN_BAR, &look, None);
        let h = px(BAR_H);
        let lay = layout(&px, &IN_BAR, h, px(6), m.badge_w, m.end_w, m.note_w, &look);
        let f = c.font(px(IN_BAR.font), false);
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
            more_menu: st.more_menu,
            live: st.t > 0.9,
            pal,
        };
        paint_parts(&c, &lay, 0, h, &IN_BAR, &look, &paint);
        st.parts = lay.parts;
    });
}

fn paint_pop_window(hwnd: HWND) {
    let look = look();
    with(|st| {
        prune_mon_closing(st, &look);
        let px = gdi::scale(st.owner);
        let pal = pal_popup(look.full);
        let (tint, tint_a) = if st.pop_glass && theme::transparency_enabled() {
            (pal.glass_tint, pal.glass_pop_a)
        } else {
            (pal.pop_bg, 1.0)
        };
        let mut c = Canvas::begin_glass(hwnd, rgb(tint), tint_a);
        let f = c.font(px(13), false);
        let f_sm = c.font(px(12), false);
        st.chips.clear();
        st.sliders.clear();
        st.mon_hits.clear();
        let at = POINT { x: 0, y: 0 };
        if st.menu {
            let m = menu_layout(&px);
            let (chips, sliders) = paint_menu(&c, &m, at, &px, f, st, pal);
            st.chips = chips;
            st.sliders = sliders;
        } else if st.audio_menu {
            let m = audio_menu_layout(&px);
            let (chips, sliders) = paint_menu(&c, &m, at, &px, f, st, pal);
            st.chips = chips;
            st.sliders = sliders;
        } else if st.monitor_menu {
            let m = monitor_menu_layout(&px, st, &look, pal);
            let mut hits = Vec::new();
            paint_mon_layout(&mut c, &m, at, &px, f, f_sm, st, pal, &mut hits);
            st.mon_hits = hits;
        } else if st.more_menu {
            let m = more_menu_layout(&px, st, &look, pal);
            let mut hits = Vec::new();
            paint_mon_layout(&mut c, &m, at, &px, f, f_sm, st, pal, &mut hits);
            st.mon_hits = hits;
        } else if st.stats && !look.rows.is_empty() {
            let m = measure(&px, &IN_CAPTION, &look, None);
            let r = c.size;
            paint_panel(&c, &r, &px, f, &look, m.value_w, pal);
        } else if look.no_display {
            let m = no_display_card_layout(&px, st, &look, pal);
            let mut hits = Vec::new();
            paint_mon_layout(&mut c, &m, at, &px, f, f_sm, st, pal, &mut hits);
            st.mon_hits = hits;
        }
    });
}

fn paint_tip_window(hwnd: HWND) {
    with(|st| {
        let px = gdi::scale(st.owner);
        let pal = pal_popup(st.full);
        let (tint, tint_a) = if st.tip_glass && theme::transparency_enabled() {
            (pal.glass_tint, pal.glass_bar_a)
        } else {
            (pal.pop_bg, 1.0)
        };
        let mut c = Canvas::begin_glass(hwnd, rgb(tint), tint_a);
        let f = c.font(px(13), false);
        let r = c.size;
        paint_tip(&c, &r, &px, f, &st.tip_text, pal);
    });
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
fn icon(c: &Canvas, part: Part, r: &RECT, pf: &dyn Fn(f32) -> f32, color: COLORREF, look: &Look, pal: &Pal) {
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
                let rim = (!c.is_glass()).then_some((rgb(pal.bar_bg), 1));
                c.circle(dx.round() as i32, dy.round() as i32, dr, Some(rgb(pal.amber)), rim);
            }
        }
        Part::More => {
            let dr = pf(1.0).round().max(1.0) as i32;
            for x in [3.0, 8.0, 13.0] {
                let (dx, dy) = p(x, 8.0);
                c.circle(dx.round() as i32, dy.round() as i32, dr, Some(color), None);
            }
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

/// Full screen: keeps the bar open while the pointer is on the expanded bar
/// or an open popup panel. Hovering at the top edge while collapsed never
/// auto-opens the bar (the user clicks the top pill handle to expand).
fn near(hwnd: HWND, st: &State) -> bool {
    let px = gdi::scale(st.owner);
    let mut p = POINT::default();
    unsafe {
        if GetCursorPos(&mut p).is_err() {
            return false;
        }
        let under = WindowFromPoint(p);
        if under != st.owner
            && under != hwnd
            && under != st.pop_hwnd
            && under != st.tip_hwnd
            && under != st.tab_hwnd
            && under != window::picture()
        {
            return false;
        }
    }
    let (origin, _) = owner_top(st.owner);
    let on_bar = st.t > 0.5
        && st.bar_screen.right > st.bar_screen.left
        && p.x >= st.bar_screen.left
        && p.x < st.bar_screen.right
        && p.y >= origin.y
        && p.y < st.bar_screen.bottom + px(8);
    let on_panel = st.panel_screen.is_some_and(|pr| gdi::inside(&pr, p.x, p.y));
    on_bar || on_panel
}

fn watch(hwnd: HWND) {
    let need_sync = with(|st| {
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
                || st.more_menu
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
        let bar_tip_due = st.hover.is_some_and(|(k, since)| matches!(k, Hot::Part(p) if has_tip(p)) && since.elapsed() >= TIP_DELAY)
            && !st.stats
            && !st.menu
            && !st.audio_menu
            && !st.monitor_menu
            && !st.more_menu;
        let pop_tip = due_pop_tip(st);
        let want_bar_tip = bar_tip_due && !st.tip_shown;
        let want_pop_tip = pop_tip.as_ref().is_some_and(|(_, text)| !st.tip_shown || st.tip_text != *text);
        let stale_pop_tip = st.monitor_menu && st.tip_shown && pop_tip.is_none();
        want_bar_tip || want_pop_tip || stale_pop_tip
    })
    .unwrap_or(false);
    if need_sync {
        sync_ui(hwnd, SyncDirty::TIP_ONLY);
    }
}

fn animate(hwnd: HWND) {
    let (done, live_changed) = with(|st| {
        let was_live = st.t > 0.9;
        let now = Instant::now();
        let dt = (now - st.last_frame).as_secs_f32().min(0.05);
        st.last_frame = now;
        let target = if st.open { 1.0 } else { 0.0 };
        let step = dt / SLIDE;
        st.t = if st.t < target { (st.t + step).min(target) } else { (st.t - step).max(target) };
        (st.t == target, (st.t > 0.9) != was_live)
    })
    .unwrap_or((true, false));
    sync_ui(hwnd, SyncDirty { bar: live_changed, pop: false, tip: false });
    if done {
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
    if window::detached() {
        return;
    }
    let mut stop_win_watch = false;
    with(|s| {
        stop_win_watch = s.monitor_menu;
        s.audio_menu = !s.audio_menu;
        s.stats = false;
        s.menu = false;
        s.monitor_menu = false;
        s.more_menu = false;
        s.mon_view = MonView::List;
        s.mon_field = None;
        s.chip_hover = None;
        s.sliders.clear();
        s.slider_hover = None;
        s.slider_drag = None;
    });
    if stop_win_watch {
        window::request_remote_windows(false);
    }
    changed();
}

fn act(part: Part) {
    match part {
        Part::Badge => {
            let has_rows = !look().rows.is_empty();
            let mut stop_win_watch = false;
            with(|s| {
                stop_win_watch = s.monitor_menu;
                s.stats = if s.stats { false } else { has_rows };
                s.menu = false;
                s.audio_menu = false;
                s.monitor_menu = false;
                s.more_menu = false;
                s.mon_view = MonView::List;
                s.mon_field = None;
                s.sliders.clear();
                s.slider_hover = None;
                s.slider_drag = None;
            });
            if stop_win_watch {
                window::request_remote_windows(false);
            }
            changed();
        }
        Part::Quality => {
            let mut stop_win_watch = false;
            with(|s| {
                stop_win_watch = s.monitor_menu;
                s.menu = !s.menu;
                s.stats = false;
                s.audio_menu = false;
                s.monitor_menu = false;
                s.more_menu = false;
                s.mon_view = MonView::List;
                s.mon_field = None;
                s.chip_hover = None;
                s.sliders.clear();
                s.slider_hover = None;
                s.slider_drag = None;
            });
            if stop_win_watch {
                window::request_remote_windows(false);
            }
            changed();
        }
        Part::Audio => toggle_audio_menu(),
        Part::Monitor => {
            let opened = with(|s| {
                s.monitor_menu = !s.monitor_menu;
                s.mon_view = MonView::List;
                s.stats = false;
                s.menu = false;
                s.audio_menu = false;
                s.more_menu = false;
                s.mon_field = None;
                s.mon_hover = None;
                s.mon_hover_since = None;
                s.mon_pressed = None;
                s.chip_hover = None;
                s.sliders.clear();
                s.slider_hover = None;
                s.slider_drag = None;
                s.monitor_menu
            })
            .unwrap_or(false);
            if !window::detached() {
                window::request_remote_windows(opened);
            }
            changed();
        }
        Part::More => {
            let mut stop_win_watch = false;
            with(|s| {
                stop_win_watch = s.monitor_menu;
                s.more_menu = !s.more_menu;
                s.more_guide = false;
                s.more_mac_keys = false;
                s.stats = false;
                s.menu = false;
                s.audio_menu = false;
                s.monitor_menu = false;
                s.mon_view = MonView::List;
                s.mon_field = None;
                s.mon_hover = None;
                s.mon_hover_since = None;
                s.mon_pressed = None;
                s.chip_hover = None;
                s.sliders.clear();
                s.slider_hover = None;
                s.slider_drag = None;
            });
            window::release_mouse_capture();
            if stop_win_watch {
                window::request_remote_windows(false);
            }
            changed();
        }
        Part::Full => window::toggle_fullscreen(),
        Part::Disconnect => window::disconnect(),
    }
    if has_popup() {
        window::release_remote_keys();
    }
}

/// Bar window proc (also the control/timer hub for `TOOLBAR`).
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE => LRESULT(0),
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_NCACTIVATE => DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(1), lp),
            WM_PAINT => {
                paint_bar_window(hwnd);
                LRESULT(0)
            }
            WM_TIMER => {
                match wp.0 {
                    TIMER_ANIMATE => animate(hwnd),
                    TIMER_WATCH => watch(hwnd),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_APP_UPDATE => {
                changed();
                LRESULT(0)
            }
            WM_APP_STATS => {
                stats_changed();
                LRESULT(0)
            }
            WM_APP_FOLLOW => {
                with(|s| s.collapsed_drawn = false);
                sync_ui(hwnd, SyncDirty::MOVE_ONLY);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                let hand = with(|s| s.hover.is_some() && s.full).unwrap_or(false);
                if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                let again = with(|s| {
                    if !s.full {
                        return false;
                    }
                    let on = part_at(s, lp).map(Hot::Part);
                    s.r_pressed = s.r_pressed.filter(|p| Some(*p) == on);
                    if on != s.hover.map(|h| h.0) {
                        s.hover = on.map(|p| (p, Instant::now()));
                        s.pressed = s.pressed.filter(|p| Some(*p) == on);
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if again {
                    sync_ui(hwnd, SyncDirty::BAR_AND_TIP);
                }
                track(hwnd, false);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let again = with(|s| {
                    if s.full && (s.hover.is_some() || s.pressed.is_some() || s.r_pressed.is_some()) {
                        s.hover = None;
                        s.pressed = None;
                        s.r_pressed = None;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if again {
                    sync_ui(hwnd, SyncDirty::BAR_AND_TIP);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                with(|s| {
                    s.pressed = part_at(s, lp).map(Hot::Part);
                });
                sync_ui(hwnd, SyncDirty::BAR_AND_TIP);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let hit = with(|s| {
                    let was = s.pressed.take();
                    was.filter(|p| part_at(s, lp).map(Hot::Part) == Some(*p))
                })
                .flatten();
                sync_ui(hwnd, SyncDirty::BAR_AND_TIP);
                if let Some(Hot::Part(p)) = hit {
                    act(p);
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
                if hit == Some(Hot::Part(Part::Audio)) && !window::detached() {
                    audio::config::toggle_enabled();
                }
                LRESULT(0)
            }
            WM_NCDESTROY => {
                if let Some((pop, tip, tab)) = with(|s| (s.pop_hwnd, s.tip_hwnd, s.tab_hwnd)) {
                    for h in [pop, tip, tab] {
                        if !h.0.is_null() {
                            let _ = DestroyWindow(h);
                        }
                    }
                }
                TOOLBAR.store(0, Ordering::Relaxed);
                STATE.set(None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Popup window proc (Stats, Quality, Audio, Monitor, More, No-Display card).
unsafe extern "system" fn pop_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE => LRESULT(0),
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_NCACTIVATE => DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(1), lp),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_PAINT => {
                paint_pop_window(hwnd);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let hand = with(|s| {
                    s.chip_hover.is_some()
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
                let (dragging_vol, again, hide_tip) = with(|s| {
                    if let Some(id) = s.slider_drag
                        && let Some(track) = slider_track(s, id)
                    {
                        let x = (lp.0 & 0xffff) as i16 as i32;
                        return (Some((id, slider_vol(&track, x))), false, false);
                    }
                    let chip = chip_at(s, lp);
                    let mon_h = mon_hit_at(s, lp);
                    let s_hover = slider_at(s, lp).map(|(id, _)| id);
                    let mon_changed = mon_h != s.mon_hover;
                    let again = chip != s.chip_hover || mon_changed || s_hover != s.slider_hover;
                    s.chip_hover = chip;
                    s.chip_pressed = s.chip_pressed.filter(|c| Some(*c) == chip);
                    if mon_changed {
                        s.mon_hover = mon_h;
                        s.mon_hover_since = mon_h.map(|_| Instant::now());
                    }
                    s.mon_pressed = s.mon_pressed.filter(|i| Some(*i) == mon_h);
                    s.slider_hover = s_hover;
                    (None, again, mon_changed && s.tip_shown)
                })
                .unwrap_or((None, false, false));
                if let Some((id, vol)) = dragging_vol {
                    apply_slider_live(id, vol);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    let _ = UpdateWindow(hwnd);
                } else if again {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    let _ = UpdateWindow(hwnd);
                }
                if hide_tip {
                    sync_ui(toolbar(), SyncDirty::TIP_ONLY);
                }
                track(hwnd, false);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let (again, hide_tip) = with(|s| {
                    if s.slider_drag.is_some() {
                        return (false, false);
                    }
                    if s.chip_hover.is_some() || s.mon_hover.is_some() || s.slider_hover.is_some() {
                        s.chip_hover = None;
                        s.chip_pressed = None;
                        s.mon_hover = None;
                        s.mon_hover_since = None;
                        s.mon_pressed = None;
                        s.slider_hover = None;
                        return (true, s.tip_shown);
                    }
                    (false, false)
                })
                .unwrap_or((false, false));
                if again {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    let _ = UpdateWindow(hwnd);
                }
                if hide_tip {
                    sync_ui(toolbar(), SyncDirty::TIP_ONLY);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (start_vol, hide_tip) = with(|s| {
                    s.mon_hover_since = None;
                    let hide_tip = s.tip_shown;
                    if let Some((id, track)) = slider_at(s, lp) {
                        s.slider_drag = Some(id);
                        s.slider_hover = Some(id);
                        s.chip_pressed = None;
                        s.mon_pressed = None;
                        let x = (lp.0 & 0xffff) as i16 as i32;
                        return (Some((id, slider_vol(&track, x))), hide_tip);
                    }
                    s.chip_pressed = chip_at(s, lp);
                    s.mon_pressed = mon_hit_at(s, lp);
                    (None, hide_tip)
                })
                .unwrap_or((None, false));
                if let Some((id, vol)) = start_vol {
                    SetCapture(hwnd);
                    apply_slider_live(id, vol);
                }
                if hide_tip {
                    sync_ui(toolbar(), SyncDirty::TIP_ONLY);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
                let _ = UpdateWindow(hwnd);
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
                let (chip, ran_mon) = with(|s| {
                    let chip = s.chip_pressed.take().filter(|c| chip_at(s, lp) == Some(*c));
                    let mon = s
                        .mon_pressed
                        .take()
                        .filter(|i| mon_hit_at(s, lp) == Some(*i))
                        .and_then(|i| s.mon_hits.get(i).map(|(a, _)| a.clone()));
                    let ran = if let Some(action) = mon {
                        run_mon_action(s, action);
                        true
                    } else {
                        false
                    };
                    (chip, ran)
                })
                .unwrap_or((None, false));
                if let Some(c) = chip {
                    c.choose();
                    changed();
                } else if ran_mon {
                    changed();
                } else {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    let _ = UpdateWindow(hwnd);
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
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Tooltip window proc (click-through Acrylic pill).
unsafe extern "system" fn tip_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE => LRESULT(0),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_NCACTIVATE => DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(1), lp),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_PAINT => {
                paint_tip_window(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Collapsed fullscreen grabber window proc (click-through tiny pill).
unsafe extern "system" fn tab_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            WM_SETCURSOR => {
                let dragging = with(|s| s.tab_dragging).unwrap_or(false);
                let cur = if dragging { IDC_SIZEWE } else { IDC_HAND };
                if let Ok(c) = LoadCursorW(None, cur) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                let mut p = POINT::default();
                let have_cursor = GetCursorPos(&mut p).is_ok();
                let need_redraw = with(|s| {
                    if !s.full {
                        return false;
                    }
                    if s.tab_pressed && have_cursor {
                        let px = gdi::scale(s.owner);
                        let dx = p.x - s.tab_drag_start_x;
                        if !s.tab_dragging && dx.abs() >= px(BAR_TAB_DRAG_THRESHOLD) {
                            s.tab_dragging = true;
                        }
                        if s.tab_dragging {
                            let (_, client_w) = owner_top(s.owner);
                            let tab_w = px(BAR_TAB_W + 6) + px(BAR_TAB_PAD_X) * 2;
                            let next = dragged_tab_ratio(s.tab_drag_start_ratio, dx, client_w, tab_w, px(16));
                            if (next - s.tab_x_ratio).abs() > 1e-4 {
                                s.tab_x_ratio = next;
                                s.collapsed_drawn = false;
                                return true;
                            }
                        }
                        return false;
                    }
                    if !s.tab_hover {
                        s.tab_hover = true;
                        s.collapsed_drawn = false;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if need_redraw {
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                track(hwnd, false);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let need_redraw = with(|s| {
                    if s.tab_hover && !s.tab_pressed {
                        s.tab_hover = false;
                        s.collapsed_drawn = false;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if need_redraw {
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let captured = with(|s| {
                    if !s.full {
                        return false;
                    }
                    s.tab_pressed = true;
                    s.tab_dragging = false;
                    s.tab_hover = true;
                    s.tab_drag_start_x = p.x;
                    s.tab_drag_start_ratio = s.tab_x_ratio;
                    s.collapsed_drawn = false;
                    true
                })
                .unwrap_or(false);
                if captured {
                    SetCapture(hwnd);
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                // Take pressed/dragging state BEFORE ReleaseCapture(), because
                // ReleaseCapture() synchronously sends WM_CAPTURECHANGED which
                // clears tab_pressed/tab_dragging.
                let (was_pressed, expand, redraw) = with(|s| {
                    if !s.tab_pressed {
                        return (false, false, false);
                    }
                    let was_drag = s.tab_dragging;
                    s.tab_pressed = false;
                    s.tab_dragging = false;
                    s.collapsed_drawn = false;
                    if !was_drag && s.full {
                        let now = Instant::now();
                        s.open = true;
                        s.last_near = now;
                        s.tab_hover = false;
                        (true, true, true)
                    } else {
                        (true, false, true)
                    }
                })
                .unwrap_or((false, false, false));
                if was_pressed && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let bar = toolbar();
                if !bar.is_invalid() {
                    if expand {
                        with(|s| start_animation(bar, s));
                        sync_ui(bar, SyncDirty::BAR_AND_TIP);
                    } else if redraw {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                let redraw = with(|s| {
                    if s.tab_pressed || s.tab_dragging || s.tab_hover {
                        s.tab_pressed = false;
                        s.tab_dragging = false;
                        s.tab_hover = false;
                        s.collapsed_drawn = false;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if redraw {
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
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
            more_menu: false,
            more_guide: false,
            more_mac_keys: false,
            mon_view: MonView::List,
            no_disp_create_open: false,
            mon_preset: MonPreset::Custom,
            mon_w_buf: "1920".into(),
            mon_h_buf: "1080".into(),
            mon_hz_buf: "60".into(),
            mon_field: None,
            mon_synced_dev: String::new(),
            mon_hits: Vec::new(),
            mon_closing: HashSet::new(),
            mon_hover: None,
            mon_hover_since: None,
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
            pop_hwnd: HWND::default(),
            tip_hwnd: HWND::default(),
            tab_hwnd: HWND::default(),
            bar_glass: false,
            pop_glass: false,
            tip_glass: false,
            last_light: false,
            last_trans: true,
            parts: Vec::new(),
            bar_screen: RECT::default(),
            panel_screen: None,
            tip_text: String::new(),
            tab_x_ratio: 0.5,
            tab_hover: false,
            tab_pressed: false,
            tab_dragging: false,
            tab_drag_start_x: 0,
            tab_drag_start_ratio: 0.5,
            collapsed_drawn: false,
            collapsed_geom: (0, 0, 0, 0),
            last_stats_bar: None,
        }
    }

    #[test]
    fn anchored_left_centers_and_clamps_to_edges() {
        assert_eq!(anchored_left(0, 1920, 400, 0.5, 12), 760);
        assert_eq!(anchored_left(100, 1920, 400, 0.0, 12), 112);
        assert_eq!(anchored_left(100, 1920, 400, 1.0, 12), 100 + 1920 - 12 - 400);
        assert_eq!(anchored_left(0, 1920, 400, 0.25, 12), 280);
    }

    #[test]
    fn dragged_tab_ratio_moves_linearly_and_clamps_within_margins() {
        let r = dragged_tab_ratio(0.5, 192, 1920, 68, 16);
        assert!((r - 0.6).abs() < 1e-4, "expected ~0.6, got {r}");
        let left_clamped = dragged_tab_ratio(0.5, -5000, 1920, 68, 16);
        let expected_min = (16.0 + 34.0) / 1920.0;
        assert!((left_clamped - expected_min).abs() < 1e-4);
        let right_clamped = dragged_tab_ratio(0.5, 5000, 1920, 68, 16);
        let expected_max = (1920.0 - 16.0 - 34.0) / 1920.0;
        assert!((right_clamped - expected_max).abs() < 1e-4);
    }

    #[test]
    fn popout_buttons_align_vertically_across_physical_and_virtual_rows() {
        let st = test_state();
        let look = test_look();
        let px = |v: i32| v;
        let layout = monitor_menu_layout_inner(&px, &st, &look, &PAL_DARK, true);
        let hits = paint_hits(&layout, &st);
        let detach_xs: Vec<(i32, i32)> = hits
            .iter()
            .filter_map(|(a, r)| matches!(a, MonAction::Detach(..)).then_some((r.left, r.right)))
            .collect();
        assert_eq!(detach_xs.len(), 3, "every display row gets a pop-out button");
        assert!(detach_xs.windows(2).all(|w| w[0] == w[1]), "pop-out buttons must align in one column: {detach_xs:?}");
    }

    #[test]
    fn private_popout_click_does_not_wait_for_grant_or_hide_for_physical_neighbors() {
        let st = test_state();
        let mut look = test_look();
        let ids = |look: &Look, supported| paint_hits(&monitor_menu_layout_inner(&|v| v, &st, look, &PAL_DARK, supported), &st)
            .into_iter().filter_map(|(a, _)| if let MonAction::Detach(id, ..) = a { Some(id) } else { None }).collect::<Vec<_>>();
        let all = ids(&look, true);
        assert_eq!(all.len(), 3);
        look.monitor_idx = 1;
        for (on, pending) in [(false, Some(true)), (true, None)] {
            look.privacy_screen = on;
            look.privacy_pending = pending;
            assert_eq!(ids(&look, true), vec!["virt-2"]);
            assert!(ids(&look, false).is_empty());
        }
        look.privacy_screen = true;
        look.privacy_pending = Some(false);
        assert!(ids(&look, true).is_empty());
        look.privacy_screen = false;
        look.privacy_pending = None;
        assert_eq!(ids(&look, true), all);
    }

    #[test]
    fn issue34_headless_owner_can_only_pop_the_other_virtual_display() {
        let st = test_state();
        let mut look = test_look();
        look.monitor_list.retain(|m| m.is_virtual);
        look.privacy_screen = true;
        look.private_popout_primary = Some(look.monitor_list[0].id.clone());
        let hits = |look: &Look| paint_hits(&monitor_menu_layout_inner(&|v| v, &st, look, &PAL_DARK, true), &st)
            .into_iter().filter_map(|(a, _)| if let MonAction::Detach(id, ..) = a { Some(id) } else { None }).collect::<Vec<_>>();
        assert_eq!(hits(&look), vec![look.monitor_list[1].id.clone()]);
        look.privacy_pending = Some(false);
        assert!(hits(&look).is_empty());
        look.privacy_pending = None;
        look.monitor_list[1].is_virtual = false;
        assert!(hits(&look).is_empty());
    }

    #[test]
    fn private_primary_switch_menu_requires_new_host_and_all_virtual_roster() {
        let st = test_state();
        let mut look = test_look();
        look.privacy_screen = true;
        let selectable = |look: &Look| paint_hits(
            &monitor_menu_layout_inner(&|v| v, &st, look, &PAL_DARK, false), &st).iter()
            .any(|(a, _)| matches!(a, MonAction::SelectMonitor(_, id) if id == "virt-2"));
        look.private_switch = true;
        assert!(!selectable(&look)); // old mixed roster has no actionable secondary row
        look.monitor_list.retain(|m| m.is_virtual);
        look.monitor_idx = 0;
        assert!(selectable(&look));
        look.private_switch = false;
        assert!(!selectable(&look));
    }

    #[test]
    fn close_hit_is_disabled_only_for_the_current_private_screen() {
        let st = test_state();
        let mut look = test_look();
        look.monitor_idx = 1;
        let px = |v: i32| v;
        for on in [false, true, false] {
            look.privacy_screen = on;
            let layout = monitor_menu_layout_inner(&px, &st, &look, &PAL_DARK, false);
            let hits = paint_hits(&layout, &st);
            assert_eq!(hits.iter().any(|(a, _)| matches!(a, MonAction::CloseVirtual(id) if id == "virt-1")), !on);
            assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::CloseVirtual(id) if id == "virt-2")));
            assert_eq!(hits.iter().any(|(a, _)| matches!(a, MonAction::SelectMonitor(_, id) if id == "virt-2")), !on);
        }
    }

    #[test]
    fn closing_virtual_display_disables_only_its_close_button() {
        let mut st = test_state();
        let look = test_look();
        let px = |v: i32| v;
        st.mon_closing.insert("virt-1".into());
        let layout = monitor_menu_layout_inner(&px, &st, &look, &PAL_DARK, false);
        let hits = paint_hits(&layout, &st);
        assert!(!hits.iter().any(|(a, _)| matches!(a, MonAction::CloseVirtual(id) if id == "virt-1")));
        assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::CloseVirtual(id) if id == "virt-2")));
        assert!(layout.elems.iter().any(|e| matches!(
            e,
            MonElem::Button {
                action: MonAction::CloseVirtual(id),
                style: BtnStyle::Ghost,
                disabled: true,
                text,
                ..
            } if id == "virt-1" && text == tr("关闭中", "Closing")
        )));
    }

    #[test]
    fn mon_closing_clears_on_removal_error_and_dismiss() {
        let mut st = test_state();
        let mut look = test_look();
        st.mon_closing.insert("virt-1".into());
        st.mon_closing.insert("virt-2".into());

        // Still present with no error: both remain in-flight.
        prune_mon_closing(&mut st, &look);
        assert!(st.mon_closing.contains("virt-1"));
        assert!(st.mon_closing.contains("virt-2"));

        // Removing virt-1 from monitor_list clears only virt-1.
        look.monitor_list.retain(|m| m.id != "virt-1");
        prune_mon_closing(&mut st, &look);
        assert!(!st.mon_closing.contains("virt-1"));
        assert!(st.mon_closing.contains("virt-2"));

        // Error clears all remaining in-flight close states so user can retry.
        look.vdisplay_error = Some("close failed".into());
        prune_mon_closing(&mut st, &look);
        assert!(st.mon_closing.is_empty());

        // Dismissing the monitor menu clears in-flight close states.
        st.monitor_menu = true;
        st.mon_closing.insert("virt-2".into());
        assert!(dismiss_popup_state(&mut st));
        assert!(!st.monitor_menu);
        assert!(st.mon_closing.is_empty());
    }

    #[test]
    fn mon_action_tip_explains_popout_and_virtual_close() {
        assert!(mon_action_tip(&MonAction::Detach("phys-1".into(), "主屏 1".into(), false)).is_some());
        assert!(mon_action_tip(&MonAction::CloseVirtual("virt-1".into())).is_some());
        assert!(mon_action_tip(&MonAction::SelectMonitor(0, "phys-1".into())).is_none());

        let mut st = test_state();
        let r = rect(280, 36, 306, 58);
        st.mon_hits = vec![
            (MonAction::SelectMonitor(0, "phys-1".into()), rect(8, 30, 340, 64)),
            (MonAction::Detach("phys-1".into(), "主屏 1".into(), false), r),
        ];
        st.mon_hover = Some(1);
        // Before delay: no tip yet.
        st.mon_hover_since = Some(Instant::now());
        assert!(due_pop_tip(&st).is_none());
        // After delay: shows tooltip anchored to the pop-out button rect.
        st.mon_hover_since = Some(Instant::now() - POP_TIP_DELAY - Duration::from_millis(20));
        let (tip_rect, tip_text) = due_pop_tip(&st).expect("popout tooltip due");
        assert_eq!((tip_rect.left, tip_rect.top, tip_rect.right, tip_rect.bottom), (r.left, r.top, r.right, r.bottom));
        assert!(!tip_text.is_empty());
        // Pressing hides the tooltip.
        st.mon_pressed = Some(1);
        assert!(due_pop_tip(&st).is_none());
        // Hovering a display selection row has no popup tooltip.
        st.mon_pressed = None;
        st.mon_hover = Some(0);
        assert!(due_pop_tip(&st).is_none());
    }

    #[test]
    fn monitor_row_follows_its_display_across_hotplug() {
        let mut list = test_look().monitor_list;
        list.swap(0, 1);
        assert_eq!(resolve_monitor_row(&list, 0, "phys-1"), Some(1));
        list.remove(1);
        assert_eq!(resolve_monitor_row(&list, 0, "phys-1"), None);
        list[0].id.clear();
        assert_eq!(resolve_monitor_row(&list, 0, ""), Some(0));
        assert_eq!(resolve_monitor_row(&list, 1, ""), None);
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
            remembered_dpi: 0,
            remember_monitor_dpi: false,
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
                    dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300,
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
                    dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300,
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
                    dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300,
                },
            ],
            windows: vec![
                WindowDesc {
                    hwnd: 0x2001,
                    app_key: "code".into(),
                    app_name: "VS Code".into(),
                    title: "main.rs".into(),
                    monitor: 1,
                    ..Default::default()
                },
                WindowDesc {
                    hwnd: 0x2002,
                    app_key: "msedge".into(),
                    app_name: "Edge".into(),
                    title: "Docs".into(),
                    monitor: 0,
                    ..Default::default()
                },
            ],
            vdriver_status: crate::proto::VDRIVER_INSTALLED,
            vdriver_error: String::new(),
            vdisplay_error: None,
            privacy_screen: false,
            private_popout_primary: None,
            private_switch: false,
            privacy_allowed: true,
            privacy_auto: false,
            lock_on_disconnect: false,
            remember_vdisplays: false,
            remembered_vdisplay_count: 0,
            vdisplay_memory_supported: true,
            privacy_pending: None,
            privacy_error: None,
            no_display: false,
            audio_enabled: true,
            audio_mute_host: false,
            host_mac: false,
        }
    }

    fn paint_hits(layout: &MonLayout, st: &State) -> Vec<(MonAction, RECT)> {
        let px = |v: i32| v;
        let mut c = Canvas::offscreen(layout.size.0 + 16, layout.size.1 + 16, rgb(PAL_DARK.pop_bg));
        let f = c.font(13, false);
        let f_sm = c.font(12, false);
        let mut hits = Vec::new();
        paint_mon_layout(&mut c, layout, POINT { x: 8, y: 8 }, &px, f, f_sm, st, &PAL_DARK, &mut hits);
        hits
    }

    #[test]
    fn mon_hit_prefers_close_over_row() {
        let mut st = test_state();
        let mut look = test_look();
        let px = |v: i32| v;
        let layout = monitor_menu_layout(&px, &st, &look, &PAL_DARK);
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
        assert!(st.mon_hits.iter().any(|(a, _)| matches!(a, MonAction::ToggleRememberVdisplays)));
        assert!(st.mon_hits.iter().any(|(a, _)| matches!(a, MonAction::ToggleRememberMonitorDpi)));

        // Unsupported host disables turning remember ON, but still allows turning it OFF.
        look.vdisplay_memory_supported = false;
        look.remember_vdisplays = false;
        let hits_legacy_off = paint_hits(&monitor_menu_layout(&px, &st, &look, &PAL_DARK), &st);
        assert!(!hits_legacy_off.iter().any(|(a, _)| matches!(a, MonAction::ToggleRememberVdisplays)));
        look.remember_vdisplays = true;
        let hits_legacy_on = paint_hits(&monitor_menu_layout(&px, &st, &look, &PAL_DARK), &st);
        assert!(hits_legacy_on.iter().any(|(a, _)| matches!(a, MonAction::ToggleRememberVdisplays)));
    }

    #[test]
    fn more_menu_exposes_privacy_and_lock_on_disconnect() {
        let mut st = test_state();
        let mut look = test_look();
        let px = |v: i32| v;
        let mon_hits = paint_hits(&monitor_menu_layout(&px, &st, &look, &PAL_DARK), &st);
        assert!(!mon_hits.iter().any(|(a, _)| matches!(a, MonAction::TogglePrivacy)));

        let layout = more_menu_layout(&px, &st, &look, &PAL_DARK);
        let hits = paint_hits(&layout, &st);
        let toggle_rect = hits
            .iter()
            .find_map(|(a, r)| matches!(a, MonAction::TogglePrivacy).then_some(*r))
            .expect("privacy toggle button hit rect");
        assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::ToggleAutoPrivacy)));
        assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::ToggleLockOnDisconnect)));
        assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::MoreOpenGuide)));
        st.mon_hits = hits;
        let cx = (toggle_rect.left + toggle_rect.right) / 2;
        let cy = (toggle_rect.top + toggle_rect.bottom) / 2;
        let lp = LPARAM(((cy & 0xffff) << 16) as isize | (cx & 0xffff) as isize);
        let idx = mon_hit_at(&st, lp).expect("privacy hit");
        assert_eq!(st.mon_hits[idx].0, MonAction::TogglePrivacy);

        // Active privacy screen keeps toggle & auto-enable clickable, and disables lock-on-disconnect (forced on).
        look.privacy_screen = true;
        let hits_on = paint_hits(&more_menu_layout(&px, &st, &look, &PAL_DARK), &st);
        assert!(hits_on.iter().any(|(a, _)| matches!(a, MonAction::TogglePrivacy)));
        assert!(hits_on.iter().any(|(a, _)| matches!(a, MonAction::ToggleAutoPrivacy)));
        assert!(!hits_on.iter().any(|(a, _)| matches!(a, MonAction::ToggleLockOnDisconnect)));

        // Disallowed state disables toggle and hides auto-enable & lock-on-disconnect rows.
        look.privacy_allowed = false;
        look.privacy_screen = false;
        let hits_denied = paint_hits(&more_menu_layout(&px, &st, &look, &PAL_DARK), &st);
        assert!(!hits_denied.iter().any(|(a, _)| matches!(a, MonAction::TogglePrivacy)));
        assert!(!hits_denied.iter().any(|(a, _)| matches!(a, MonAction::ToggleAutoPrivacy)));
        assert!(!hits_denied.iter().any(|(a, _)| matches!(a, MonAction::ToggleLockOnDisconnect)));
        assert!(hits_denied.iter().any(|(a, _)| matches!(a, MonAction::MoreOpenGuide)));
    }

    #[test]
    fn more_menu_opens_and_closes_user_guide_subview() {
        let mut st = test_state();
        let look = test_look();
        let px = |v: i32| v;

        run_mon_action(&mut st, MonAction::MoreOpenGuide);
        assert!(st.more_guide);
        let guide = more_menu_layout(&px, &st, &look, &PAL_DARK);
        assert!(guide.size.0 >= 324 && guide.size.1 > 160);
        let hits = paint_hits(&guide, &st);
        assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::MoreBackFromGuide)));
        let texts: Vec<&str> = guide
            .elems
            .iter()
            .filter_map(|e| match e {
                MonElem::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"Ctrl+Alt+Shift+Z"));
        assert!(texts.contains(&"Ctrl+Alt+Shift+Q"));
        assert!(texts.contains(&"Ctrl+Alt+End"));

        run_mon_action(&mut st, MonAction::MoreBackFromGuide);
        assert!(!st.more_guide);
    }

    fn texts(layout: &MonLayout) -> Vec<String> {
        layout
            .elems
            .iter()
            .filter_map(|e| match e {
                MonElem::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn mac_host_menus_offer_no_virtual_displays_or_ctrl_alt_del() {
        let mut st = test_state();
        let mut look = test_look();
        look.host_mac = true;
        for m in &mut look.monitor_list {
            m.is_virtual = false;
            m.dpi_percent = 0;
            m.dpi_min_percent = 0;
            m.dpi_max_percent = 0;
        }
        let px = |v: i32| v;
        let mon = monitor_menu_layout(&px, &st, &look, &PAL_DARK);
        let hits = paint_hits(&mon, &st);
        assert_eq!(hits.iter().filter(|(a, _)| matches!(a, MonAction::SelectMonitor(..))).count(), 3);
        assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::PullWindow(_))));
        assert!(!hits.iter().any(|(a, _)| matches!(
            a,
            MonAction::OpenCreate
                | MonAction::CloseVirtual(_)
                | MonAction::Detach(..)
                | MonAction::ToggleRememberVdisplays
                | MonAction::SetMonitorDpi(..)
                | MonAction::ToggleRememberMonitorDpi
        )));
        assert!(!texts(&mon).iter().any(|t| t.contains("虚拟") || t.contains("Virtual")));

        // The privacy screen of a Mac covers every display: switching stays open.
        look.privacy_screen = true;
        let hits = paint_hits(&monitor_menu_layout(&px, &st, &look, &PAL_DARK), &st);
        assert_eq!(hits.iter().filter(|(a, _)| matches!(a, MonAction::SelectMonitor(..))).count(), 3);
        look.privacy_screen = false;

        let more = more_menu_layout(&px, &st, &look, &PAL_DARK);
        let hits = paint_hits(&more, &st);
        for want in [MonAction::TogglePrivacy, MonAction::MoreOpenMacKeys, MonAction::MoreSendSas, MonAction::MoreTerminal, MonAction::MoreOpenGuide] {
            assert!(hits.iter().any(|(a, _)| *a == want), "{want:?}");
        }
        assert!(!texts(&more).iter().any(|t| t.contains("Ctrl+Alt+Del") || t.contains("PowerShell")));
        // Force Quit names the same keys here as in the shortcut list.
        assert!(texts(&more).iter().any(|t| t == crate::mac_keys::FORCE_QUIT_PC));

        run_mon_action(&mut st, MonAction::MoreOpenMacKeys);
        let keys = more_menu_layout(&px, &st, &look, &PAL_DARK);
        let hits = paint_hits(&keys, &st);
        assert!(hits.iter().any(|(a, _)| *a == MonAction::MoreBackFromMacKeys));
        let sends = hits.iter().filter(|(a, _)| matches!(a, MonAction::SendMacShortcut(_))).count();
        assert_eq!(sends, crate::mac_keys::SHORTCUTS.len());
        assert!(texts(&keys).iter().any(|t| t == "Ctrl+Tab"));
        assert!(texts(&keys).iter().any(|t| t == crate::mac_keys::FORCE_QUIT_PC));
        run_mon_action(&mut st, MonAction::MoreBackFromMacKeys);
        assert!(!st.more_mac_keys);

        run_mon_action(&mut st, MonAction::MoreOpenGuide);
        let guide = texts(&more_menu_layout(&px, &st, &look, &PAL_DARK));
        assert!(guide.iter().any(|t| t == "Command"));
        assert!(guide.iter().any(|t| t.starts_with(crate::mac_keys::FORCE_QUIT_PC) && t.ends_with("End")));
        // No Mac key symbols: the Windows UI font has none.
        assert!(!guide.iter().any(|t| t.contains(['⌘', '⌥', '⌃', '⇧'])));
    }

    #[test]
    fn windows_host_menus_are_unchanged_by_the_mac_ones() {
        let st = test_state();
        let look = test_look();
        let px = |v: i32| v;
        let hits = paint_hits(&monitor_menu_layout(&px, &st, &look, &PAL_DARK), &st);
        assert!(hits.iter().any(|(a, _)| *a == MonAction::OpenCreate));
        let more = more_menu_layout(&px, &st, &look, &PAL_DARK);
        assert!(!paint_hits(&more, &st).iter().any(|(a, _)| *a == MonAction::MoreOpenMacKeys));
        assert!(texts(&more).iter().any(|t| t.contains("Ctrl+Alt+Del")));
    }

    #[test]
    fn badge_width_stays_stable_across_1_2_3_digit_latency() {
        let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.bar_bg));
        let f = c.font(IN_CAPTION.font, false);
        let w1 = stable_badge_width(&c, "中转 · 9 ms", f);
        let w2 = stable_badge_width(&c, "中转 · 99 ms", f);
        let w3 = stable_badge_width(&c, "中转 · 100 ms", f);
        assert_eq!(w1, w2);
        assert_eq!(w2, w3);

        let f1 = stable_badge_width(&c, "8 ms", f);
        let f2 = stable_badge_width(&c, "99 ms", f);
        let f3 = stable_badge_width(&c, "100 ms", f);
        assert_eq!(f1, f2);
        assert_eq!(f2, f3);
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
        assert_eq!(menu.chips.len(), 6);

        let mut c = Canvas::offscreen(menu.size.0 + 16, menu.size.1 + 16, rgb(PAL_DARK.pop_bg));
        let f = c.font(13, false);
        let (_chips, sliders) = paint_menu(&c, &menu, POINT { x: 8, y: 8 }, &px, f, &st, &PAL_DARK);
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

    #[test]
    fn monitor_menu_lists_only_other_display_windows_for_pull() {
        let st = test_state();
        let look = test_look();
        let px = |v: i32| v;
        let layout = monitor_menu_layout(&px, &st, &look, &PAL_DARK);
        let hits = paint_hits(&layout, &st);
        let pulls: Vec<u64> = hits
            .iter()
            .filter_map(|(a, _)| match a {
                MonAction::PullWindow(h) => Some(*h),
                _ => None,
            })
            .collect();
        assert_eq!(pulls, vec![0x2001]);
    }

    #[test]
    fn fullscreen_badge_text_compacts_when_healthy() {
        let mut look = test_look();
        assert_eq!(badge_text(&look), "局域网直连 · 3 ms");
        look.full = true;
        assert_eq!(badge_text(&look), "3 ms");
        look.tone = Tone::Fair;
        assert_eq!(badge_text(&look), "局域网直连 · 3 ms");
    }

    #[test]
    fn plan_window_op_avoids_redundant_zorder_and_repaint() {
        let r = rect(100, 40, 400, 240);

        // Visible window with unchanged bounds and no dirty content: total no-op.
        assert_eq!(
            plan_window_op(true, Some(r), r, false),
            WindowOp { pre_bounds: false, show_top: false, reposition: None, paint: false }
        );

        // Visible window with unchanged bounds and dirty content: repaint only, no SetWindowPos.
        assert_eq!(
            plan_window_op(true, Some(r), r, true),
            WindowOp { pre_bounds: false, show_top: false, reposition: None, paint: true }
        );

        // Visible window translated only: move with SWP_NOZORDER | SWP_NOSIZE, skip repaint.
        let moved = rect(120, 40, 420, 240);
        assert_eq!(
            plan_window_op(true, Some(r), moved, false),
            WindowOp {
                pre_bounds: false,
                show_top: false,
                reposition: Some(SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE),
                paint: false,
            }
        );

        // Visible window resized: reposition with SWP_NOZORDER | SWP_NOMOVE, force repaint.
        let resized = rect(100, 40, 420, 280);
        assert_eq!(
            plan_window_op(true, Some(r), resized, false),
            WindowOp {
                pre_bounds: false,
                show_top: false,
                reposition: Some(SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE),
                paint: true,
            }
        );

        // Hidden window becoming visible with new size: apply bounds while hidden first, then show + paint.
        assert_eq!(
            plan_window_op(false, Some(r), resized, false),
            WindowOp { pre_bounds: true, show_top: true, reposition: None, paint: true }
        );

        // Hidden window becoming visible at same bounds: show once + paint without extra pre_bounds.
        assert_eq!(
            plan_window_op(false, Some(r), r, false),
            WindowOp { pre_bounds: false, show_top: true, reposition: None, paint: true }
        );
    }
}
