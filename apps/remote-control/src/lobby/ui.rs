//! The lobby window (egui), drawn after `docs/devices-mockup.html`: this
//! computer and the page switch on the left, a page on the right. The
//! devices page: copying this computer's connection code, a field for the
//! other side's, then 我的电脑, 信任设备 and 临时设备 (`devices-and-relay.md`
//! 3). The settings page: grouped lines, Windows 11 style. Messages come
//! and go as toasts at the top of the page; deleting a code or a relay can
//! be taken back while its toast shows (the request goes out when the
//! toast is gone), deleting a device is asked first. It only draws
//! `backend::Snap` and calls `Backend`.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontFamily, FontId, Frame, Galley, Id, Layout, Margin,
    Order, Pos2, Rect, RectAlign, RichText, Sense, Shadow, Stroke, StrokeKind, TextEdit, UiBuilder, Vec2, WidgetInfo,
    WidgetType, pos2, text::{LayoutJob, TextFormat}, vec2,
};
use iroh::EndpointId;
use rc_ident::conn_code::ConnCode;
#[cfg(windows)]
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
};
/// macOS: the lobby window as the host knows it (unused but for the clipboard's signature).
#[cfg(not(windows))]
type HWND = usize;

use super::{
    backend::{Ask, Backend, Dev, SessionInfo, SessionState, Snap, Status, Tone, Undoable},
    host, qr,
};
use crate::{
    i18n::{self, LangPref, is_en, tr},
    meet,
    net::PathKind,
    theme::{self, ThemePref},
};

enum RemoteUpdateReply<'a> {
    Updating(&'a str, Option<&'a str>),
    UpToDate(&'a str),
    Unknown,
}

fn remote_update_reply(body: &str) -> RemoteUpdateReply<'_> {
    let mut fields = body.trim().split('\t');
    let (kind, version, attempt) = (fields.next(), fields.next().unwrap_or("").trim(), fields.next());
    if version.is_empty() || fields.next().is_some() {
        return RemoteUpdateReply::Unknown;
    }
    match (kind, attempt) {
        (Some("updating"), None) => RemoteUpdateReply::Updating(version, None),
        (Some("updating"), Some(id)) if id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()) => {
            RemoteUpdateReply::Updating(version, Some(id))
        }
        (Some("up_to_date"), None) => RemoteUpdateReply::UpToDate(version),
        _ => RemoteUpdateReply::Unknown,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum RemoteVerifyOutcome {
    Updated,
    Failed { running: Option<String>, reason: String },
    Unconfirmed { running: Option<String> },
}

fn parse_config_field<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    config.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim())
    })
}

fn inspect_remote_update_config(config: &str, target: &str, attempt: &str) -> RemoteVerifyOutcome {
    let target = target.trim().trim_start_matches('v');
    let running = parse_config_field(config, "version")
        .map(|v| v.trim_start_matches('v').to_string())
        .filter(|v| !v.is_empty());
    let upd_target = parse_config_field(config, "update_target").map(|v| v.trim_start_matches('v'));
    if upd_target == Some(target) && parse_config_field(config, "update_attempt") == Some(attempt) {
        match parse_config_field(config, "update_status") {
            Some("ok") if running.as_deref() == Some(target) => return RemoteVerifyOutcome::Updated,
            Some("rolled_back" | "failed") => {
                let reason = parse_config_field(config, "update_error").unwrap_or("").to_string();
                return RemoteVerifyOutcome::Failed { running, reason };
            }
            _ => {}
        }
    }
    RemoteVerifyOutcome::Unconfirmed { running }
}

fn verify_remote_versions(
    backend: &Backend,
    pending: &mut Vec<(EndpointId, String, String)>,
) -> Vec<(EndpointId, RemoteVerifyOutcome)> {
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut outcomes: Vec<(EndpointId, RemoteVerifyOutcome)> = Vec::new();
    let mut last_running: std::collections::HashMap<EndpointId, String> = std::collections::HashMap::new();
    while !pending.is_empty() && Instant::now() < deadline {
        let mut still_pending = Vec::new();
        for (id, version, attempt) in pending.drain(..) {
            if Instant::now() >= deadline {
                still_pending.push((id, version, attempt));
                continue;
            }
            match backend.request(&format!("admin-get-config\t{id}")) {
                Ok(config) => match inspect_remote_update_config(&config, &version, &attempt) {
                    RemoteVerifyOutcome::Updated => outcomes.push((id, RemoteVerifyOutcome::Updated)),
                    failed @ RemoteVerifyOutcome::Failed { .. } => outcomes.push((id, failed)),
                    RemoteVerifyOutcome::Unconfirmed { running } => {
                        if let Some(r) = running {
                            last_running.insert(id, r);
                        }
                        still_pending.push((id, version, attempt));
                    }
                },
                Err(_) => still_pending.push((id, version, attempt)),
            }
        }
        *pending = still_pending;
        if !pending.is_empty() {
            std::thread::sleep(Duration::from_secs(3).min(deadline.saturating_duration_since(Instant::now())));
        }
    }
    for (id, _, _) in pending.iter() {
        outcomes.push((*id, RemoteVerifyOutcome::Unconfirmed { running: last_running.remove(id) }));
    }
    outcomes
}

#[cfg(test)]
#[test]
fn remote_update_requires_matching_receipt_and_running_version() {
    let attempt = "ff34ff34ff34ff34ff34ff34ff34ff34";
    assert!(matches!(remote_update_reply("updating\t1.2.9"), RemoteUpdateReply::Updating("1.2.9", None)));
    assert!(matches!(remote_update_reply(&format!("updating\t1.2.9\t{attempt}")), RemoteUpdateReply::Updating("1.2.9", Some(id)) if id == attempt));
    assert!(matches!(remote_update_reply("up_to_date\t1.2.9"), RemoteUpdateReply::UpToDate("1.2.9")));
    assert!(matches!(remote_update_reply("unknown\tclosed"), RemoteUpdateReply::Unknown));
    let cfg = |running: &str, id: &str, status: &str| {
        format!("version={running}\nupdate_target=1.2.9\nupdate_attempt={id}\nupdate_status={status}\n")
    };
    for response in ["version=1.2.9\n".into(), cfg("1.2.9", "prior", "ok"), cfg("1.2.8", "prior", "rolled_back"), cfg("1.2.8", attempt, "ok")] {
        assert!(matches!(inspect_remote_update_config(&response, "v1.2.9", attempt), RemoteVerifyOutcome::Unconfirmed { .. }));
    }
    assert_eq!(inspect_remote_update_config(&cfg("1.2.9", attempt, "ok"), "1.2.9", attempt), RemoteVerifyOutcome::Updated);
    assert!(matches!(inspect_remote_update_config(&cfg("1.2.8", attempt, "rolled_back"), "1.2.9", attempt), RemoteVerifyOutcome::Failed { .. }));
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// `c` (0xRRGGBB) at opacity `a`, premultiplied.
const fn rgba(c: u32, a: f32) -> Color32 {
    Color32::from_rgba_premultiplied(
        (((c >> 16) & 0xff) as f32 * a + 0.5) as u8,
        (((c >> 8) & 0xff) as f32 * a + 0.5) as u8,
        ((c & 0xff) as f32 * a + 0.5) as u8,
        (255.0 * a + 0.5) as u8,
    )
}

/// A neutral overlay at `a`/255, so a button or field looks right on every
/// surface: white over the dark theme, black (fainter) over the light one.
fn veil(a: u8) -> Color32 {
    if theme::light() {
        Color32::from_black_alpha((a as f32 * 0.55).round() as u8)
    } else {
        Color32::from_rgba_premultiplied(a, a, a, a)
    }
}

// ---- The two themes: the window shows the system's acrylic backdrop ----

fn glass() -> bool {
    theme::glass()
}

/// One theme's colours, the demo's tokens (`docs/redesign/desktop.html`:
/// `lobby7.css` over `desktop.css`), premultiplied. Derived live from
/// `(theme::light(), theme::axes())` via OKLCH; when `vivid == 0` it falls
/// back verbatim to the neutral `LIGHT` / `DARK` glass tokens.
#[derive(Clone, Copy)]
#[allow(dead_code)] // Some tokens wait for the areas not restyled yet.
struct Pal {
    /// The window's tint over the backdrop: the colour of `--win-bg`, at 30%
    /// instead of the demo's 62% / 58%, because the system's acrylic already
    /// lays a grey of its own under it (the demo has a plain blur there).
    tint: Color32,
    /// The window where there is no backdrop.
    solid: Color32,
    text: Color32,
    text2: Color32,
    text3: Color32,
    card: Color32,
    fill: Color32,
    fill_hover: Color32,
    /// The light that follows the pointer over a card.
    sheen: Color32,
    field: Color32,
    field_focus: Color32,
    stroke: Color32,
    sep: Color32,
    /// A card's 1px rim: top left, a third in, bottom right.
    rim_hi: Color32,
    rim_mid: Color32,
    rim_lo: Color32,
    /// The small shadow under cards (`--sh-sm`).
    shadow: Color32,
    /// Menus, toasts and dialogs inside the window.
    pop: Color32,
    /// The side pane's selected line.
    nav_ind: Color32,
    /// The primary button, top to bottom (one colour in the dark theme).
    btn_primary: Color32,
    btn_primary_lo: Color32,
    on_accent: Color32,
    /// The inner top light of raised controls.
    btn_rim: Color32,
    /// A switch that is on, top to bottom; one that is off.
    switch_on: Color32,
    switch_on_lo: Color32,
    switch_off: Color32,
    green: Color32,
    green_tint: Color32,
    amber: Color32,
    amber_text: Color32,
    amber_tint: Color32,
    red: Color32,
    red_tint: Color32,
    danger: Color32,
    /// The dot of a device or relay that is not there.
    gone: Color32,
    /// A card that asks to be remembered: [ambient tint, sweeping wave peak, warm core].
    ask: [Color32; 3],
    ask_glow: Color32,
    scrim: Color32,
    /// The consent window.
    dlg_solid: Color32,
    dlg_edge: Color32,
    /// Device pictures.
    av: Color32,
    /// Whether OKLCH theme tinting is active (`vivid > 3`).
    tinted: bool,
    accent: Color32,
    accent_text: Color32,
    accent_glow: Color32,
    av_tint: Color32,
    av_fg: Color32,
    av_ring: Color32,
}

static DARK: Pal = Pal {
    tint: rgba(0x0a0c14, 0.30),
    solid: hex(0x15171f),
    text: hex(0xf5f5f7),
    text2: rgba(0xebebf5, 0.64),
    text3: rgba(0xebebf5, 0.40),
    card: rgba(0xffffff, 0.05),
    fill: rgba(0xffffff, 0.07),
    fill_hover: rgba(0xffffff, 0.11),
    sheen: rgba(0xffffff, 0.05),
    field: rgba(0x000000, 0.30),
    field_focus: rgba(0x000000, 0.40),
    stroke: rgba(0xffffff, 0.08),
    sep: rgba(0xffffff, 0.06),
    rim_hi: rgba(0xffffff, 0.20),
    rim_mid: rgba(0xffffff, 0.04),
    rim_lo: rgba(0xffffff, 0.07),
    shadow: rgba(0x000000, 0.35),
    pop: rgba(0x282a34, 0.96),
    nav_ind: rgba(0xffffff, 0.10),
    btn_primary: hex(0x3d8eea),
    btn_primary_lo: hex(0x2b7bd6),
    on_accent: hex(0xffffff),
    btn_rim: rgba(0xffffff, 0.12),
    switch_on: rgba(0xffffff, 0.44),
    switch_on_lo: rgba(0xffffff, 0.28),
    switch_off: rgba(0x000000, 0.26),
    green: hex(0x30d158),
    green_tint: rgba(0x30d158, 0.14),
    amber: hex(0xffb340),
    amber_text: hex(0xffc865),
    amber_tint: rgba(0xffb340, 0.13),
    red: hex(0xff453a),
    red_tint: rgba(0xff453a, 0.16),
    danger: hex(0xff6961),
    gone: hex(0x5c5f6b),
    ask: [rgba(0xffa828, 0.10), rgba(0xffba3c, 0.36), rgba(0xffda78, 0.14)],
    ask_glow: rgba(0xffa028, 0.42),
    scrim: rgba(0x020308, 0.48),
    dlg_solid: hex(0x24252c),
    dlg_edge: rgba(0xffffff, 0.10),
    av: rgba(0xffffff, 0.10),
    tinted: false,
    accent: hex(0x0a84ff),
    accent_text: hex(0x6cb6ff),
    accent_glow: rgba(0x2b7bd6, 0.36),
    av_tint: rgba(0xffffff, 0.10),
    av_fg: hex(0xf5f5f7),
    av_ring: rgba(0xffffff, 0.08),
};

static LIGHT: Pal = Pal {
    tint: rgba(0xf8f9fc, 0.30),
    solid: hex(0xeef0f4),
    text: hex(0x1d1d1f),
    text2: rgba(0x3c3c43, 0.72),
    text3: rgba(0x3c3c43, 0.46),
    card: rgba(0xffffff, 0.64),
    fill: rgba(0xffffff, 0.62),
    fill_hover: rgba(0xffffff, 0.92),
    sheen: rgba(0xffffff, 0.90),
    field: rgba(0xffffff, 0.55),
    field_focus: rgba(0xffffff, 0.85),
    stroke: rgba(0x000000, 0.075),
    sep: rgba(0x3c3c43, 0.12),
    rim_hi: rgba(0xffffff, 1.0),
    rim_mid: rgba(0xffffff, 0.25),
    rim_lo: rgba(0xffffff, 0.70),
    shadow: rgba(0x282c36, 0.20),
    pop: rgba(0xfcfcfe, 0.97),
    nav_ind: rgba(0xffffff, 0.78),
    btn_primary: hex(0x1f84f2),
    btn_primary_lo: hex(0x0a70e0),
    on_accent: hex(0xffffff),
    btn_rim: rgba(0xffffff, 0.90),
    switch_on: rgba(0x3c3e4a, 0.62),
    switch_on_lo: rgba(0x2c2e38, 0.70),
    switch_off: rgba(0x000000, 0.09),
    green: hex(0x28b44c),
    green_tint: rgba(0x34c759, 0.14),
    amber: hex(0xff9500),
    amber_text: hex(0xc26a00),
    amber_tint: rgba(0xff9500, 0.12),
    red: hex(0xff3b30),
    red_tint: rgba(0xff3b30, 0.10),
    danger: hex(0xe0352b),
    gone: hex(0xaeaeb2),
    ask: [rgba(0xffa010, 0.10), rgba(0xffa818, 0.38), rgba(0xffcc55, 0.14)],
    ask_glow: rgba(0xff9600, 0.32),
    scrim: rgba(0xe4e5e9, 0.38),
    dlg_solid: hex(0xfbfbfc),
    dlg_edge: rgba(0x000000, 0.12),
    av: rgba(0xffffff, 0.70),
    tinted: false,
    accent: hex(0x007aff),
    accent_text: hex(0x0066d6),
    accent_glow: rgba(0x0a70e0, 0.28),
    av_tint: rgba(0xffffff, 0.70),
    av_fg: hex(0x1d1d1f),
    av_ring: rgba(0x000000, 0.075),
};

fn rgb3(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn rgba3(c: [u8; 3], a: f32) -> Color32 {
    rgba(theme::rgb_u32(c), a)
}

fn build_pal(light: bool, axes: theme::ThemeAxes) -> Pal {
    let mut p = if light { LIGHT } else { DARK };
    let d = theme::derive_theme(axes, light);
    if !d.tinted {
        return p;
    }
    let v = axes.vivid as f32 / 100.0;
    p.tinted = true;
    p.tint = rgba3(d.base_tint, if light { 0.28 + 0.10 * v } else { 0.30 + 0.11 * v });
    p.solid = rgb3(d.solid_base);
    p.accent = rgb3(d.accent);
    p.accent_text = rgb3(if light { d.accent_lo } else { d.accent_hi });
    p.accent_glow = rgba3(d.accent, if light { 0.30 } else { 0.40 });
    p.btn_primary = rgb3(d.accent_hi);
    p.btn_primary_lo = rgb3(d.accent_lo);
    p.switch_on = rgb3(d.accent_hi);
    p.switch_on_lo = rgb3(d.accent);
    p.shadow = rgba3(d.shadow, if light { 0.22 } else { 0.38 });
    p.nav_ind = if light { rgba(0xffffff, 0.82) } else { rgba3(d.accent, 0.15) };
    p.av_tint = rgba3(d.accent, if light { 0.13 } else { 0.17 });
    p.av_fg = rgb3(if light { d.accent_lo } else { d.accent_hi });
    p.av_ring = rgba3(d.accent, if light { 0.22 } else { 0.25 });
    p
}

/// The active palette derived from `(theme::light(), theme::axes())`, cached per thread.
fn pal() -> Pal {
    use std::cell::Cell;
    thread_local! {
        static CACHE: Cell<(bool, theme::ThemeAxes, Pal)> = Cell::new((false, theme::ThemeAxes::DEFAULT, DARK));
        static INIT: Cell<bool> = const { Cell::new(false) };
    }
    let light = theme::light();
    let axes = theme::axes();
    CACHE.with(|c| {
        let (cl, ca, cp) = c.get();
        if INIT.with(Cell::get) && cl == light && ca == axes {
            cp
        } else {
            let next = build_pal(light, axes);
            c.set((light, axes, next));
            INIT.with(|i| i.set(true));
            next
        }
    })
}


/// A card's 1px rim, the demo's `linear-gradient(165deg, rim-hi, rim-mid
/// 30%, transparent 60%, rim-lo)`.
fn rim(p: &egui::Painter, rect: Rect, radius: f32) {
    use egui::epaint::{CornerRadiusF32, PathShape, PathStroke, tessellator::path::rounded_rectangle};
    let mut points = Vec::new();
    rounded_rectangle(&mut points, rect.shrink(0.5), CornerRadiusF32::same((radius - 0.5).max(0.0)));
    let a = 165f32.to_radians();
    let dir = vec2(a.sin(), -a.cos());
    let len = (rect.width() * dir.x.abs() + rect.height() * dir.y.abs()).max(1.0);
    let center = rect.center();
    let c = pal();
    let stops = [(0.0, c.rim_hi), (0.3, c.rim_mid), (0.6, Color32::TRANSPARENT), (1.0, c.rim_lo)];
    let stroke = PathStroke::new_uv(1.0, move |_, pos| {
        let t = ((pos - center).dot(dir) / len + 0.5).clamp(0.0, 1.0);
        let i = stops.iter().position(|s| s.0 >= t).unwrap_or(stops.len() - 1).max(1);
        let (t0, c0) = stops[i - 1];
        let (t1, c1) = stops[i];
        let k = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
        c0.lerp_to_gamma(c1, k)
    });
    p.add(egui::Shape::Path(PathShape { points, closed: true, fill: Color32::TRANSPARENT, stroke }));
}
/// Corners of buttons and text fields.
const CONTROL_RADIUS: u8 = 6;
/// How long a toast stays, and one with 撤回.
const TOAST_LIFE: f32 = 4.8;
const TOAST_UNDO_LIFE: f32 = 6.5;
/// The toast's way in (`island`), and how long it shrinks away before it
/// is taken out.
const TOAST_IN: f32 = 0.6;
const TOAST_OUT: f32 = 0.19;
/// The toasts at most on screen; a newer one pushes out the oldest.
const TOASTS_MAX: usize = 3;
/// Width of a popup menu's lines (`.menu`: 216 wide, padded 6).
const MENU_WIDTH: f32 = 204.0;
/// A device card, and where its text starts (past the picture: 12 + 36 + 11).
const ROW_HEIGHT: f32 = 62.0;
const ROW_TEXT: f32 = 59.0;
/// The device cards' grid: columns at least this wide, this far apart.
const DEV_CARD_MIN: f32 = 268.0;
const DEV_GAP: f32 = 8.0;
/// Corners of a device card.
const DEV_RADIUS: f32 = 14.0;

/// The font families besides egui's own.
const BOLD: &str = "bold";
const ICONS: &str = "icons";
const CHROME_LATIN: &str = "latin";

/// Segoe Fluent Icons (Windows 11), or Segoe MDL2 Assets (Windows 10) at the same code points.
#[cfg(not(target_os = "macos"))]
mod ic {
    pub const DESKTOP: char = '\u{E7F4}';
    pub const COPY: char = '\u{E8C8}';
    pub const LINK: char = '\u{E71B}';
    pub const DEVICES: char = '\u{E772}';
    pub const GEAR: char = '\u{E713}';
    pub const MORE: char = '\u{E712}';
    pub const DEL: char = '\u{E74D}';
    pub const RENAME: char = '\u{E8AC}';
    pub const TERM: char = '\u{E756}';
    pub const CHECK: char = '\u{E73E}';
    pub const WARN: char = '\u{E7BA}';
    pub const INFO: char = '\u{E946}';
    pub const OK: char = '\u{E930}';
    pub const SHIELD: char = '\u{EA18}';
    pub const PLUS: char = '\u{E710}';
    pub const GLOBE: char = '\u{E774}';
    pub const WIFI: char = '\u{E701}';
    pub const SERVER: char = '\u{E968}';
    pub const LOCK: char = '\u{E72E}';
    pub const POWER: char = '\u{E7E8}';
    pub const BOT: char = '\u{E99A}';
    pub const SERVICE: char = '\u{E912}';
    pub const BOLT: char = '\u{E945}';
    pub const ERR: char = '\u{EA39}';
    pub const REFRESH: char = '\u{E72C}';
    pub const PHONE: char = '\u{E8EA}';
    pub const LAPTOP: char = '\u{E7F8}';
    pub const TABLET: char = '\u{E70A}';
    pub const THEME: char = '\u{E790}';
    pub const BRUSH: char = '\u{E771}';
    pub const CHEVRON_DOWN: char = '\u{E70D}';
    pub const CHEVRON_UP: char = '\u{E70E}';
    pub const OPEN_EXTERNAL: char = '\u{E8A7}';
}

/// macOS: no Segoe icons; Unicode symbols from Apple Symbols / Arial Unicode instead.
#[cfg(target_os = "macos")]
mod ic {
    pub const DESKTOP: char = '\u{25AD}';
    pub const COPY: char = '\u{2398}';
    pub const LINK: char = '\u{26AD}';
    pub const DEVICES: char = '\u{29C9}';
    pub const GEAR: char = '\u{2699}';
    pub const MORE: char = '\u{22EF}';
    pub const DEL: char = '\u{2715}';
    pub const RENAME: char = '\u{270E}';
    pub const TERM: char = '\u{276F}';
    pub const CHECK: char = '\u{2713}';
    pub const WARN: char = '\u{26A0}';
    pub const INFO: char = '\u{24D8}';
    pub const OK: char = '\u{2714}';
    pub const SHIELD: char = '\u{26E8}';
    pub const PLUS: char = '\u{FF0B}';
    pub const GLOBE: char = '\u{25CE}';
    pub const WIFI: char = '\u{2261}';
    pub const SERVER: char = '\u{25A4}';
    pub const LOCK: char = '\u{26BF}';
    pub const POWER: char = '\u{23FB}';
    pub const BOT: char = '\u{263A}';
    pub const SERVICE: char = '\u{26ED}';
    pub const BOLT: char = '\u{03DF}';
    pub const ERR: char = '\u{2297}';
    pub const REFRESH: char = '\u{21BB}';
    pub const PHONE: char = '\u{25AF}';
    pub const LAPTOP: char = '\u{2328}';
    pub const TABLET: char = '\u{25AF}';
    pub const THEME: char = '\u{25D0}';
    pub const BRUSH: char = '\u{2710}';
    pub const CHEVRON_DOWN: char = '\u{2304}';
    pub const CHEVRON_UP: char = '\u{2303}';
    pub const OPEN_EXTERNAL: char = '\u{2197}';
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Devices,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTarget {
    SelfName,
    NetCheck,
    Relays,
    Vdisplay,
}

struct Toast {
    id: u64,
    tone: Tone,
    text: String,
    /// 撤回 takes back the pending deletion with this id.
    undo: Option<u64>,
    life: f32,
    /// Seconds shown without the pointer on it.
    shown: f32,
    /// The frame that last counted `shown`, and whether the pointer was on it then.
    last_tick: Instant,
    hovered: bool,
    born: Instant,
    closing: Option<Instant>,
    /// 撤回 was used (the deletion is not carried out then).
    acted: bool,
}

/// What the banners showed last, so they can fold away with their text.
#[derive(Default)]
struct Cards {
    trouble: String,
    busy: String,
    hosting: String,
    asking: String,
}

/// A device to delete once the user says so.
#[derive(Clone)]
struct Confirm {
    id: EndpointId,
    name: String,
    /// The other side can be told now.
    there: bool,
}

#[derive(Default)]
struct NetCheckShared {
    gen_id: u64,
    running: bool,
    fixing: Option<String>,
    report: Option<crate::doctor::DoctorReport>,
    fix_done: Option<Result<String, String>>,
    collapsed: bool,
}

#[derive(Clone, Default)]
struct NetCheck {
    shared: Arc<Mutex<NetCheckShared>>,
    show_raw: bool,
}

impl NetCheck {
    fn snapshot(&self) -> (bool, Option<String>, Option<crate::doctor::DoctorReport>, bool) {
        let sh = self.shared.lock().unwrap();
        (sh.running, sh.fixing.clone(), sh.report.clone(), sh.collapsed)
    }

    fn toggle_collapsed(&self) {
        let mut sh = self.shared.lock().unwrap();
        sh.collapsed = !sh.collapsed;
    }

    fn take_fix_done(&self) -> Option<Result<String, String>> {
        self.shared.lock().unwrap().fix_done.take()
    }

    fn start(&self, ctx: &egui::Context, input: crate::doctor::DoctorInput) {
        if super::backend::PREVIEW {
            return;
        }
        let gen_id = {
            let mut sh = self.shared.lock().unwrap();
            sh.gen_id += 1;
            sh.running = true;
            sh.collapsed = false;
            sh.gen_id
        };
        let shared = self.shared.clone();
        let thread_ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("net-doctor".into()).spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_multi_thread().enable_all().build() else {
                let mut sh = shared.lock().unwrap();
                if sh.gen_id == gen_id {
                    sh.running = false;
                }
                thread_ctx.request_repaint();
                return;
            };
            let report = rt.block_on(crate::doctor::diagnose(input));
            let mut sh = shared.lock().unwrap();
            if sh.gen_id == gen_id {
                sh.report = Some(report);
                sh.running = false;
            }
            thread_ctx.request_repaint();
        });
        if spawned.is_err() {
            let mut sh = self.shared.lock().unwrap();
            if sh.gen_id == gen_id {
                sh.running = false;
            }
        }
        ctx.request_repaint();
    }

    fn start_fix(&self, ctx: &egui::Context, action: crate::doctor::FixAction, label: String) {
        if super::backend::PREVIEW {
            return;
        }
        {
            let mut sh = self.shared.lock().unwrap();
            if sh.fixing.is_some() {
                return;
            }
            sh.fixing = Some(label);
        }
        let shared = self.shared.clone();
        let thread_ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("net-fix".into()).spawn(move || {
            let res = crate::doctor::run_fix_elevated(&action).map_err(|e| format!("{e:#}"));
            let mut sh = shared.lock().unwrap();
            sh.fixing = None;
            sh.fix_done = Some(res);
            thread_ctx.request_repaint();
        });
        if spawned.is_err() {
            let mut sh = self.shared.lock().unwrap();
            sh.fixing = None;
            sh.fix_done = Some(Err(tr("无法启动修复线程", "Failed to start fix thread").into()));
        }
        ctx.request_repaint();
    }
}

#[derive(Clone, Default)]
enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(crate::update::Manifest),
    Downloading {
        version: String,
        done: u64,
        total: Option<u64>,
    },
    ReadyToApply(std::path::PathBuf, String),
    Error(String),
}

#[derive(Clone, Default)]
struct SelfUpdate {
    state: Arc<Mutex<UpdatePhase>>,
}

impl SelfUpdate {
    fn snapshot(&self) -> UpdatePhase {
        self.state.lock().unwrap().clone()
    }

    fn take_ready(&self) -> Option<(std::path::PathBuf, String)> {
        let mut s = self.state.lock().unwrap();
        if let UpdatePhase::ReadyToApply(path, ver) = &*s {
            let out = (path.clone(), ver.clone());
            *s = UpdatePhase::Idle;
            Some(out)
        } else {
            None
        }
    }

    fn fail(&self, msg: String) {
        *self.state.lock().unwrap() = UpdatePhase::Error(msg);
    }

    fn handle_spawn(&self, ctx: &egui::Context, result: std::io::Result<std::thread::JoinHandle<()>>) {
        if let Err(err) = result {
            self.fail(err.to_string());
            ctx.request_repaint();
        }
    }

    fn start_check(&self, ctx: &egui::Context) {
        if super::backend::PREVIEW {
            self.fail(tr("预览版不检查更新", "The preview does not check for updates").into());
            ctx.request_repaint();
            return;
        }
        {
            let mut s = self.state.lock().unwrap();
            if matches!(*s, UpdatePhase::Checking | UpdatePhase::Downloading { .. } | UpdatePhase::ReadyToApply(..)) {
                return;
            }
            *s = UpdatePhase::Checking;
        }
        ctx.request_repaint();
        let state = self.state.clone();
        let worker_ctx = ctx.clone();
        let result = std::thread::Builder::new().name("update-check".into()).spawn(move || {
            let next = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => match rt.block_on(crate::update::check()) {
                    Ok(crate::update::CheckResult::UpToDate { .. }) => UpdatePhase::UpToDate,
                    Ok(crate::update::CheckResult::Available(m)) => UpdatePhase::Available(m),
                    Err(e) => UpdatePhase::Error(format!("{e:#}")),
                },
                Err(e) => UpdatePhase::Error(format!("{e:#}")),
            };
            *state.lock().unwrap() = next;
            worker_ctx.request_repaint();
        });
        self.handle_spawn(ctx, result);
    }

    fn start_download(&self, ctx: &egui::Context, manifest: crate::update::Manifest) {
        let version = manifest.version.trim().trim_start_matches('v').to_string();
        {
            let mut s = self.state.lock().unwrap();
            if matches!(*s, UpdatePhase::Downloading { .. } | UpdatePhase::ReadyToApply(..)) {
                return;
            }
            *s = UpdatePhase::Downloading { version: version.clone(), done: 0, total: None };
        }
        ctx.request_repaint();
        let state = self.state.clone();
        let worker_ctx = ctx.clone();
        let result = std::thread::Builder::new().name("update-dl".into()).spawn(move || {
            let mut last_repaint = Instant::now();
            let next = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => match rt.block_on(crate::update::download_and_stage(&manifest, |done, total| {
                    *state.lock().unwrap() = UpdatePhase::Downloading {
                        version: version.clone(),
                        done,
                        total,
                    };
                    if last_repaint.elapsed() >= Duration::from_millis(80) || Some(done) == total {
                        last_repaint = Instant::now();
                        worker_ctx.request_repaint();
                    }
                })) {
                    Ok(path) => UpdatePhase::ReadyToApply(path, version.clone()),
                    Err(e) => UpdatePhase::Error(format!("{e:#}")),
                },
                Err(e) => UpdatePhase::Error(format!("{e:#}")),
            };
            *state.lock().unwrap() = next;
            worker_ctx.request_repaint();
        });
        self.handle_spawn(ctx, result);
    }
}

struct RemoteConfigModal {
    id: EndpointId,
    name: String,
    loading: bool,
    saving: bool,
    version: String,
    service: bool,
    relays: Vec<String>,
    relay_primary: bool,
    public_relays: bool,
    lan_visible: bool,
    boot_online: bool,
    lock_control: bool,
    stay_awake: bool,
    host_only: bool,
    sync_local_relays: bool,
    error: Option<String>,
}

enum RemoteAdminEvent {
    ConfigLoaded { id: EndpointId, generation: u64, result: Result<String, String> },
    ConfigSaved { id: EndpointId, generation: u64, result: Result<String, String> },
    Toast { tone: Tone, text: String },
}

impl RemoteAdminEvent {
    fn is_current(&self, open_generation: u64) -> bool {
        match self {
            Self::ConfigLoaded { generation, .. } | Self::ConfigSaved { generation, .. } => *generation == open_generation,
            Self::Toast { .. } => true,
        }
    }
}

#[derive(Clone, Copy)]
struct DeployExportOpts {
    host_only: bool,
    install_service: bool,
    open_lobby: bool,
}

impl Default for DeployExportOpts {
    fn default() -> Self {
        Self { host_only: false, install_service: true, open_lobby: false }
    }
}

struct QrPop {
    code: String,
    matrix: qr::QrCode,
    split_rect: Rect,
    opened_at: Instant,
    fresh_at: Instant,
    copied_text_at: Option<Instant>,
    copied_img_at: Option<Instant>,
    seen_in_snap: bool,
    just_opened: bool,
}

pub struct App {
    hwnd: HWND,
    b: Backend,
    page: Page,
    paste: String,
    copied: Option<Instant>,
    qr: Option<QrPop>,
    toasts: Vec<Toast>,
    next_id: u64,
    /// The node's notice already shown.
    seen_notice: Option<String>,
    cards: Cards,
    /// 「以后」 on the banner saying so, until the window closes.
    update_later: bool,
    /// 「不再提示」 on the Windows transparency-effects banner (also persisted in settings).
    trans_tip_dismissed: bool,
    /// macOS: 「以后」 on the permission banners, until the window closes.
    #[cfg(target_os = "macos")]
    perm_later: bool,
    renaming: Option<(EndpointId, String)>,
    /// The unreachable device whose explanation is open.
    why: Option<EndpointId>,
    confirm: Option<Confirm>,
    /// The name in the settings while it is edited.
    name: String,
    saved: Option<Instant>,
    adding_relay: bool,
    relay_paste: String,
    relay_probe_at: Option<Instant>,
    page_anim: Option<Instant>,
    scroll_to_dev: Option<EndpointId>,
    highlight_dev: Option<(EndpointId, Instant)>,
    scroll_to_settings: Option<SettingsTarget>,
    highlight_settings: Option<(SettingsTarget, Instant)>,
    focus_name: bool,
    skill_state: crate::term::SkillState,
    self_update: SelfUpdate,
    net_check: NetCheck,
    /// 只被控 in this frame's snapshot: no way of controlling other devices.
    host_only: bool,
    /// 远程运维与批量部署 UI 开关（默认隐藏，通过 `remote-control set fleet on` 开启）。
    fleet_mode: bool,
    vdisp_info_open: bool,
    vdisp_err_open: bool,
    vdisp_add_open: bool,
    vdisp_w: String,
    vdisp_h: String,
    vdisp_hz: String,
    vdisp_form_init: bool,
    theme_diy_open: bool,
    theme_save_due: Option<(theme::ThemeAxes, Instant)>,
    hosting_active: bool,
    remote_cfg: Option<RemoteConfigModal>,
    remote_cfg_generation: u64,
    admin_events: Arc<Mutex<Vec<RemoteAdminEvent>>>,
    deploy_opts: DeployExportOpts,
}

/// `hidden`: started at sign-in, with only the icon in the tray.
pub fn run(b: Backend, hidden: bool) -> anyhow::Result<()> {
    host::run(
        host::Config {
            // The preview's own title: nothing that looks for the real lobby's window finds it.
            title: if super::backend::PREVIEW { "Remote Control 预览" } else { "Remote Control" },
            // The demo's window, title bar included (it is drawn here).
            inner_size: [940.0, 624.0],
            min_inner_size: [720.0, 496.0],
            hidden,
        },
        move |ctx, hwnd| {
            setup(ctx);
            let repaint_ctx = ctx.clone();
            b.on_change(move || repaint_ctx.request_repaint());
            App {
                hwnd,
                b,
                page: Page::Devices,
                paste: String::new(),
                copied: None,
                qr: None,
                toasts: Vec::new(),
                next_id: 1,
                seen_notice: None,
                cards: Cards::default(),
                renaming: None,
                why: None,
                confirm: None,
                name: String::new(),
                saved: None,
                adding_relay: false,
                relay_paste: String::new(),
                update_later: false,
                trans_tip_dismissed: false,
                #[cfg(target_os = "macos")]
                perm_later: false,
                relay_probe_at: None,
                page_anim: None,
                scroll_to_dev: None,
                highlight_dev: None,
                scroll_to_settings: None,
                highlight_settings: None,
                focus_name: false,
                skill_state: crate::term::skill_state(),
                self_update: SelfUpdate::default(),
                net_check: NetCheck::default(),
                host_only: false,
                fleet_mode: false,
                vdisp_info_open: false,
                vdisp_err_open: false,
                vdisp_add_open: false,
                vdisp_w: "1920".into(),
                vdisp_h: "1080".into(),
                vdisp_hz: "60".into(),
                vdisp_form_init: false,
                theme_diy_open: false,
                theme_save_due: None,
                hosting_active: false,
                remote_cfg: None,
                remote_cfg_generation: 0,
                admin_events: Arc::new(Mutex::new(Vec::new())),
                deploy_opts: DeployExportOpts::default(),
            }
        },
    )
    .map_err(|e| anyhow::anyhow!("lobby window: {e}"))
}

/// egui draws its own text; `default_fonts` is disabled to keep the binary
/// lean, so we load system fonts directly (Microsoft YaHei, Consolas, and
/// Windows' UI icon font for `ICONS`).
fn setup(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let read = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok());
    if let Some(bytes) = read(&[
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
        r"C:\Windows\Fonts\segoeui.ttf",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
    ]) {
        fonts.font_data.insert("cjk".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "cjk".into());
    }
    if let Some(bytes) = read(&[r"C:\Windows\Fonts\consola.ttf", r"C:\Windows\Fonts\lucon.ttf", "/System/Library/Fonts/Menlo.ttc"]) {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    }
    if fonts.font_data.contains_key("cjk") {
        fonts.families.entry(FontFamily::Monospace).or_default().push("cjk".into());
    }
    let regular = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut bold = Vec::new();
    if let Some(bytes) = read(&[r"C:\Windows\Fonts\msyhbd.ttc", r"C:\Windows\Fonts\msyhbd.ttf", "/System/Library/Fonts/STHeiti Medium.ttc"]) {
        fonts.font_data.insert("cjk-bold".into(), Arc::new(FontData::from_owned(bytes)));
        bold.push("cjk-bold".to_string());
    }
    bold.extend(regular.iter().cloned());
    fonts.families.insert(FontFamily::Name(BOLD.into()), bold);
    let mut icons = Vec::new();
    if let Some(bytes) = read(&[r"C:\Windows\Fonts\SegoeIcons.ttf", r"C:\Windows\Fonts\segmdl2.ttf"]) {
        fonts.font_data.insert("icons".into(), Arc::new(FontData::from_owned(bytes)));
        icons.push("icons".to_string());
    }
    // macOS: the symbols `ic` names there.
    #[cfg(target_os = "macos")]
    for (name, path) in [("symbols", "/System/Library/Fonts/Apple Symbols.ttf"), ("unicode", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf")] {
        if let Some(bytes) = read(&[path]) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            icons.push(name.to_string());
        }
    }
    icons.extend(regular.iter().cloned());
    fonts.families.insert(FontFamily::Name(ICONS.into()), icons);
    // Segoe UI for the title bar's Latin title, as the demo has it.
    let mut latin = Vec::new();
    if let Some(bytes) = read(&[r"C:\Windows\Fonts\segoeui.ttf", "/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Helvetica.ttc"]) {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(bytes)));
        latin.push("segoe".to_string());
    }
    latin.extend(regular);
    fonts.families.insert(FontFamily::Name(CHROME_LATIN.into()), latin);
    ctx.set_fonts(fonts);
    apply_theme(ctx);
    // winit emits 1.0 LineDelta per wheel notch regardless of Windows' scroll-lines
    // setting, and egui's 40pt default is ~2.5x slower than native Windows scrolling.
    #[allow(unused_mut)]
    let mut lines: u32 = 3;
    // SAFETY: `lines` is a valid out-pointer for a `u32` as required by `SPI_GETWHEELSCROLLLINES`.
    #[cfg(windows)]
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    #[cfg(windows)]
    if ok.is_err() {
        lines = 3;
    }
    let speed = if lines == u32::MAX { 400.0 } else { (lines as f32) * 36.0 };
    ctx.options_mut(|o| o.input_options.line_scroll_speed = speed);
}

/// The egui style in the app theme Windows uses now; again when it changes.
fn apply_theme(ctx: &egui::Context) {
    let light = theme::light();
    let which = if light { egui::Theme::Light } else { egui::Theme::Dark };
    ctx.set_theme(which);
    let c = pal();
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = c.pop;
    v.window_stroke = Stroke::new(1.0, c.stroke);
    v.window_corner_radius = CornerRadius::same(8);
    // Menus and tooltips (`.menu`): 14-point corners, the near part of the
    // demo's `--sh-md` (a menu adds the wide part itself), kept narrow
    // enough for a tooltip's height.
    v.menu_corner_radius = CornerRadius::same(14);
    v.window_shadow = Shadow { offset: [0, 10], blur: 30, spread: 0, color: c.shadow };
    v.popup_shadow = if light {
        Shadow { offset: [0, 3], blur: 12, spread: 0, color: rgba(0x282c36, 0.07) }
    } else {
        Shadow { offset: [0, 4], blur: 14, spread: 0, color: rgba(0x000000, 0.25) }
    };
    v.extreme_bg_color = c.field;
    v.text_edit_bg_color = Some(c.field);
    v.faint_bg_color = veil(6);
    v.selection.bg_fill = veil(60);
    // Also the outline of the text field that has the focus.
    v.selection.stroke = Stroke::new(1.0, veil(150));
    v.override_text_color = Some(c.text);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = v.panel_fill;
    w.noninteractive.weak_bg_fill = v.panel_fill;
    w.noninteractive.bg_stroke = Stroke::new(1.0, veil(18));
    w.noninteractive.corner_radius = CornerRadius::same(CONTROL_RADIUS);
    for (state, fill, stroke) in
        [(&mut w.inactive, 16, 16), (&mut w.hovered, 26, 30), (&mut w.active, 10, 18), (&mut w.open, 26, 30)]
    {
        state.weak_bg_fill = veil(fill);
        state.bg_fill = veil(fill + 10);
        state.bg_stroke = Stroke::new(1.0, veil(stroke));
        state.fg_stroke = Stroke::new(1.5, c.text);
        state.corner_radius = CornerRadius::same(CONTROL_RADIUS);
        state.expansion = 0.0;
    }
    ctx.style_mut_of(which, |s| {
        s.visuals = v;
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.menu_margin = Margin::same(6);
        s.interaction.tooltip_delay = 0.35;
        // Win11-style floating scrollbar: thin at rest, widens smoothly on hover/drag.
        s.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 8.0,
            floating_width: 3.0,
            floating_allocated_width: 0.0,
            bar_inner_margin: 2.0,
            bar_outer_margin: 3.0,
            handle_min_length: 28.0,
            ..egui::style::ScrollStyle::floating()
        };
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
    });
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Draws the icon `c`, centred on `at`.
fn glyph(p: &egui::Painter, at: Pos2, c: char, size: f32, color: Color32) {
    p.text(at, Align2::CENTER_CENTER, c, FontId::new(size, FontFamily::Name(ICONS.into())), color);
}

/// `text` on one line of at most `width`, cut with "…".
fn one_line(ui: &egui::Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// A turning ring, for something going on (`.spin`): a faint ring with a
/// quarter of it in `color`, once round in 0.7 s.
fn spin(ui: &egui::Ui, at: Pos2, r: f32, width: f32, color: Color32) {
    w_spin(ui.painter(), at, r, width, color);
}

/// [`spin`] on a painter of its own (one that is faded, say).
fn w_spin(p: &egui::Painter, at: Pos2, r: f32, width: f32, color: Color32) {
    p.circle_stroke(at, r, Stroke::new(width, w_accent_tint2()));
    let start = p.ctx().input(|i| i.time) as f32 * std::f32::consts::TAU / 0.7;
    let points = (0..=12)
        .map(|k| {
            let a = start + k as f32 / 12.0 * std::f32::consts::FRAC_PI_2;
            at + r * vec2(a.cos(), a.sin())
        })
        .collect();
    p.add(egui::Shape::line(points, Stroke::new(width, color)));
    p.ctx().request_repaint_after(Duration::from_millis(16));
}

// ---- Shared widget helpers: the demo's colours, easings and CSS-like shadows ----

/// `--accent-text`: the icons of settings lines, links, 添加.
fn w_accent_text() -> Color32 {
    pal().accent_text
}

/// `--accent`: the focus ring of a text field, the ring of a card jumped to.
fn w_accent() -> Color32 {
    pal().accent
}

/// `--accent-tint`, neutral when un-tinted or soft theme tint when tinted.
fn w_accent_tint() -> Color32 {
    let c = pal();
    if c.tinted {
        c.av_tint
    } else if theme::light() {
        rgba(0x000000, 0.06)
    } else {
        rgba(0xffffff, 0.10)
    }
}

fn w_accent_tint2() -> Color32 {
    let c = pal();
    if c.tinted {
        c.av_ring
    } else if theme::light() {
        rgba(0x000000, 0.10)
    } else {
        rgba(0xffffff, 0.16)
    }
}

fn w_accent_glow() -> Color32 {
    pal().accent_glow
}

/// `--row-hover`: a line under the pointer.
fn w_row_hover() -> Color32 {
    if theme::light() { rgba(0xffffff, 0.50) } else { rgba(0xffffff, 0.035) }
}

/// `--sh-sm`, the shadow under cards.
fn w_shadow_sm() -> WShadow {
    if theme::light() { WShadow::outer(0.0, 6.0, 16.0, -8.0, pal().shadow) } else { WShadow::outer(0.0, 6.0, 18.0, -6.0, pal().shadow) }
}

/// CSS `filter: brightness(k)` on a premultiplied colour.
fn w_bright(c: Color32, k: f32) -> Color32 {
    let a = c.a() as f32;
    let f = |v: u8| (v as f32 * k).min(a).round() as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

/// A CSS `cubic-bezier` timing function.
#[derive(Clone, Copy, PartialEq)]
struct WEase(f32, f32, f32, f32);

/// `--ease`, `--ease-out`, `--spring` (runs past the end and back),
/// `--spring-soft`, and CSS `ease`.
const W_EASE: WEase = WEase(0.2, 0.8, 0.2, 1.0);
const W_EASE_OUT: WEase = WEase(0.16, 1.0, 0.3, 1.0);
const W_SPRING: WEase = WEase(0.34, 1.56, 0.64, 1.0);
const W_CSS_EASE: WEase = WEase(0.25, 0.1, 0.25, 1.0);
const W_SPRING_SOFT: WEase = WEase(0.25, 1.25, 0.4, 1.0);

impl WEase {
    fn at(self, t: f32) -> f32 {
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let WEase(x1, y1, x2, y2) = self;
        let bez = |a: f32, b: f32, u: f32| {
            let v = 1.0 - u;
            3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
        };
        let slope = |a: f32, b: f32, u: f32| {
            let v = 1.0 - u;
            3.0 * v * v * a + 6.0 * v * u * (b - a) + 3.0 * u * u * (1.0 - b)
        };
        // Newton first, halving where the curve is too flat for it.
        let mut u = t;
        for _ in 0..8 {
            let d = slope(x1, x2, u);
            if d.abs() < 1e-6 {
                break;
            }
            u = (u - (bez(x1, x2, u) - t) / d).clamp(0.0, 1.0);
        }
        if (bez(x1, x2, u) - t).abs() > 1e-3 {
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..24 {
                u = (lo + hi) / 2.0;
                if bez(x1, x2, u) < t { lo = u } else { hi = u }
            }
        }
        bez(y1, y2, u)
    }
}

#[derive(Clone, Copy)]
struct WAnim {
    from: f32,
    to: f32,
    start: f64,
    dur: f32,
    ease: WEase,
}

/// A CSS transition: when `target` changes, the value runs from where it
/// is to `target` in `dur` seconds along `ease`. The first frame shows `target`.
fn w_anim(ctx: &egui::Context, id: Id, target: f32, dur: f32, ease: WEase) -> f32 {
    let now = ctx.input(|i| i.time);
    let at = |a: &WAnim| {
        if a.dur <= 0.0 {
            return a.to;
        }
        let p = ((now - a.start) as f32 / a.dur).clamp(0.0, 1.0);
        a.from + (a.to - a.from) * a.ease.at(p)
    };
    let a = ctx.data_mut(|d| {
        let a = d.get_temp_mut_or_insert_with(id, || WAnim { from: target, to: target, start: 0.0, dur: 0.0, ease });
        if a.to != target {
            let cur = at(a);
            *a = WAnim { from: cur, to: target, start: now, dur, ease };
        }
        *a
    });
    if now < a.start + a.dur as f64 {
        ctx.request_repaint();
    }
    at(&a)
}

/// One CSS `box-shadow`.
#[derive(Clone, Copy)]
struct WShadow {
    x: f32,
    y: f32,
    blur: f32,
    spread: f32,
    color: Color32,
    inset: bool,
}

impl WShadow {
    const fn outer(x: f32, y: f32, blur: f32, spread: f32, color: Color32) -> Self {
        WShadow { x, y, blur, spread, color, inset: false }
    }

    const fn inset(x: f32, y: f32, blur: f32, spread: f32, color: Color32) -> Self {
        WShadow { x, y, blur, spread, color, inset: true }
    }

    fn alpha(mut self, a: f32) -> Self {
        self.color = self.color.gamma_multiply(a.clamp(0.0, 1.0));
        self
    }
}

/// Points around a rounded rectangle, clockwise from the top left, with
/// their outward normals: denser near the corners, where shadows change.
fn w_outline(rect: Rect, radius: f32, near: f32) -> Vec<(Pos2, Vec2)> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let segs = ((r / 2.5).ceil() as usize).clamp(2, 10);
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    let mut out = Vec::new();
    for (i, &(c, a0)) in corners.iter().enumerate() {
        for k in 0..=segs {
            let a = (a0 + 90.0 * k as f32 / segs as f32).to_radians();
            let n = vec2(a.cos(), a.sin());
            out.push((c + n * r, n));
        }
        // The edge to the next corner.
        let (from, n) = *out.last().unwrap();
        let next = corners[(i + 1) % 4];
        let a1 = (next.1).to_radians();
        let to = next.0 + vec2(a1.cos(), a1.sin()) * r;
        let len = (to - from).length();
        if len > 1.0 {
            let dir = (to - from) / len;
            let mut s: Vec<f32> = Vec::new();
            for f in [0.15, 0.35, 0.6, 1.0, 1.5, 2.2] {
                s.push(near * f);
                s.push(len - near * f);
            }
            let step = (near * 2.5).max(24.0);
            let mut x = step;
            while x < len {
                s.push(x);
                x += step;
            }
            s.retain(|&v| v > 0.5 && v < len - 0.5);
            s.sort_by(f32::total_cmp);
            s.dedup_by(|a, b| (*a - *b).abs() < 1.0);
            out.extend(s.into_iter().map(|v| (from + dir * v, n)));
        }
    }
    out
}

/// Signed distance from `q` to a rounded rectangle (negative inside).
fn w_sdf(rect: Rect, r: f32, q: Pos2) -> f32 {
    let c = rect.center();
    let h = (rect.size() / 2.0).max(Vec2::ZERO);
    let r = r.min(h.x).min(h.y).max(0.0);
    let dx = (q.x - c.x).abs() - (h.x - r);
    let dy = (q.y - c.y).abs() - (h.y - r);
    vec2(dx.max(0.0), dy.max(0.0)).length() + dx.max(dy).min(0.0) - r
}

/// The normal distribution's CDF.
fn w_phi(x: f32) -> f32 {
    // Abramowitz & Stegun 7.1.26 for erf.
    let z = x / std::f32::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z.abs());
    let y = 1.0 - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6) * t * (-z * z).exp();
    0.5 * (1.0 + y.copysign(z))
}

/// A CSS `box-shadow` of a rounded rectangle, drawn only where CSS draws
/// it: outside the box for an outer shadow (so a see-through card stays
/// clear), inside for an inset one.
fn w_shadow(rect: Rect, radius: f32, s: WShadow) -> egui::Shape {
    if s.color.a() == 0 || !rect.is_positive() {
        return egui::Shape::Noop;
    }
    let sigma = (s.blur / 2.0).max(0.4);
    let moved = rect.translate(vec2(s.x, s.y));
    let (caster, cr) = if s.inset {
        (moved.shrink(s.spread), (radius - s.spread).max(0.0))
    } else {
        (moved.expand(s.spread), (radius + s.spread).max(0.0))
    };
    let cover = |q: Pos2| w_phi(-w_sdf(caster, cr, q) / sigma);
    let reach = s.x.abs().max(s.y.abs()) + s.spread.abs() + 3.0 * sigma + 1.0;
    let depth = if s.inset { reach.min(rect.width().min(rect.height()) / 2.0) } else { reach };
    let rings = ((depth / 1.5).ceil() as usize).clamp(3, 10);
    let outline = w_outline(rect, radius, depth);
    let n = outline.len() as u32;
    let mut mesh = egui::Mesh::default();
    for k in 0..=rings {
        let d = depth * (k as f32 / rings as f32).powf(1.5);
        for &(q, nrm) in &outline {
            let v = if s.inset { q - nrm * d } else { q + nrm * d };
            let a = if s.inset { 1.0 - cover(v) } else { cover(v) };
            mesh.colored_vertex(v, s.color.gamma_multiply(a));
        }
    }
    for k in 0..rings as u32 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (a, b, c, d) = (k * n + i, k * n + j, (k + 1) * n + i, (k + 1) * n + j);
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, d, c);
        }
    }
    egui::Shape::mesh(mesh)
}

/// A rounded rectangle filled top to bottom from `top` to `bottom`, with
/// a soft 1px edge like egui's own shapes.
fn w_fill(rect: Rect, radius: f32, top: Color32, bottom: Color32) -> egui::Shape {
    if top == bottom {
        return egui::Shape::rect_filled(rect, radius, top);
    }
    let outline = w_outline(rect, radius, 4.0);
    let n = outline.len() as u32;
    let col = |y: f32| top.lerp_to_gamma(bottom, ((y - rect.top()) / rect.height()).clamp(0.0, 1.0));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), col(rect.center().y));
    for &(q, nrm) in &outline {
        let v = q - nrm * 0.5;
        mesh.colored_vertex(v, col(v.y));
    }
    for &(q, nrm) in &outline {
        mesh.colored_vertex(q + nrm * 0.5, Color32::TRANSPARENT);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.add_triangle(0, 1 + i, 1 + j);
        mesh.add_triangle(1 + i, 1 + j, 1 + n + i);
        mesh.add_triangle(1 + j, 1 + n + j, 1 + n + i);
    }
    egui::Shape::mesh(mesh)
}

/// The light that follows the pointer over a card (`radial-gradient(…
/// circle at the pointer, sheen, transparent)`), kept inside its corners.
fn w_sheen(rect: Rect, radius: f32, at: Pos2, reach: f32, color: Color32) -> egui::Shape {
    let area = rect.intersect(Rect::from_center_size(at, Vec2::splat(2.0 * reach)));
    if !area.is_positive() || color.a() == 0 {
        return egui::Shape::Noop;
    }
    let step = 14.0;
    let nx = (area.width() / step).ceil().max(1.0) as u32;
    let ny = (area.height() / step).ceil().max(1.0) as u32;
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let inside = |q: Pos2| {
        let cx = q.x.clamp(rect.left() + r, rect.right() - r);
        let cy = q.y.clamp(rect.top() + r, rect.bottom() - r);
        let c = pos2(cx, cy);
        let v = q - c;
        if v.length() > r { c + v.normalized() * r } else { q }
    };
    let mut mesh = egui::Mesh::default();
    for j in 0..=ny {
        for i in 0..=nx {
            let q = inside(pos2(
                area.left() + area.width() * i as f32 / nx as f32,
                area.top() + area.height() * j as f32 / ny as f32,
            ));
            let a = (1.0 - (q - at).length() / reach).max(0.0);
            mesh.colored_vertex(q, color.gamma_multiply(a));
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            let a = j * (nx + 1) + i;
            let (b, c, d) = (a + 1, a + nx + 1, a + nx + 2);
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, d, c);
        }
    }
    egui::Shape::mesh(mesh)
}

/// A status dot (`.pdot`): 7px, with a glow of its own colour unless it is grey.
fn w_dot(p: &egui::Painter, at: Pos2, c: Color32) {
    if c != pal().gone {
        p.add(w_shadow(Rect::from_center_size(at, Vec2::splat(7.0)), 3.5, WShadow::outer(0.0, 0.0, 6.0, 0.0, c)));
    }
    p.circle_filled(at, 3.5, c);
}

/// Draws the icon `c` centred on `at`, turned by `angle` (radians, clockwise).
fn w_glyph(p: &egui::Painter, at: Pos2, c: char, size: f32, color: Color32, angle: f32) {
    let g = p.layout_no_wrap(c.to_string(), FontId::new(size, FontFamily::Name(ICONS.into())), color);
    let pos = at - g.size() / 2.0;
    p.add(egui::epaint::TextShape::new(pos, g, color).with_angle_and_anchor(angle, Align2::CENTER_CENTER));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Normal,
    /// The main action: light on the dark theme, dark on the light one.
    Primary,
    /// No fill until the pointer is on it.
    Ghost,
    /// Ends or deletes something.
    Danger,
    Link,
}

/// A pill button (the demo's `button`), its looks `.primary`, `.soft`,
/// `.ghost`, `.danger`, `.link`.
struct Btn<'a> {
    text: &'a str,
    icon: Option<char>,
    trail_icon: Option<char>,
    look: Look,
    small: bool,
    min_width: f32,
    enabled: bool,
    color: Option<Color32>,
    /// The accessible name, when the text alone would repeat on every row.
    name: Option<String>,
    height: Option<f32>,
    busy: bool,
}

impl<'a> Btn<'a> {
    fn new(text: &'a str) -> Self {
        Btn { text, icon: None, trail_icon: None, look: Look::Normal, small: false, min_width: 0.0, enabled: true, color: None, name: None, height: None, busy: false }
    }

    /// A turning ring before the text (`<span class="spin">`): it is at it.
    fn busy(mut self) -> Self {
        self.busy = true;
        self
    }

    fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    fn icon(mut self, c: char) -> Self {
        self.icon = Some(c);
        self
    }

    fn trail_icon(mut self, c: char) -> Self {
        self.trail_icon = Some(c);
        self
    }

    fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }

    fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }

    fn name(mut self, name: String) -> Self {
        self.name = Some(name);
        self
    }

    /// Another height than 32 (the demo's 30, 28, 26); the text gets smaller with it.
    fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }

    fn show(self, ui: &mut egui::Ui) -> egui::Response {
        let h = self.height.unwrap_or(if self.small { 22.0 } else { 32.0 });
        let size = if h >= 32.0 {
            13.0
        } else if h >= 29.0 {
            12.5
        } else {
            12.0
        };
        let pad = if self.look == Look::Link || (h <= 28.0 && !self.small) {
            10.0
        } else if self.small {
            9.0
        } else {
            14.0
        };
        let icon_size: f32 = if h >= 30.0 { 14.0 } else { 13.0 };
        let trail_size = (icon_size - 2.0).max(10.0);
        let g = ui.painter().layout_no_wrap(self.text.to_string(), font(size), Color32::PLACEHOLDER);
        let icon_w = if self.busy {
            13.0 + 6.0
        } else if self.icon.is_some() {
            icon_size + 6.0
        } else {
            0.0
        };
        let trail_w = if self.trail_icon.is_some() { trail_size + 5.0 } else { 0.0 };
        let w = (g.size().x + icon_w + trail_w + 2.0 * pad).max(self.min_width);
        let on = self.enabled && ui.is_enabled();
        let (rect, r) = ui.allocate_exact_size(vec2(w, h), if on { Sense::click() } else { Sense::hover() });
        let name = self.name.unwrap_or_else(|| self.text.to_string());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &name));
        let ctx = ui.ctx().clone();
        let hot = on && (r.hovered() || r.has_focus());
        let down = on && r.is_pointer_button_down_on();
        // Fills and colours take .2s, shadows .25s; a press shrinks in .1s and
        // springs back in .45s.
        let ht = w_anim(&ctx, r.id.with("hot"), hot as u8 as f32, 0.2, W_EASE);
        let st = w_anim(&ctx, r.id.with("sh"), hot as u8 as f32, 0.25, W_EASE);
        let press = w_anim(&ctx, r.id.with("down"), down as u8 as f32, if down { 0.1 } else { 0.45 }, W_SPRING);
        let scale = 1.0 - 0.07 * press;
        let br = Rect::from_center_size(rect.center(), rect.size() * scale);
        let rad = br.height() / 2.0;
        let c = pal();
        let none = Color32::TRANSPARENT;
        // A disabled parent already fades everything; a button turned off fades itself.
        let mut p = ui.painter().clone();
        if !self.enabled {
            p.multiply_opacity(0.42);
        }
        let rim_top = |p: &egui::Painter, col: Color32| {
            p.add(w_shadow(br, rad, WShadow::inset(0.0, 1.0, 0.0, 0.0, col)));
        };
        let text = match self.look {
            Look::Normal if self.color == Some(c.green) => {
                p.rect(br, rad, c.green_tint, Stroke::new(1.0, c.green_tint), StrokeKind::Inside);
                c.green
            }
            Look::Normal => {
                p.rect(br, rad, c.fill.lerp_to_gamma(c.fill_hover, ht), Stroke::new(1.0, c.stroke), StrokeKind::Inside);
                rim_top(&p, c.btn_rim);
                c.text
            }
            Look::Primary => {
                let k = if hot { 1.06 } else { 1.0 };
                if on {
                    let glow = w_accent_glow();
                    p.add(w_shadow(br, rad, WShadow::outer(0.0, 8.0 + 2.0 * st, 18.0 + 6.0 * st, -6.0, glow)));
                }
                p.add(w_fill(br, rad, w_bright(c.btn_primary, k), w_bright(c.btn_primary_lo, k)));
                if on {
                    rim_top(&p, rgba(0xffffff, 0.38 + 0.07 * st));
                    p.add(w_shadow(br, rad, WShadow::inset(0.0, -1.0, 0.0, 0.0, rgba(0x000000, 0.12))));
                }
                c.on_accent
            }
            Look::Ghost => {
                p.rect_filled(br, rad, none.lerp_to_gamma(c.fill, ht));
                c.text2.lerp_to_gamma(c.text, ht)
            }
            Look::Danger => {
                let k = if hot { 1.15 } else { 1.0 };
                p.rect_filled(br, rad, w_bright(c.red_tint, k));
                rim_top(&p, c.btn_rim);
                w_bright(c.danger, k)
            }
            Look::Link => {
                p.rect_filled(br, rad, none.lerp_to_gamma(w_accent_tint(), ht));
                w_accent_text()
            }
        };
        let text = self.color.unwrap_or(text);
        let g = if scale == 1.0 { g } else { p.layout_no_wrap(self.text.to_string(), font(size * scale), Color32::PLACEHOLDER) };
        let icon_w = icon_w * scale;
        let trail_w = trail_w * scale;
        let mut x = br.center().x - (icon_w + g.size().x + trail_w) / 2.0;
        if self.busy {
            w_spin(&p, pos2(x + 6.5 * scale, br.center().y), 5.5 * scale, 2.0, w_accent_text());
            x += icon_w;
        } else if let Some(ch) = self.icon {
            glyph(&p, pos2(x + icon_size * scale / 2.0, br.center().y), ch, icon_size * scale, text);
            x += icon_w;
        }
        let text_w = g.size().x;
        p.galley(pos2(x, br.center().y - g.size().y / 2.0), g, text);
        if let Some(ch) = self.trail_icon {
            let tx = x + text_w + 5.0 * scale + trail_size * scale / 2.0;
            glyph(&p, pos2(tx, br.center().y + 0.5 * scale), ch, trail_size * scale, text);
        }
        if on { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
    }
}

/// A round button with an icon (`button.icon`): no fill until the pointer
/// is on it. `red`: it deletes something, and turns red under the pointer.
fn icon_button(ui: &mut egui::Ui, c: char, size: f32, icon: f32, name: &str, red: bool) -> egui::Response {
    let on = ui.is_enabled();
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), if on { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, name));
    let ctx = ui.ctx().clone();
    let hot = on && (r.hovered() || r.has_focus());
    let down = on && r.is_pointer_button_down_on();
    let ht = w_anim(&ctx, r.id.with("hot"), hot as u8 as f32, 0.2, W_EASE);
    let press = w_anim(&ctx, r.id.with("down"), down as u8 as f32, if down { 0.1 } else { 0.45 }, W_SPRING);
    let scale = 1.0 - 0.07 * press;
    let br = Rect::from_center_size(rect.center(), rect.size() * scale);
    let p = pal();
    let (fill, color) = if red { (p.red_tint, p.danger) } else { (p.fill, p.text) };
    let painter = ui.painter();
    painter.rect_filled(br, br.height() / 2.0, Color32::TRANSPARENT.lerp_to_gamma(fill, ht));
    glyph(painter, br.center(), c, icon * scale, p.text2.lerp_to_gamma(color, ht));
    let r = r.on_hover_text(name);
    if on { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
}

/// An on/off switch (`.sw`, iOS 26 style): off, a darkened track sunk in;
/// on, a bright glass track. The white knob springs across, and while
/// pressed it stretches and turns into a glass lens.
fn switch(ui: &mut egui::Ui, on: &mut bool, enabled: bool, name: &str) -> egui::Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(46.0, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, *on, name));
    let ctx = ui.ctx().clone();
    let id = r.id;
    let down = enabled && r.is_pointer_button_down_on();
    let left = w_anim(&ctx, id.with("left"), if !*on { 2.0 } else if down { 14.0 } else { 20.0 }, 0.42, W_SPRING);
    let kw = w_anim(&ctx, id.with("w"), if down { 30.0 } else { 24.0 }, 0.3, W_SPRING);
    let ks = w_anim(&ctx, id.with("s"), if down { 1.22 } else { 1.0 }, 0.35, W_SPRING);
    let lens = w_anim(&ctx, id.with("lens"), down as u8 as f32, 0.25, W_CSS_EASE);
    // The track's colour is the off colour fading (.3s); the on gradient
    // and the shadows switch at once, as CSS does.
    let off = w_anim(&ctx, id.with("bg"), if *on { 0.0 } else { 1.0 }, 0.3, W_EASE);
    let c = pal();
    let light = theme::light();
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.35);
    }
    let rad = 14.0;
    if *on && !light {
        p.add(w_shadow(rect, rad, WShadow::outer(0.0, 0.0, 16.0, -6.0, rgba(0xffffff, 0.45))));
    }
    p.rect_filled(rect, rad, c.switch_off.gamma_multiply(off));
    if *on {
        p.add(w_fill(rect, rad, c.switch_on, c.switch_on_lo));
    }
    let shadows: &[WShadow] = match (light, *on) {
        (false, false) => &[WShadow::inset(0.0, 1.0, 2.0, 0.0, rgba(0x000000, 0.28)), WShadow::inset(0.0, 0.0, 0.0, 1.0, rgba(0xffffff, 0.07))],
        (false, true) => &[WShadow::inset(0.0, 1.0, 0.0, 0.0, rgba(0xffffff, 0.40)), WShadow::inset(0.0, 0.0, 0.0, 1.0, rgba(0xffffff, 0.16))],
        (true, false) => &[WShadow::inset(0.0, 1.0, 2.0, 0.0, rgba(0x000000, 0.12))],
        (true, true) => &[WShadow::inset(0.0, 1.0, 0.0, 0.0, rgba(0xffffff, 0.22))],
    };
    for s in shadows {
        if s.blur == 0.0 && s.x == 0.0 && s.y == 0.0 {
            p.rect_stroke(rect, rad, Stroke::new(s.spread, s.color), StrokeKind::Inside);
        } else {
            p.add(w_shadow(rect, rad, *s));
        }
    }
    let knob = Rect::from_min_size(pos2(rect.left() + left, rect.top() + 2.0), vec2(kw, 24.0));
    let knob = Rect::from_center_size(knob.center(), knob.size() * ks);
    let kr = knob.height() / 2.0;
    for s in [WShadow::outer(0.0, 3.0, 8.0, 0.0, rgba(0x000000, 0.2)), WShadow::outer(0.0, 1.0, 1.0, 0.0, rgba(0x000000, 0.1))] {
        p.add(w_shadow(knob, kr, s.alpha(1.0 - lens)));
    }
    p.add(w_shadow(knob, kr, WShadow::outer(0.0, 6.0, 16.0, 0.0, rgba(0x000000, 0.22)).alpha(lens)));
    p.rect_filled(knob, kr, Color32::WHITE.lerp_to_gamma(rgba(0xffffff, 0.28), lens));
    if lens > 0.0 {
        p.add(w_shadow(knob, kr, WShadow::inset(0.0, 2.0, 3.0, 0.0, rgba(0xffffff, 0.55)).alpha(lens)));
        p.rect_stroke(knob, kr, Stroke::new(1.0, rgba(0xffffff, 0.85).gamma_multiply(lens)), StrokeKind::Inside);
    }
    if enabled { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
}

/// Shows `add` while `open`, the way the demo's `slide-down` does: at its
/// full height at once, sliding down 8px and fading in over .3s; gone at
/// once when closed.
fn reveal(ui: &mut egui::Ui, id: Id, open: bool, gap: f32, add: impl FnOnce(&mut egui::Ui)) {
    let t = w_anim(ui.ctx(), id, open as u8 as f32, if open { 0.3 } else { 0.0 }, W_EASE_OUT);
    if !open {
        return;
    }
    let w = ui.available_width();
    let top = ui.cursor().min;
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(top + vec2(0.0, -8.0 * (1.0 - t)), vec2(w, f32::INFINITY))));
    if t < 1.0 {
        child.multiply_opacity(t);
    }
    add(&mut child);
    let h = child.min_rect().height();
    ui.allocate_space(vec2(w, h + gap));
}

#[derive(Clone, Copy)]
enum Tint {
    Red,
    Blue,
}

/// What a banner or a settings line starts with.
#[derive(Clone, Copy)]
enum Lead {
    Icon(char),
    Dot(Color32),
    Spin,
    /// The network check's heartbeat line.
    Pulse,
}

/// A banner (`.banner.red/.blue/.amber`): what is going on now, on a soft
/// tint of its colour, with its buttons on the right.
fn banner(ui: &mut egui::Ui, tint: Tint, lead: Lead, text: &str, buttons: impl FnOnce(&mut egui::Ui)) {
    let c = pal();
    let (fill, fg) = match tint {
        Tint::Red => (c.red_tint, c.danger),
        Tint::Blue => (w_accent_tint(), w_accent_text()),
    };
    // `slide-down .4s var(--spring-soft)` when it shows up (it was not
    // drawn the frame before): 8px down into place while it fades in.
    let id = ui.next_auto_id().with("banner");
    let (now, pass) = (ui.input(|i| i.time), ui.ctx().cumulative_pass_nr());
    let start = ui.ctx().data_mut(|d| {
        let (start, last) = d.get_temp::<(f64, u64)>(id).unwrap_or((now, 0));
        let start = if last + 1 < pass { now } else { start };
        d.insert_temp(id, (start, pass));
        start
    });
    let k = W_SPRING_SOFT.at(((now - start) / 0.4) as f32);
    if now - start < 0.4 {
        ui.ctx().request_repaint();
    }
    let w = ui.available_width();
    let top = ui.cursor().min;
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(top + vec2(0.0, -8.0 * (1.0 - k)), vec2(w, f32::INFINITY))));
    if k < 1.0 {
        child.multiply_opacity(k.clamp(0.0, 1.0));
    }
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, fill))
        .corner_radius(16)
        .inner_margin(Margin { left: 16, right: 10, top: 10, bottom: 10 })
        .show(&mut child, |ui| {
            ui.set_width(ui.available_width());
            let row = 34.0;
            let full = ui.available_rect_before_wrap();
            let mut acts = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(full.min, vec2(full.width(), row)))
                    .layout(Layout::right_to_left(Align::Center)),
            );
            acts.spacing_mut().item_spacing.x = 8.0;
            buttons(&mut acts);
            let btn_left = if acts.min_rect().width() > 0.0 { acts.min_rect().left() - 12.0 } else { full.right() };
            let icon_r = Rect::from_min_size(full.min, vec2(20.0, row));
            match lead {
                Lead::Icon(ch) => {
                    if !matches!(tint, Tint::Blue) {
                        // `drop-shadow(0 0 6px …)`: a soft halo of the icon's colour.
                        ui.painter().circle_filled(icon_r.center(), 9.0, fg.gamma_multiply(0.10));
                    }
                    glyph(ui.painter(), icon_r.center(), ch, 18.0, fg);
                }
                Lead::Spin => spin(ui, icon_r.center(), 8.0, 2.0, w_accent_text()),
                Lead::Pulse => set_pulse(ui.painter(), icon_r.center(), 20.0, fg),
                Lead::Dot(col) => w_dot(ui.painter(), icon_r.center(), col),
            }
            let text_x = full.left() + 20.0 + 12.0;
            let label_w = (btn_left - text_x).max(40.0);
            let g = ui.painter().layout(text.to_string(), font(14.0), c.text, label_w);
            let gh = g.size().y;
            let top_pad = ((row - gh) / 2.0).max(0.0);
            ui.painter().galley(pos2(text_x, full.top() + top_pad), g, c.text);
            let total_h = (top_pad + gh).max(acts.min_rect().height()).max(row);
            ui.allocate_exact_size(vec2(full.width(), total_h), Sense::hover());
        });
    let h = child.min_rect().height();
    ui.allocate_space(vec2(w, h));
}

/// A section's title, with a note after it.
fn section_head(ui: &mut egui::Ui, title: &str, note: Option<&str>) {
    section_head_with(ui, title, note, |_| {});
}

/// A section's title, with a note after it and optional controls on the
/// right (`.sh`: 6 in from both sides, 9 above what follows).
fn section_head_with(ui: &mut egui::Ui, title: &str, note: Option<&str>, right: impl FnOnce(&mut egui::Ui)) {
    let c = pal();
    let w = ui.available_width();
    let top = ui.cursor().min;
    let mut acts = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(top, vec2(w - 6.0, 26.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right(&mut acts);
    let line = if acts.min_rect().width() > 0.0 { 26.0 } else { 19.0 };
    let cy = top.y + line / 2.0;
    let p = ui.painter();
    let g = p.layout_no_wrap(title.to_string(), font(13.0), c.text);
    let tw = g.size().x;
    p.galley(pos2(top.x + 6.0, cy - g.size().y / 2.0), g, c.text);
    if let Some(n) = note {
        let g = p.layout_no_wrap(n.to_string(), font(12.0), c.text3);
        p.galley(pos2(top.x + 6.0 + tw + 8.0, cy - g.size().y / 2.0), g, c.text3);
    }
    let gap = (9.0 - ui.spacing().item_spacing.y).max(0.0);
    ui.allocate_exact_size(vec2(w, line + gap), Sense::hover());
}

/// The card that holds a section's rows or lines (`.group`).
fn group(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    group_highlighted(ui, 0.0, add)
}

/// Where the lines of the card being drawn put their hover (rect, 0..1),
/// for the card to paint under them, clipped to its corners.
fn set_rows_id() -> Id {
    Id::new("set_rows")
}

/// Gives the card's line at `rect` its hover (`.item:hover`, .2s), drawn
/// by the card under its lines.
fn set_row_hover(ui: &egui::Ui, rect: Rect, id: Id, hot: bool) {
    let ht = w_anim(ui.ctx(), id.with("hot"), hot as u8 as f32, 0.2, W_EASE);
    set_row_fill(ui, rect, ht);
}

/// Has the card paint `rect` with the hover colour at `t` (0..1).
fn set_row_fill(ui: &egui::Ui, rect: Rect, t: f32) {
    if t > 0.0 {
        ui.ctx().data_mut(|d| {
            if let Some(rows) = d.get_temp_mut_or_default::<Option<Vec<(Rect, f32)>>>(set_rows_id()) {
                rows.push((rect, t));
            }
        });
    }
}

/// `hi`: how much the card still shows it was jumped to (1 to 0): a ring
/// of the accent and a glow, fading back to the card's shadow.
fn group_highlighted(ui: &mut egui::Ui, hi: f32, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let under = ui.painter().add(egui::Shape::Noop);
    ui.ctx().data_mut(|d| d.insert_temp::<Option<Vec<(Rect, f32)>>>(set_rows_id(), Some(Vec::new())));
    let r = Frame::new()
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        })
        .response;
    let rows = ui.ctx().data_mut(|d| d.remove_temp::<Option<Vec<(Rect, f32)>>>(set_rows_id())).flatten().unwrap_or_default();
    let rect = r.rect;
    let rad = SET_RADIUS;
    let c = pal();
    let mut shapes = vec![w_shadow(rect, rad, w_shadow_sm().alpha(1.0 - hi))];
    if hi > 0.0 {
        shapes.push(w_shadow(rect, rad, WShadow::outer(0.0, 0.0, 30.0, 0.0, w_accent_glow()).alpha(hi)));
    }
    shapes.push(egui::Shape::rect_filled(rect, rad, c.card));
    for (row, t) in rows {
        let row = row.intersect(rect);
        if !row.is_positive() || t <= 0.0 {
            continue;
        }
        let top = if row.top() - rect.top() < 1.0 { rad as u8 } else { 0 };
        let bottom = if rect.bottom() - row.bottom() < 1.0 { rad as u8 } else { 0 };
        let corners = CornerRadius { nw: top, ne: top, sw: bottom, se: bottom };
        shapes.push(egui::Shape::rect_filled(row, corners, w_row_hover().gamma_multiply(t)));
    }
    // The light under the pointer fades in over .3s and stays where it left.
    let at_id = r.id.with("sheen_at");
    let pointer = ui.ctx().pointer_hover_pos().filter(|q| rect.contains(*q) && ui.rect_contains_pointer(rect));
    if let Some(q) = pointer {
        ui.ctx().data_mut(|d| d.insert_temp(at_id, q));
    }
    let st = w_anim(ui.ctx(), r.id.with("sheen"), pointer.is_some() as u8 as f32, 0.3, W_EASE);
    if st > 0.0 {
        let at = ui.ctx().data(|d| d.get_temp::<Pos2>(at_id)).unwrap_or(rect.center());
        shapes.push(w_sheen(rect, rad, at, 216.0, c.sheen.gamma_multiply(st)));
    }
    ui.painter().set(under, egui::Shape::Vec(shapes));
    set_rim(ui.painter(), rect, rad);
    if hi > 0.0 {
        ui.painter().rect_stroke(rect, rad, Stroke::new(2.0, w_accent().gamma_multiply(hi)), StrokeKind::Outside);
    }
    r
}

/// The rim of a settings card: `linear-gradient(165deg, rim-hi, rim-mid
/// 28%, transparent 55%, rim-lo)`, 1px inside its edge.
fn set_rim(p: &egui::Painter, rect: Rect, radius: f32) {
    use egui::epaint::{CornerRadiusF32, PathShape, PathStroke, tessellator::path::rounded_rectangle};
    let mut points = Vec::new();
    rounded_rectangle(&mut points, rect.shrink(0.5), CornerRadiusF32::same((radius - 0.5).max(0.0)));
    let a = 165f32.to_radians();
    let dir = vec2(a.sin(), -a.cos());
    let len = (rect.width() * dir.x.abs() + rect.height() * dir.y.abs()).max(1.0);
    let center = rect.center();
    let c = pal();
    let stops = [(0.0, c.rim_hi), (0.28, c.rim_mid), (0.55, Color32::TRANSPARENT), (1.0, c.rim_lo)];
    let stroke = PathStroke::new_uv(1.0, move |_, pos| {
        let t = ((pos - center).dot(dir) / len + 0.5).clamp(0.0, 1.0);
        let i = stops.iter().position(|s| s.0 >= t).unwrap_or(stops.len() - 1).max(1);
        let (t0, c0) = stops[i - 1];
        let (t1, c1) = stops[i];
        let k = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
        c0.lerp_to_gamma(c1, k)
    });
    p.add(egui::Shape::Path(PathShape { points, closed: true, fill: Color32::TRANSPARENT, stroke }));
}

/// Corners of the settings cards.
const SET_RADIUS: f32 = 16.0;

/// `text` wrapped at `width`, each line `line` high (the demo's line-height).
fn set_text(ui: &egui::Ui, text: &str, font: FontId, color: Color32, line: f32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    job.append(text, 0.0, TextFormat { font_id: font, color, line_height: Some(line), ..Default::default() });
    ui.painter().layout_job(job)
}

/// A section's title on the settings page (`.sh`): bold 13px, then a 12px
/// note in the third text colour, 9px above the card.
fn set_head(ui: &mut egui::Ui, title: &str, note: Option<&str>) {
    set_head_with(ui, title, note, 0.0, |_| {});
}

/// The same with controls `right_h` high at its end, all centred on one line.
fn set_head_with(ui: &mut egui::Ui, title: &str, note: Option<&str>, right_h: f32, right: impl FnOnce(&mut egui::Ui)) {
    let c = pal();
    let w = ui.available_width();
    let row_h = right_h.max(18.85);
    let (rect, _) = ui.allocate_exact_size(vec2(w, row_h + 9.0), Sense::hover());
    let row = Rect::from_min_size(rect.min + vec2(6.0, 0.0), vec2(w - 12.0, row_h));
    let mut acts = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
    acts.spacing_mut().item_spacing.x = 8.0;
    right(&mut acts);
    let end = if acts.min_rect().width() > 0.0 { acts.min_rect().left() - 8.0 } else { row.right() };
    let p = ui.painter();
    let t = p.layout_no_wrap(title.to_string(), font(13.0), c.text);
    let tw = t.size().x;
    p.galley(pos2(row.left(), row.center().y - t.size().y / 2.0), t, c.text);
    if let Some(n) = note {
        let x = row.left() + tw + 8.0;
        let g = one_line(ui, n, font(12.0), c.text3, end - x);
        ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, c.text3);
    }
}

/// A subtle external link placed on the right edge of a settings section header.
fn set_head_link(ui: &mut egui::Ui, label: &str, url: &str) -> egui::Response {
    let c = pal();
    let icon_size = 10.0;
    let gap = 3.0;
    let g = ui.painter().layout_no_wrap(label.to_string(), font(12.0), Color32::PLACEHOLDER);
    let tw = g.size().x;
    let th = g.size().y;
    let (rect, r) = ui.allocate_exact_size(vec2(tw + gap + icon_size, 18.85), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let hot = r.hovered() || r.has_focus();
    let col = if hot { w_accent_text() } else { c.text3 };
    let p = ui.painter();
    let ty = rect.center().y - th / 2.0;
    p.galley(pos2(rect.left(), ty), g, col);
    glyph(p, pos2(rect.left() + tw + gap + icon_size / 2.0, rect.center().y + 0.5), ic::OPEN_EXTERNAL, icon_size, col);
    if hot {
        let y = (ty + th).min(rect.bottom() - 0.5);
        p.line_segment([pos2(rect.left(), y), pos2(rect.left() + tw, y)], Stroke::new(1.0, col));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(url)
}

/// The settings page's title (`h1`): bold 22px, 14px above what follows.
fn set_title(ui: &mut egui::Ui, title: &str) {
    let c = pal();
    let g = ui.painter().layout_no_wrap(title.to_string(), bold(22.0), c.text);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0 + 14.0), Sense::hover());
    ui.painter().galley(pos2(rect.left(), rect.top() + (28.0 - g.size().y) / 2.0), g, c.text);
}

/// A text field (`input.field`): the field fill with a 1px line inside;
/// focused, a brighter fill, a 1.5px accent ring and a 4px tint around
/// it, both in .2s.
fn set_field(ui: &mut egui::Ui, edit: TextEdit<'_>, size: Vec2, pad: i8, font: FontId, enabled: bool) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let under = ui.painter().add(egui::Shape::Noop);
    // Margins are whole pixels: the text sits within half a pixel of the middle.
    let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font));
    let m = ((size.y - row_h) / 2.0).floor().max(0.0);
    let inner = rect.shrink2(vec2(0.0, ((size.y - row_h - 2.0 * m) / 2.0).max(0.0)));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    let frame = Frame::NONE.inner_margin(Margin { left: pad, right: pad, top: m as i8, bottom: m as i8 });
    let r = child.add_enabled(enabled, edit.font(font).text_color(pal().text).frame(frame).desired_width(size.x));
    let c = pal();
    let f = w_anim(ui.ctx(), r.id.with("focus"), r.has_focus() as u8 as f32, 0.2, W_EASE);
    let radius = 10.0;
    let mut shapes = Vec::new();
    if f > 0.0 {
        shapes.push(egui::Shape::rect_stroke(rect, radius, Stroke::new(4.0 * f, w_accent_tint().gamma_multiply(f)), StrokeKind::Outside));
    }
    shapes.push(egui::Shape::rect_filled(rect, radius, c.field.lerp_to_gamma(c.field_focus, f)));
    shapes.push(egui::Shape::rect_stroke(rect, radius, Stroke::new(1.0 + 0.5 * f, c.stroke.lerp_to_gamma(w_accent(), f)), StrokeKind::Inside));
    ui.painter().set(under, egui::Shape::Vec(shapes));
    r
}

/// Selects all of the text in the field `id`, as `input.select()` does.
fn set_select_all(ctx: &egui::Context, id: Id, len: usize) {
    use egui::text::{CCursor, CCursorRange};
    let mut st = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
    st.store(ctx, id);
}

/// The seg's thumb gliding to the chosen one: a spring that runs a little past.
const W_GLIDE: WEase = WEase(0.3, 1.3, 0.45, 1.0);

/// A segmented control (`.seg`): a sunk pill track, and a raised thumb
/// that glides (540ms) under the chosen option. Returns the one clicked.
fn set_seg(ui: &mut egui::Ui, labels: &[&str], on: usize) -> Option<usize> {
    let c = pal();
    let gs: Vec<_> = labels
        .iter()
        .map(|l| ui.painter().layout_no_wrap(l.to_string(), font(12.5), Color32::PLACEHOLDER))
        .collect();
    let widths: Vec<f32> = gs.iter().map(|g| g.size().x + 28.0).collect();
    let total = widths.iter().sum::<f32>() + 2.0 * (labels.len().saturating_sub(1)) as f32 + 6.0;
    let (rect, r) = ui.allocate_exact_size(vec2(total, 34.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 17.0, c.field);
    p.rect_stroke(rect, 17.0, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
    let mut x = rect.left() + 3.0;
    let mut rects = Vec::new();
    for w in &widths {
        rects.push(Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(*w, 28.0)));
        x += w + 2.0;
    }
    // Animated relative to the track, so scrolling does not set it gliding.
    let tx = w_anim(ui.ctx(), r.id.with("x"), rects[on].left() - rect.left(), 0.54, W_GLIDE);
    let tw = w_anim(ui.ctx(), r.id.with("w"), widths[on], 0.54, W_GLIDE);
    let thumb = Rect::from_min_size(pos2(rect.left() + tx, rect.top() + 3.0), vec2(tw, 28.0));
    p.add(w_shadow(thumb, 14.0, WShadow::outer(0.0, 2.0, 8.0, 0.0, rgba(0x000000, 0.18))));
    p.rect_filled(thumb, 14.0, if theme::light() { Color32::WHITE } else { c.fill_hover });
    p.add(w_shadow(thumb, 14.0, WShadow::inset(0.0, 1.0, 0.0, 0.0, c.btn_rim)));
    let mut picked = None;
    for (i, (g, br)) in gs.into_iter().zip(rects).enumerate() {
        let b = ui.interact(br, r.id.with(i), Sense::click());
        b.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, i == on, labels[i]));
        let hot = b.hovered() || b.has_focus();
        let k = w_anim(ui.ctx(), b.id.with("hot"), (hot || i == on) as u8 as f32, 0.2, W_EASE);
        let col = c.text2.lerp_to_gamma(c.text, k);
        ui.painter().galley(br.center() - g.size() / 2.0, g, col);
        if b.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && i != on {
            picked = Some(i);
        }
    }
    picked
}

/// The demo's `pulse` icon (network check): a heartbeat line, 1.6px.
fn set_pulse(p: &egui::Painter, at: Pos2, size: f32, color: Color32) {
    let s = size / 16.0;
    let pts = [(1.5, 8.5), (4.5, 8.5), (6.3, 4.5), (9.5, 12.5), (11.3, 8.5), (14.5, 8.5)];
    let points = pts.iter().map(|&(x, y)| at + vec2(x - 8.0, y - 8.0) * s).collect();
    p.add(egui::Shape::line(points, Stroke::new(1.6 * s, color)));
}

/// One line of a settings card (`.item`): an icon (or a dot), a title, a
/// line under it, the controls on the right, all centred on the line.
struct Item<'a> {
    title: &'a str,
    title_font: FontId,
    title_badge: Option<(&'a str, Color32, Color32)>,
    desc: Option<(&'a str, Color32)>,
    desc_suffix: Option<(String, Color32)>,
    device_id: Option<&'a str>,
    lead: Lead,
    /// The card's first line: no divider above.
    first: bool,
    enabled: bool,
    right_width: f32,
    /// A line under another (`.item.vd-sub`): no icon, 54px high.
    sub: bool,
    /// A "?" after the title (`.vd-info`): whether what it opens is open, and its name.
    info: Option<(bool, &'a str)>,
}

impl<'a> Item<'a> {
    fn new(lead: Lead, title: &'a str) -> Self {
        Item {
            title,
            title_font: font(14.0),
            title_badge: None,
            desc: None,
            desc_suffix: None,
            device_id: None,
            lead,
            first: false,
            enabled: true,
            right_width: 260.0,
            sub: false,
            info: None,
        }
    }

    fn sub(mut self) -> Self {
        self.sub = true;
        self
    }

    fn title_info(mut self, open: bool, name: &'a str) -> Self {
        self.info = Some((open, name));
        self
    }

    fn title_badge(mut self, text: &'a str, bg: Color32, fg: Color32) -> Self {
        self.title_badge = Some((text, bg, fg));
        self
    }

    fn desc(mut self, d: &'a str) -> Self {
        self.desc = Some((d, pal().text2));
        self
    }

    fn first(mut self, first: bool) -> Self {
        self.first = first;
        self
    }

    fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    fn right_width(mut self, w: f32) -> Self {
        self.right_width = w;
        self
    }

    /// Returns the interactive subtitle or title info button, when present.
    fn show(self, ui: &mut egui::Ui, right: impl FnOnce(&mut egui::Ui)) -> Option<egui::Response> {
        // padding 10 14 10 16, an 18px icon, 14px to the text.
        const LEFT: f32 = 16.0;
        const RIGHT: f32 = 14.0;
        const TEXT_X: f32 = 48.0;
        let c = pal();
        // The text gets what the controls leave (as wide as on the frame
        // before; `right_width` only until then).
        let id = ui.next_auto_id();
        let right_w = self.right_width;
        let used: f32 = ui.ctx().data(|d| d.get_temp(id.with("right"))).unwrap_or(right_w);
        let w = ui.available_width();
        let text_w = (w - TEXT_X - RIGHT - used - 14.0).max(160.0);
        let title_line = if self.title_font.family == FontFamily::Monospace { 18.9 } else { 20.3 };
        let title = set_text(ui, self.title, self.title_font, c.text, title_line, text_w);
        let title_w = title.size().x;
        let title_h = title.size().y;
        let desc = self.desc.map(|(d, col)| {
            let mut job = LayoutJob::default();
            job.wrap.max_width = text_w;
            let fmt = |col| TextFormat { font_id: font(12.0), color: col, line_height: Some(17.4), ..Default::default() };
            job.append(d, 0.0, fmt(col));
            if let Some((suf, sc)) = self.desc_suffix {
                job.append(&suf, 0.0, fmt(sc));
            }
            ui.painter().layout_job(job)
        });
        let id_label = self.device_id.map(|id| {
            let short = match (id.get(..4), id.get(id.len().saturating_sub(4)..)) {
                (Some(first), Some(last)) if id.len() > 8 => format!("{first}…{last}"),
                _ => id.to_owned(),
            };
            ui.painter().layout_no_wrap(format!("ID: {short}"), FontId::monospace(12.0), c.text2)
        });
        let text_h = title_h + if id_label.is_some() { 18.0 } else { desc.as_ref().map_or(0.0, |g| g.size().y) };
        let h = (text_h + 20.0).max(if self.sub { 54.0 } else { 60.0 });
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if !self.first {
            ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.sep));
        }
        set_row_hover(ui, rect, resp.id, self.enabled && ui.rect_contains_pointer(rect));
        let mut p = ui.painter().clone();
        if !self.enabled {
            p.multiply_opacity(0.45);
        }
        let lead_at = pos2(rect.left() + LEFT + 9.0, rect.center().y);
        match self.lead {
            _ if self.sub => {}
            Lead::Icon(ch) => glyph(&p, lead_at, ch, 17.0, w_accent_text()),
            Lead::Dot(col) => w_dot(&p, lead_at, col),
            Lead::Spin => spin(ui, lead_at, 8.0, 2.0, w_accent_text()),
            Lead::Pulse => set_pulse(&p, lead_at, 18.0, w_accent_text()),
        }
        let x = rect.left() + TEXT_X;
        let y = rect.center().y - text_h / 2.0;
        p.galley(pos2(x, y), title, c.text);
        if let Some((tag, bg, fg)) = self.title_badge {
            let g = p.layout_no_wrap(tag.to_string(), font(10.5), fg);
            let bw = g.size().x + 14.0;
            let bh = g.size().y + 2.0;
            let bx = x + title_w + 7.0;
            let by = y + (title_h - bh) / 2.0;
            p.rect_filled(Rect::from_min_size(pos2(bx, by), vec2(bw, bh)), bh / 2.0, bg);
            p.galley(pos2(bx + 7.0, by + 1.0), g, fg);
        }
        let id_response = id_label.map(|g| {
            let at = Rect::from_min_size(pos2(x, y + title_h), vec2(g.size().x + 21.0, 18.0));
            let r = ui.interact(at, resp.id.with("device-id"), Sense::click());
            let label = tr("复制完整设备 ID", "Copy full device ID");
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
            let color = if r.hovered() || r.has_focus() { w_accent_text() } else { c.text2 };
            p.galley_with_override_text_color(pos2(x, at.center().y - g.size().y / 2.0), g, color);
            glyph(&p, pos2(at.right() - 9.0, at.center().y), ic::COPY, 12.0, color);
            r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr(
                "点击复制完整设备 ID，用于批量部署授权",
                "Copy the full device ID to authorize this controller during deployment",
            ))
        });
        if let Some(g) = desc {
            p.galley(pos2(x, y + title_h), g, c.text2);
        }
        // A 17px ring with "?": brighter under the pointer or while open (.2s).
        let info = self.info.map(|(open, name)| {
            let at = Rect::from_min_size(pos2(x + title_w + 7.0, y + (title_line - 17.0) / 2.0), Vec2::splat(17.0));
            let r = ui.interact(at, resp.id.with("info"), Sense::click());
            r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, open, name));
            let k = w_anim(ui.ctx(), r.id.with("hot"), (open || r.hovered()) as u8 as f32, 0.2, W_CSS_EASE);
            p.rect_stroke(at, 8.5, Stroke::new(1.5, c.text3.lerp_to_gamma(c.text2, k)), StrokeKind::Inside);
            p.text(at.center(), Align2::CENTER_CENTER, "?", font(11.0), c.text2.lerp_to_gamma(c.text, k));
            r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name)
        });
        let right_rect = Rect::from_min_max(pos2(rect.right() - RIGHT - right_w, rect.top()), pos2(rect.right() - RIGHT, rect.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(right_rect).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !self.enabled {
                ui.visuals_mut().disabled_alpha = 0.45;
                ui.disable();
            }
            right(ui);
            let now = ui.min_rect().width();
            if (now - used).abs() > 0.5 {
                ui.ctx().data_mut(|d| d.insert_temp(id.with("right"), now));
                ui.ctx().request_repaint();
            }
        });
        // The scope moves the cursor to below what it holds, which sits in
        // the middle of the line (or is nothing): the next line starts below this one.
        ui.advance_cursor_after_rect(rect);
        id_response.or(info)
    }
}

/// A paragraph `indent` in from the left, wrapped to the rest of the width.
fn set_para(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32, line: f32, indent: f32) {
    let w = ui.available_width();
    let g = set_text(ui, text, font, color, line, w - indent);
    let (rect, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(rect.min + vec2(indent, 0.0), g, color);
}

/// A faint band under a line of a card (`.vd-help`): `body` in 13px, then
/// `dim` in the third text colour with a `hide` link at the end of its
/// line. Returns whether the link was clicked.
fn set_band(ui: &mut egui::Ui, body: &str, color: Color32, dim: &str, hide: &str) -> bool {
    let c = pal();
    let w = ui.available_width();
    let text_w = w - 48.0 - 16.0;
    let g = set_text(ui, body, font(13.0), color, 18.85, text_w);
    let d = (!dim.is_empty()).then(|| set_text(ui, dim, font(13.0), c.text3, 18.85, text_w - 80.0));
    let row_h = d.as_ref().map_or(0.0, |d| d.size().y).max(26.0);
    let gh = g.size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(w, 10.0 + gh + row_h + 12.0), Sense::hover());
    set_row_fill(ui, rect, 1.0);
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.sep));
    let x = rect.left() + 48.0;
    ui.painter().galley(pos2(x, rect.top() + 10.0), g, color);
    let row = Rect::from_min_size(pos2(x, rect.top() + 10.0 + gh), vec2(rect.right() - 16.0 - x, row_h));
    if let Some(d) = d {
        ui.painter().galley(pos2(x, row.bottom() - d.size().y), d, c.text3);
    }
    let mut hit = false;
    ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Max)), |ui| {
        hit = Btn::new(hide).look(Look::Link).height(26.0).show(ui).clicked();
    });
    ui.advance_cursor_after_rect(rect);
    hit
}

/// The line that adds one more (`.item.add`), its icon `indent` in: bold,
/// in the accent's text colour, its plus turning a quarter and growing on
/// hover (.5s spring). With a `note` (at the limit) it is grey, shows the
/// note on the right, and does nothing.
fn set_add_row(ui: &mut egui::Ui, label: &str, indent: f32, first: bool, note: Option<&str>) -> egui::Response {
    let on = note.is_none();
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), if on { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, label));
    let c = pal();
    if !first {
        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.sep));
    }
    let hot = on && r.hovered();
    set_row_hover(ui, rect, r.id, hot);
    let k = w_anim(ui.ctx(), r.id.with("plus"), hot as u8 as f32, 0.5, W_SPRING);
    let col = if on { w_accent_text() } else { c.text3 };
    let p = ui.painter();
    w_glyph(p, pos2(rect.left() + indent + 9.0, rect.center().y), ic::PLUS, 17.0 * (1.0 + 0.15 * k), col, k * std::f32::consts::FRAC_PI_2);
    p.text(pos2(rect.left() + indent + 32.0, rect.center().y), Align2::LEFT_CENTER, label, font(14.0), col);
    if let Some(n) = note {
        p.text(pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, n, font(12.0), c.text3);
    }
    if on { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
}

/// A row of the new-display form (`.vd-row`, padding 4 6): a 52px label,
/// 6px, then `add` (chips 4px apart).
fn set_vd_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let (r, _) = ui.allocate_exact_size(vec2(52.0, 28.0), Sense::hover());
        if !label.is_empty() {
            ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, font(12.0), pal().text2);
        }
        ui.add_space(2.0);
        add(ui);
    });
    ui.add_space(4.0);
}

/// A preset of the new-display form (`.vd-chip`): a 28px pill; chosen, the
/// primary fill. It shrinks while pressed and springs back.
fn set_chip(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let c = pal();
    let f = font(12.0);
    let g = ui.painter().layout_no_wrap(text.to_string(), f.clone(), Color32::PLACEHOLDER);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 28.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, text));
    let down = r.is_pointer_button_down_on();
    let ht = w_anim(ui.ctx(), r.id.with("hot"), r.hovered() as u8 as f32, 0.15, W_CSS_EASE);
    let press = w_anim(ui.ctx(), r.id.with("down"), down as u8 as f32, if down { 0.08 } else { 0.4 }, W_SPRING);
    let br = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.1 * press));
    let rad = br.height() / 2.0;
    let p = ui.painter();
    let text_col = if on {
        p.add(w_shadow(br, rad, WShadow::outer(0.0, 4.0, 12.0, -6.0, rgba(0x000000, 0.45))));
        p.add(w_fill(br, rad, c.btn_primary, c.btn_primary_lo));
        p.add(w_shadow(br, rad, WShadow::inset(0.0, 1.0, 0.0, 0.0, rgba(0xffffff, 0.3))));
        c.on_accent
    } else {
        p.rect(br, rad, c.fill.lerp_to_gamma(c.fill_hover, ht), Stroke::new(1.0, c.stroke), StrokeKind::Inside);
        c.text
    };
    let g = if press > 0.0 { p.layout_no_wrap(text.to_string(), FontId::new(f.size * (1.0 - 0.1 * press), f.family), text_col) } else { g };
    p.galley(br.center() - g.size() / 2.0, g, text_col);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A number of the new-display form (`input.field.vd-num`): 66×28, centred,
/// digits only.
fn set_num(ui: &mut egui::Ui, text: &mut String) {
    let edit = TextEdit::singleline(text).horizontal_align(Align::Center);
    set_field(ui, edit, vec2(66.0, 28.0), 4, font(12.0), true);
    text.retain(|c| c.is_ascii_digit());
}

/// A line of the side pane (`.nav`): an icon, the page's name, `count` in a
/// pill on the right. `on`: the page shown; the slider under it is drawn
/// by the pane (`chrome_nav_ind`).
fn nav(ui: &mut egui::Ui, c: char, text: &str, on: bool, count: Option<usize>) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, text));
    let ctx = ui.ctx().clone();
    let hot = r.hovered();
    // The slider is under the page shown: no hover light there.
    let bg = chrome_tween(&ctx, r.id.with("bg"), (hot && !on) as u8 as f32, 0.2, chrome_ease_demo);
    let icon_k = chrome_tween(&ctx, r.id.with("icon"), if hot { 1.1 } else { 1.0 }, 0.45, chrome_spring);
    let on_t = chrome_tween(&ctx, r.id.with("on"), on as u8 as f32, 0.2, chrome_ease);
    let press = chrome_press(&ctx, r.id, r.is_pointer_button_down_on());
    ui.with_visual_transform(chrome_scale_about(rect.center(), press), |ui| {
        let p = ui.painter();
        if bg > 0.0 {
            p.rect_filled(rect, 10.0, chrome_row_hover().gamma_multiply(bg));
        }
        let active_icon = if pal().tinted { pal().accent_text } else { pal().text };
        let icon_color = pal().text2.lerp_to_gamma(active_icon, on_t);
        let icon_at = pos2(rect.left() + 24.0, rect.center().y);
        if c == ic::DEVICES {
            chrome_icon_devices(p, icon_at, icon_k, icon_color);
        } else {
            glyph(p, icon_at, c, 16.0 * icon_k, icon_color);
        }
        let label_color = pal().text2.lerp_to_gamma(pal().text, on_t.max(bg * 0.7));
        p.text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, text, font(14.0), label_color);
        if let Some(n) = count {
            let g = p.layout_no_wrap(n.to_string(), font(11.5), Color32::PLACEHOLDER);
            let w = (g.size().x + 14.0).max(22.0);
            let pill = Rect::from_center_size(pos2(rect.right() - 12.0 - w / 2.0, rect.center().y), vec2(w, 20.0));
            let active_fg = if pal().tinted { pal().accent_text } else { pal().text };
            let (fill, color) = if on { (chrome_count_on(), active_fg) } else { (pal().fill, pal().text2) };
            p.rect_filled(pill, 10.0, fill);
            p.galley(pill.center() - g.size() / 2.0, g, color);
        }
    });
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One line of a popup menu (`.menu .it`): clickable across its width, lit
/// while the pointer is on it (red for `danger`). `sub`: dim text after the
/// title; `tick`: the choice in force.
fn menu_item_enabled(
    ui: &mut egui::Ui,
    icon: Option<char>,
    text: &str,
    sub: Option<&str>,
    tick: bool,
    danger: bool,
    enabled: bool,
) -> egui::Response {
    chrome_menu_motion(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, tick, text));
    let hot = enabled && ui.rect_contains_pointer(rect);
    let t = chrome_tween(ui.ctx(), r.id.with("hot"), hot as u8 as f32, 0.12, chrome_ease);
    let p = ui.painter();
    let c = pal();
    let (fill, lit) = if danger { (c.red, Color32::WHITE) } else { (c.fill_hover, c.text) };
    if t > 0.0 {
        p.rect_filled(rect, 9.0, fill.gamma_multiply(t));
    }
    let fade = if enabled { 1.0 } else { 0.4 };
    let base = if danger { c.danger } else { c.text };
    let text_color = base.lerp_to_gamma(lit, t).gamma_multiply(fade);
    let dim = (if danger { c.danger } else { c.text2 }).lerp_to_gamma(lit, t).gamma_multiply(fade);
    if let Some(ch) = icon {
        glyph(p, pos2(rect.left() + 17.5, rect.center().y), ch, 15.0, dim);
    }
    let g = p.layout_no_wrap(text.to_string(), font(13.5), text_color);
    let x = rect.left() + 35.0;
    let w = g.size().x;
    p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, text_color);
    if let Some(s) = sub {
        p.text(pos2(x + w + 4.0, rect.center().y), Align2::LEFT_CENTER, s, font(12.0), dim);
    }
    if tick {
        glyph(p, pos2(rect.right() - 17.5, rect.center().y), ic::CHECK, 13.0, text_color);
    }
    if enabled { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
}

fn menu_item(ui: &mut egui::Ui, icon: Option<char>, text: &str, sub: Option<&str>, tick: bool, danger: bool) -> egui::Response {
    menu_item_enabled(ui, icon, text, sub, tick, danger, true)
}

/// `.menu .sep`: a hairline, 5 points above and below.
fn menu_sep(ui: &mut egui::Ui) {
    chrome_menu_motion(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover());
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(rect.left() + 8.0, rect.top() + 5.0), pos2(rect.right() - 8.0, rect.top() + 6.0)),
        0.0,
        pal().sep,
    );
}

/// `.menu .mhead`: what the lines under it are about.
fn menu_head(ui: &mut egui::Ui, text: &str) {
    chrome_menu_motion(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.7), Sense::hover());
    ui.painter().text(pos2(rect.left() + 10.0, rect.top() + 5.0 + 8.3), Align2::LEFT_CENTER, text, font(11.5), pal().text3);
}

/// What every popup menu does once a frame, from its first line: the light
/// along its top edge, the wide part of the demo's `--sh-md` (the popup
/// shadow is the near part only: a wide blur breaks on a small tooltip),
/// and the demo's `pop` as it opens (from 90 % and 6 points up, out of its
/// top right corner; out of the bottom when it opened upwards), on the
/// spring-soft curve.
fn chrome_menu_motion(ui: &egui::Ui) {
    let ctx = ui.ctx();
    let layer = ui.layer_id();
    let key = Id::new(("chrome-menu", layer.id));
    let pass = ctx.cumulative_pass_nr();
    if ctx.data(|d| d.get_temp::<u64>(key)) == Some(pass) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(key, pass));
    let Some(st) = egui::AreaState::load(ctx, layer.id) else { return };
    let frame = if st.size.is_some() { st.rect() } else { ui.max_rect().expand(6.0) };
    ctx.layer_painter(layer).add(chrome_top_light(frame, 14.0, pal().btn_rim));
    let t = st.last_became_visible_at.map_or(1.0, |t0| ((ctx.input(|i| i.time) - t0) / 0.38) as f32);
    let p = chrome_spring_soft(t.clamp(0.0, 1.0));
    // Under every foreground layer, so under the menu.
    let shade = egui::LayerId::new(Order::Middle, Id::new(("chrome-menu-shade", layer.id)));
    let (rect, color) = if theme::light() {
        (frame.shrink(10.0).translate(vec2(0.0, 18.0)), rgba(0x282c36, 0.26))
    } else {
        (frame.shrink(8.0).translate(vec2(0.0, 18.0)), rgba(0x000000, 0.6))
    };
    ctx.layer_painter(shade).add(chrome_shadow(rect, 14.0, 92.0, color.gamma_multiply(p.clamp(0.0, 1.0))));
    if t >= 1.0 {
        ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
        ctx.set_transform_layer(shade, egui::emath::TSTransform::IDENTITY);
        return;
    }
    ctx.request_repaint();
    let up = ctx.input(|i| i.pointer.press_origin()).is_some_and(|o| frame.bottom() <= o.y + 1.0);
    let origin = if up { frame.right_bottom() } else { frame.right_top() };
    let s = 0.9 + 0.1 * p;
    let dy = if up { 6.0 } else { -6.0 } * (1.0 - p);
    let lift = egui::emath::TSTransform::new(origin.to_vec2() * (1.0 - s) + vec2(0.0, dy), s);
    ctx.set_transform_layer(layer, lift);
    ctx.set_transform_layer(shade, lift);
}

// ---- The window's shell: title bar, motion curves, small painting helpers ----

/// CSS `cubic-bezier(x1, y1, x2, y2)` at progress `t` (0..1); the result
/// may pass 1 for the springy curves.
fn chrome_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let bez = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s) * (1.0 - s) + 3.0 * b * s * s * (1.0 - s) + s * s * s;
    // Solve x(s) = t by Newton, then bisection where the slope is flat.
    let mut s = t;
    for _ in 0..8 {
        let x = bez(x1, x2, s) - t;
        let dx = 3.0 * x1 * (1.0 - s) * (1.0 - s) + 6.0 * (x2 - x1) * s * (1.0 - s) + 3.0 * (1.0 - x2) * s * s;
        if x.abs() < 1e-5 {
            return bez(y1, y2, s);
        }
        if dx.abs() < 1e-6 {
            break;
        }
        s = (s - x / dx).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    s = t;
    for _ in 0..24 {
        let x = bez(x1, x2, s);
        if (x - t).abs() < 1e-5 {
            break;
        }
        if x < t {
            lo = s;
        } else {
            hi = s;
        }
        s = 0.5 * (lo + hi);
    }
    bez(y1, y2, s)
}

/// CSS `ease`.
fn chrome_ease(t: f32) -> f32 {
    chrome_bezier(0.25, 0.1, 0.25, 1.0, t)
}
/// The demo's `--ease` and `--spring` (`desktop.css` `:root`).
fn chrome_ease_demo(t: f32) -> f32 {
    chrome_bezier(0.2, 0.8, 0.2, 1.0, t)
}
fn chrome_spring(t: f32) -> f32 {
    chrome_bezier(0.34, 1.56, 0.64, 1.0, t)
}
fn chrome_ease_out(t: f32) -> f32 {
    chrome_bezier(0.16, 1.0, 0.3, 1.0, t)
}
fn chrome_spring_soft(t: f32) -> f32 {
    chrome_bezier(0.25, 1.25, 0.4, 1.0, t)
}

/// A CSS transition: the value heads for `target` over `dur` seconds along
/// `ease`, from wherever it is when the target changes.
#[derive(Clone, Copy)]
struct ChromeTween {
    from: f32,
    to: f32,
    t0: f64,
    dur: f32,
    ease: fn(f32) -> f32,
}

impl ChromeTween {
    fn at(&self, now: f64) -> f32 {
        let p = ((now - self.t0) as f32 / self.dur.max(1e-3)).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * (self.ease)(p)
    }
}

fn chrome_tween(ctx: &egui::Context, id: Id, target: f32, dur: f32, ease: fn(f32) -> f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let old = ctx.data_mut(|d| d.get_temp::<ChromeTween>(id));
    let tw = match old {
        Some(tw) if tw.to == target => tw,
        Some(tw) => ChromeTween { from: tw.at(now), to: target, t0: now, dur, ease },
        None => ChromeTween { from: target, to: target, t0: now - dur as f64, dur, ease },
    };
    if old.is_none_or(|o| o.to != target) {
        ctx.data_mut(|d| d.insert_temp(id, tw));
    }
    if now < tw.t0 + tw.dur as f64 {
        ctx.request_repaint();
    }
    tw.at(now)
}

/// `:active { transform: scale(.97) }`: quick in, springing back out.
fn chrome_press(ctx: &egui::Context, id: Id, down: bool) -> f32 {
    chrome_tween(ctx, id.with("chrome-press"), if down { 0.97 } else { 1.0 }, if down { 0.1 } else { 0.4 }, chrome_spring)
}

/// Scales what is painted by `s` about `c`.
fn chrome_scale_about(c: Pos2, s: f32) -> egui::emath::TSTransform {
    egui::emath::TSTransform::new(c.to_vec2() * (1.0 - s), s)
}

/// The side pane's colours that `Pal` does not have.
fn chrome_row_hover() -> Color32 {
    if theme::light() { rgba(0xffffff, 0.5) } else { rgba(0xffffff, 0.035) }
}
fn chrome_count_on() -> Color32 {
    let c = pal();
    if c.tinted {
        c.av_tint
    } else if theme::light() {
        rgba(0x000000, 0.07)
    } else {
        rgba(0xffffff, 0.18)
    }
}
fn chrome_accent_text() -> Color32 {
    pal().accent_text
}
fn chrome_nav_shadow() -> Color32 {
    if theme::light() { pal().shadow } else { rgba(0x000000, 0.25) }
}

/// A blurred rounded rect, `blur` the width of its soft edge (CSS blur
/// radius × 2 looks alike). epaint's soft edge breaks into streaks at the
/// corners once it nears the rect's short side: past 60 % of it, the rect
/// grows and the edge narrows by as much, so the shadow reaches as far.
fn chrome_shadow(rect: Rect, radius: f32, blur: f32, color: Color32) -> egui::Shape {
    let side = rect.width().min(rect.height()).max(0.0);
    let grow = ((blur - 0.6 * side) / 3.2).max(0.0);
    egui::epaint::RectShape::filled(rect.expand(grow), radius + grow, color).with_blur_width(blur - 2.0 * grow).into()
}

/// `box-shadow: inset 0 1px 0 color`: a light along the top inner edge,
/// thinning out round the corners.
fn chrome_top_light(rect: Rect, radius: f32, color: Color32) -> egui::Shape {
    use egui::epaint::{CornerRadiusF32, PathShape, PathStroke, tessellator::path::rounded_rectangle};
    let mut points = Vec::new();
    let r = rect.shrink(0.5);
    let rad = (radius - 0.5).max(0.0);
    rounded_rectangle(&mut points, r, CornerRadiusF32::same(rad));
    let points: Vec<Pos2> = points.into_iter().filter(|q| q.y <= r.top() + rad + 0.01).collect();
    let stroke = PathStroke::new_uv(1.0, move |_, q| {
        let k = if rad <= 0.0 { 1.0 } else { ((r.top() + rad - q.y) / rad).clamp(0.0, 1.0) };
        color.gamma_multiply(k * k)
    });
    egui::Shape::Path(PathShape { points, closed: false, fill: Color32::TRANSPARENT, stroke })
}

/// The demo's `devices` icon (a screen and a phone), 16 points × `k`,
/// centred on `at`: the icon font has no such glyph.
fn chrome_icon_devices(p: &egui::Painter, at: Pos2, k: f32, color: Color32) {
    let q = |x: f32, y: f32| at + vec2((x - 8.0) * k, (y - 8.0) * k);
    let stroke = Stroke::new(1.6 * k, color);
    p.rect_stroke(Rect::from_min_max(q(1.5, 3.0), q(10.5, 9.5)), 1.0 * k, stroke, StrokeKind::Middle);
    p.line_segment([q(4.0, 11.5) - vec2(0.8 * k, 0.0), q(8.0, 11.5) + vec2(0.8 * k, 0.0)], stroke);
    p.rect_stroke(Rect::from_min_max(q(10.0, 6.5), q(14.5, 13.5)), 0.8 * k, stroke, StrokeKind::Middle);
}

/// A status dot (`.pdot`), 7 points, with `box-shadow: 0 0 6px` in its
/// colour: a soft ring fading out over 6 points.
fn chrome_dot(p: &egui::Painter, at: Pos2, color: Color32, glow: bool) {
    if glow {
        let rings = [(3.5, 0.42), (5.0, 0.22), (6.5, 0.09), (8.0, 0.03), (9.5, 0.0)];
        let n = 32;
        let mut mesh = egui::Mesh::default();
        for (k, (r, a)) in rings.iter().enumerate() {
            for i in 0..n {
                let ang = i as f32 / n as f32 * std::f32::consts::TAU;
                mesh.colored_vertex(at + vec2(ang.cos(), ang.sin()) * *r, color.gamma_multiply(*a));
            }
            if k > 0 {
                let (b0, b1) = ((k as u32 - 1) * n, k as u32 * n);
                for i in 0..n {
                    let j = (i + 1) % n;
                    mesh.add_triangle(b0 + i, b0 + j, b1 + i);
                    mesh.add_triangle(b0 + j, b1 + j, b1 + i);
                }
            }
        }
        p.add(mesh);
    }
    p.circle_filled(at, 3.5, color);
}

/// The slider under the side pane's page shown (`.nav-ind`): when the page
/// changes it runs to the new line, stretching on the way (`placeNavInd`).
fn chrome_nav_ind(ui: &egui::Ui, slot: egui::layers::ShapeIdx, on: Rect) {
    #[derive(Clone, Copy)]
    struct Ind {
        at: f32,
        from: f32,
        t0: f64,
    }
    let ctx = ui.ctx();
    let id = Id::new("chrome-nav-ind");
    let now = ctx.input(|i| i.time);
    let mut st = ctx.data_mut(|d| d.get_temp::<Ind>(id)).unwrap_or(Ind { at: f32::NAN, from: on.top(), t0: f64::NEG_INFINITY });
    if st.at != on.top() {
        st = if st.at.is_nan() { Ind { at: on.top(), ..st } } else { Ind { at: on.top(), from: st.at, t0: now } };
        ctx.data_mut(|d| d.insert_temp(id, st));
    }
    let t = ((now - st.t0) / 0.56) as f32;
    let (y, sx, sy) = if t >= 1.0 {
        (on.top(), 1.0, 1.0)
    } else {
        ctx.request_repaint();
        // The easing runs over the whole animation; the key frames are
        // linear between them, and the overshoot runs past the last one.
        let p = chrome_bezier(0.3, 1.2, 0.45, 1.0, t);
        let mid = st.from + (on.top() - st.from) * 0.62;
        let lerp = |a: f32, b: f32, k: f32| a + (b - a) * k;
        if p <= 0.45 {
            let k = p / 0.45;
            (lerp(st.from, mid, k), lerp(1.0, 0.97, k), lerp(1.0, 1.22, k))
        } else {
            let k = (p - 0.45) / 0.55;
            (lerp(mid, on.top(), k), lerp(0.97, 1.0, k), lerp(1.22, 1.0, k))
        }
    };
    let rect = Rect::from_center_size(pos2(on.center().x, y + on.height() / 2.0), vec2(on.width() * sx, on.height() * sy));
    let c = pal();
    let shadow = chrome_shadow(rect.shrink(4.0).translate(vec2(0.0, 4.0)), 6.0, 28.0, chrome_nav_shadow());
    let fill = egui::Shape::rect_filled(rect, 10.0, c.nav_ind);
    let mut shapes = vec![shadow, fill, chrome_top_light(rect, 10.0, c.btn_rim)];
    if c.tinted {
        let bar = Rect::from_center_size(pos2(rect.left() + 4.5, rect.center().y), vec2(3.0, 18.0));
        shapes.push(chrome_shadow(bar, 1.5, 8.0, c.accent_glow));
        shapes.push(egui::Shape::rect_filled(bar, 1.5, c.accent));
    }
    ui.painter().set(slot, egui::Shape::Vec(shapes));
}

/// The page's scroll bar (`.sbar-track`): a thin thumb at the right edge,
/// shown while the page scrolls and gone 1.5 s after, wider and lit under
/// the pointer. Drag the thumb, or press the track to glide there. `kick`:
/// show it now (a new page).
fn chrome_scrollbar(ui: &mut egui::Ui, out: &egui::scroll_area::ScrollAreaOutput<()>, kick: bool) {
    #[derive(Clone, Copy)]
    struct Bar {
        kicked: Option<f64>,
        offset: f32,
        drag: Option<(f32, f32)>,
        glide: Option<(f32, f32, f64)>,
    }
    let ctx = ui.ctx().clone();
    let id = out.id.with("chrome-bar");
    let now = ctx.input(|i| i.time);
    let offset = out.state.offset.y;
    let mut bar = ctx.data_mut(|d| d.get_temp::<Bar>(id)).unwrap_or(Bar { kicked: None, offset, drag: None, glide: None });
    let view = out.inner_rect;
    let max = (out.content_size.y - view.height()).max(0.0);
    let visible = out.content_size.y > view.height() + 1.0;
    let wheel = ui.rect_contains_pointer(view) && ctx.input(|i| i.smooth_scroll_delta.y != 0.0);
    if kick || wheel || (offset - bar.offset).abs() > 0.5 {
        bar.kicked = Some(now);
    }
    bar.offset = offset;
    let track = Rect::from_min_max(pos2(view.right() - 15.0, view.top() + 8.0), pos2(view.right() - 3.0, view.bottom() - 8.0));
    let h = (view.height() / out.content_size.y.max(1.0) * track.height()).max(28.0);
    let y = if max > 0.0 { offset / max * (track.height() - h) } else { 0.0 };
    let mut lit = false;
    if visible {
        let r = ui.interact(track, id, Sense::click_and_drag());
        let r = if bar.drag.is_some() { r.on_hover_cursor(egui::CursorIcon::Grabbing) } else { r };
        lit = r.hovered() || bar.drag.is_some();
        let thumb = Rect::from_min_max(pos2(track.left(), track.top() + y), pos2(track.right(), track.top() + y + h));
        if let Some(at) = ctx.input(|i| i.pointer.press_origin()).filter(|_| r.hovered() && ctx.input(|i| i.pointer.primary_pressed())) {
            if thumb.contains(at) {
                bar.drag = Some((at.y, offset));
                bar.glide = None;
            } else {
                let to = ((at.y - track.top()) / track.height()).clamp(0.0, 1.0) * max;
                bar.glide = Some((offset, to, now));
            }
            bar.kicked = Some(now);
        }
    }
    if !ctx.input(|i| i.pointer.primary_down()) {
        bar.drag = None;
    }
    let mut set = None;
    if let (Some((y0, o0)), Some(at)) = (bar.drag, ctx.input(|i| i.pointer.interact_pos())) {
        set = Some(o0 + (at.y - y0) * max / (track.height() - h).max(1.0));
    }
    if let Some((from, to, t0)) = bar.glide {
        let k = ((now - t0) / 0.4) as f32;
        if k >= 1.0 {
            set = Some(to);
            bar.glide = None;
        } else {
            set = Some(from + (to - from) * chrome_ease(k));
        }
    }
    if let Some(y) = set
        && let Some(mut st) = egui::scroll_area::State::load(&ctx, out.id)
    {
        st.offset.y = y.clamp(0.0, max);
        st.store(&ctx, out.id);
        ctx.request_repaint();
    }
    let idle = bar.kicked.is_some_and(|k| now - k > 1.5) && bar.drag.is_none();
    if let Some(k) = bar.kicked.filter(|_| !idle) {
        ctx.request_repaint_after(Duration::from_secs_f64((1.5 - (now - k)).max(0.0) + 0.01));
    }
    ctx.data_mut(|d| d.insert_temp(id, bar));
    let op = chrome_tween(&ctx, id.with("op"), (visible && (!idle || lit)) as u8 as f32, 0.3, chrome_ease);
    let bg = chrome_tween(&ctx, id.with("bg"), lit as u8 as f32, 0.2, chrome_ease);
    let w = chrome_tween(&ctx, id.with("w"), if lit { 6.0 } else { 4.0 }, 0.2, chrome_spring);
    let tone = chrome_tween(&ctx, id.with("tone"), lit as u8 as f32, 0.2, chrome_ease);
    if op > 0.0 && visible {
        let p = ui.painter();
        if bg > 0.0 {
            p.rect_filled(track, 6.0, pal().fill.gamma_multiply(bg * op));
        }
        let thumb = Rect::from_min_max(pos2(track.right() - 3.0 - w, track.top() + y), pos2(track.right() - 3.0, track.top() + y + h));
        p.rect_filled(thumb, w / 2.0, pal().text3.lerp_to_gamma(pal().text2, tone).gamma_multiply(op));
    }
}

/// A toast's icon and its colour, tuned for both the light and dark capsules.
fn chrome_toast_tone(t: Tone) -> (char, Color32) {
    if theme::light() {
        match t {
            Tone::Ok => (ic::OK, hex(0x24a148)),
            Tone::Info => (ic::INFO, hex(0x0066d6)),
            Tone::Warn => (ic::WARN, hex(0xd97706)),
            Tone::Err => (ic::ERR, hex(0xe0352b)),
        }
    } else {
        match t {
            Tone::Ok => (ic::OK, hex(0x30d158)),
            Tone::Info => (ic::INFO, hex(0x6cb6ff)),
            Tone::Warn => (ic::WARN, hex(0xffb340)),
            Tone::Err => (ic::ERR, hex(0xff6961)),
        }
    }
}

/// A toast's close button, 24 round, bare at rest and softly lit on hover.
fn chrome_toast_close(ui: &mut egui::Ui) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tr("关闭", "Close")));
    let ctx = ui.ctx().clone();
    let hot = chrome_tween(&ctx, r.id.with("bg"), r.hovered() as u8 as f32, 0.2, chrome_ease_demo);
    let press = chrome_press_btn(&ctx, r.id, r.is_pointer_button_down_on());
    let (hover_bg, fg_idle, fg_hot) = if theme::light() {
        (rgba(0x000000, 0.07), rgba(0x1d1d1f, 0.45), hex(0x1d1d1f))
    } else {
        (rgba(0xffffff, 0.12), rgba(0xffffff, 0.55), Color32::WHITE)
    };
    ui.with_visual_transform(chrome_scale_about(rect.center(), press), |ui| {
        let p = ui.painter();
        if hot > 0.0 {
            p.rect_filled(rect, 12.0, hover_bg.gamma_multiply(hot));
        }
        chrome_icon_close(p, rect.center(), 12.0, fg_idle.lerp_to_gamma(fg_hot, hot));
    });
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The demo's `close` icon, `size` points square.
fn chrome_icon_close(p: &egui::Painter, at: Pos2, size: f32, color: Color32) {
    let k = size / 16.0;
    let q = |x: f32, y: f32| at + vec2((x - 8.0) * k, (y - 8.0) * k);
    let stroke = Stroke::new(1.6 * k, color);
    // Round caps: each end half the stroke further.
    let d = vec2(0.8, 0.8) * k * std::f32::consts::FRAC_1_SQRT_2;
    p.line_segment([q(3.5, 3.5) - d, q(12.5, 12.5) + d], stroke);
    p.line_segment([q(12.5, 3.5) + vec2(d.x, -d.y), q(3.5, 12.5) - vec2(d.x, -d.y)], stroke);
}

/// `button:active { transform: scale(.93) }`.
fn chrome_press_btn(ctx: &egui::Context, id: Id, down: bool) -> f32 {
    chrome_tween(ctx, id.with("chrome-press"), if down { 0.93 } else { 1.0 }, if down { 0.1 } else { 0.45 }, chrome_spring)
}

/// A card at the foot of the side pane (`.relays`): its title with 管理
/// sliding in while the pointer is on it, then a line per item (a dot, its
/// name, how it is).
fn chrome_side_card(ui: &mut egui::Ui, title: &str, lines: &[(Color32, bool, String, String)], name: &str) -> egui::Response {
    let h = 10.0 + 17.4 + 4.0 + 22.0 * lines.len() as f32 + 8.0;
    let (card, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let ctx = ui.ctx().clone();
    let hot = r.hovered();
    let bg = chrome_tween(&ctx, r.id.with("bg"), hot as u8 as f32, 0.2, chrome_ease);
    let go_a = chrome_tween(&ctx, r.id.with("go-a"), hot as u8 as f32, 0.2, chrome_ease);
    let go_x = chrome_tween(&ctx, r.id.with("go-x"), if hot { 0.0 } else { -4.0 }, 0.3, chrome_spring);
    let press = chrome_press(&ctx, r.id, r.is_pointer_button_down_on());
    ui.with_visual_transform(chrome_scale_about(card.center(), press), |ui| {
        let p = ui.painter();
        p.rect(card, 14.0, pal().card.lerp_to_gamma(pal().fill_hover, bg), Stroke::new(1.0, pal().stroke), StrokeKind::Inside);
        p.add(chrome_top_light(card, 14.0, pal().btn_rim));
        let (x0, x1) = (card.left() + 10.0, card.right() - 10.0);
        let hy = card.top() + 10.0 + 8.7;
        p.text(pos2(x0, hy), Align2::LEFT_CENTER, title, font(12.0), pal().text2);
        if go_a > 0.0 {
            p.text(pos2(x1 + go_x, hy), Align2::RIGHT_CENTER, tr("管理", "Manage"), font(11.0), chrome_accent_text().gamma_multiply(go_a));
        }
        for (i, (dot, glow, left, right)) in lines.iter().enumerate() {
            let cy = card.top() + 10.0 + 17.4 + 4.0 + 22.0 * i as f32 + 11.0;
            chrome_dot(p, pos2(x0 + 3.5, cy), *dot, *glow);
            let rg = p.layout_no_wrap(right.clone(), font(12.0), pal().text2);
            let rw = rg.size().x;
            p.galley(pos2(x1 - rw, cy - rg.size().y / 2.0), rg, pal().text2);
            let lg = one_line(ui, left, font(12.0), pal().text, x1 - rw - 8.0 - (x0 + 15.0));
            p.galley(pos2(x0 + 15.0, cy - lg.size().y / 2.0), lg, pal().text);
        }
    });
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A convex polygon filled with a colour that varies with the position
/// (a gradient), its edge anti-aliased like egui's own fills.
fn chrome_fill_convex(p: &egui::Painter, points: &[Pos2], color_at: impl Fn(Pos2) -> Color32) {
    let n = points.len();
    if n < 3 {
        return;
    }
    let area: f32 = (0..n).map(|i| points[i].x * points[(i + 1) % n].y - points[(i + 1) % n].x * points[i].y).sum();
    let out = if area > 0.0 { -1.0 } else { 1.0 };
    let feather = 1.0 / p.ctx().pixels_per_point();
    let mut mesh = egui::Mesh::default();
    for i in 0..n {
        let prev = points[(i + n - 1) % n];
        let cur = points[i];
        let next = points[(i + 1) % n];
        let edge_n = |a: Pos2, b: Pos2| {
            let d = (b - a).normalized();
            vec2(d.y, -d.x) * out
        };
        let n0 = edge_n(prev, cur);
        let n1 = edge_n(cur, next);
        let mut nm = (n0 + n1).normalized();
        let cos = nm.dot(n1).max(0.3);
        nm /= cos;
        let c = color_at(cur);
        mesh.colored_vertex(cur - nm * 0.5 * feather, c);
        mesh.colored_vertex(cur + nm * 0.5 * feather, Color32::TRANSPARENT);
    }
    for i in 1..n as u32 - 1 {
        mesh.add_triangle(0, 2 * i, 2 * (i + 1));
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * j);
        mesh.add_triangle(2 * j, 2 * i + 1, 2 * j + 1);
    }
    p.add(mesh);
}

/// The app's icon (`appIconSvg` in the demo), 16 points square at `at`.
fn chrome_app_icon(p: &egui::Painter, at: Pos2) {
    use egui::epaint::{CornerRadiusF32, tessellator::path::rounded_rectangle};
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at + vec2(x, y), vec2(w, h));
    let mut pts = Vec::new();
    let back = r(5.0, 1.0, 10.0, 8.5);
    rounded_rectangle(&mut pts, back, CornerRadiusF32::same(1.6));
    let (ba, bb) = (hex(0xb5d2f2), hex(0x7da6d8));
    chrome_fill_convex(p, &pts, |q| {
        let t = (((q.x - back.left()) / back.width() + (q.y - back.top()) / back.height()) / 2.0).clamp(0.0, 1.0);
        ba.lerp_to_gamma(bb, t)
    });
    p.rect_filled(r(6.0, 3.5, 8.0, 4.8), 0.7, Color32::from_white_alpha(97));

    let body = r(0.5, 5.0, 11.5, 10.0);
    pts.clear();
    rounded_rectangle(&mut pts, body, CornerRadiusF32::same(1.8));
    let (a, b) = (hex(0x4c76ad), hex(0x2e5180));
    chrome_fill_convex(p, &pts, |q| {
        let t = (((q.x - body.left()) / body.width() + (q.y - body.top()) / body.height()) / 2.0).clamp(0.0, 1.0);
        a.lerp_to_gamma(b, t)
    });
    p.rect_filled(r(2.0, 6.1, 2.2, 1.0), 0.5, hex(0x9ec8f7));
    p.rect_filled(r(1.7, 8.0, 9.1, 5.8), 0.8, hex(0x1f375b).gamma_multiply(0.78));

    // The pixel pointer: outline, white fill, and cool shade pixel.
    for (x, y, w) in [
        (10, 8, 1), (10, 9, 2), (10, 10, 1), (12, 10, 1), (10, 11, 1), (13, 11, 1), (10, 12, 1), (15, 12, 1),
        (10, 13, 1), (12, 13, 1), (14, 13, 2), (10, 14, 2), (13, 14, 1), (15, 14, 1), (14, 15, 2),
    ] {
        p.rect_filled(r(x as f32, y as f32, w as f32, 1.0), 0.0, hex(0x1a2f4e));
    }
    for (x, y, w) in [(11, 10, 1), (11, 11, 2), (11, 12, 2), (11, 13, 1), (13, 13, 1), (14, 14, 1)] {
        p.rect_filled(r(x as f32, y as f32, w as f32, 1.0), 0.0, Color32::WHITE);
    }
    p.rect_filled(r(13.0, 12.0, 2.0, 1.0), 0.0, hex(0xc6def8));
}

/// The title bar (`#win .titlebar`): the app's icon and name on the left,
/// the caption buttons on the right. It is the window's own surface; the
/// host makes it drag the window and hands it the buttons' pointer state.
fn chrome_titlebar(ui: &mut egui::Ui) {
    let bar = ui.max_rect();
    // macOS: the window's own traffic lights are on the left; the bar moves
    // the window, a double click zooms it.
    #[cfg(target_os = "macos")]
    {
        let r = ui.interact(bar, Id::new("chrome-drag"), Sense::click_and_drag());
        if r.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if r.double_clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!host::maximized()));
        }
        let p = ui.painter();
        chrome_app_icon(p, pos2(bar.left() + 84.0, bar.center().y - 8.0));
        p.text(
            pos2(bar.left() + 109.0, bar.center().y),
            Align2::LEFT_CENTER,
            "Remote Control",
            FontId::new(12.0, FontFamily::Name(CHROME_LATIN.into())),
            pal().text2,
        );
        return;
    }
    #[allow(unreachable_code)]
    let p = ui.painter();
    chrome_app_icon(p, pos2(bar.left() + 14.0, bar.center().y - 8.0));
    p.text(
        pos2(bar.left() + 39.0, bar.center().y),
        Align2::LEFT_CENTER,
        "Remote Control",
        FontId::new(12.0, FontFamily::Name(CHROME_LATIN.into())),
        pal().text2,
    );
    let hot = host::caption_hot();
    let maxed = host::maximized();
    for (i, b) in [host::CaptionBtn::Close, host::CaptionBtn::Max, host::CaptionBtn::Min].into_iter().enumerate() {
        let rect = Rect::from_min_max(
            pos2(bar.right() - host::CAPTION_BTN_W * (i + 1) as f32, bar.top()),
            pos2(bar.right() - host::CAPTION_BTN_W * i as f32, bar.bottom()),
        );
        let t = ui.ctx().animate_bool_with_time_and_easing(Id::new(("chrome-cap", i)), hot == Some(b), 0.12, chrome_ease);
        let close = b == host::CaptionBtn::Close;
        let (fill, on) = if close { (hex(0xc42b1c), Color32::WHITE) } else { (pal().fill, pal().text) };
        if t > 0.0 {
            p.rect_filled(rect, 0.0, fill.gamma_multiply(t));
        }
        let color = pal().text2.lerp_to_gamma(on, t);
        // Windows 11 caption glyphs (~10pt wide, 1.1pt stroke) matching the viewer toolbar.
        let c = rect.center();
        let s = 4.8;
        let stroke = Stroke::new(1.1, color);
        match b {
            host::CaptionBtn::Min => {
                p.line_segment([c - vec2(s, 0.0), c + vec2(s, 0.0)], stroke);
            }
            host::CaptionBtn::Max if maxed => {
                // Overlapping double-square restore icon: 8x8 front square + 2pt offset back L.
                let o = 2.0;
                let front = Rect::from_min_max(c + vec2(-s, -s + o), c + vec2(s - o, s));
                p.rect_stroke(front, 1.0, stroke, StrokeKind::Middle);
                p.add(egui::Shape::line(
                    vec![
                        c + vec2(-s + o, -s + o),
                        c + vec2(-s + o, -s),
                        c + vec2(s, -s),
                        c + vec2(s, s - o),
                        c + vec2(s - o, s - o),
                    ],
                    stroke,
                ));
            }
            host::CaptionBtn::Max => {
                let sq = Rect::from_center_size(c, vec2(s * 2.0, s * 2.0));
                p.rect_stroke(sq, 1.2, stroke, StrokeKind::Middle);
            }
            host::CaptionBtn::Close => {
                p.line_segment([c + vec2(-s, -s), c + vec2(s, s)], stroke);
                p.line_segment([c + vec2(s, -s), c + vec2(-s, s)], stroke);
            }
        }
    }
}

fn ago(s: u64) -> String {
    if is_en() {
        match s {
            0..60 => "just now".into(),
            60..3600 => format!("{} min ago", s / 60),
            _ => format!("{} hr ago", s / 3600),
        }
    } else {
        match s {
            0..60 => "刚才".into(),
            60..3600 => format!("{} 分钟前", s / 60),
            _ => format!("{} 小时前", s / 3600),
        }
    }
}

/// The line under a device's name: its colour, and whether something is
/// going on (a spinner before it).
fn sub_line(d: &Dev, session: Option<SessionInfo>) -> (String, Color32, bool) {
    if d.ask == Ask::In {
        return (
            tr(
                "请求添加为信任设备，同意后双方可随时连接",
                "Requests to connect as a trusted device. Agree so both sides can connect anytime",
            )
            .into(),
            pal().amber_text,
            false,
        );
    }
    match session {
        Some(SessionInfo { state: SessionState::Connecting, .. }) => return (tr("正在连接…", "Connecting…").into(), pal().text3, true),
        Some(SessionInfo { state: SessionState::Waiting, since }) => {
            let left = 30u64.saturating_sub(since.elapsed().as_secs());
            let s = if is_en() {
                if left > 0 {
                    format!("Waiting for approval · {left}s")
                } else {
                    "Waiting for approval".into()
                }
            } else if left > 0 {
                format!("等待对方确认 · {left} 秒")
            } else {
                "等待对方确认".into()
            };
            return (s, pal().text3, true);
        }
        Some(SessionInfo { state: SessionState::Connected, .. }) => return (tr("控制中", "Controlling").into(), pal().green, false),
        Some(SessionInfo { state: SessionState::Paused, .. }) => {
            return (tr("控制中 · 画面暂停", "Controlling · Video paused").into(), pal().amber_text, false);
        }
        None => {}
    }
    if d.ask == Ask::Out {
        return (tr("等待对方确认", "Waiting for acceptance").into(), pal().text3, true);
    }
    let via = match d.met.as_str() {
        _ if d.listed => "",
        "code" => tr(" · 连接码", " · Code"),
        "lan" => tr(" · 局域网", " · LAN"),
        _ => "",
    };
    let (s, color, busy) = match d.status {
        Status::Online { rtt_ms, path } => {
            let way = match path {
                PathKind::Direct => tr(" · 直连", " · Direct"),
                PathKind::Relay => tr(" · 经自建中转", " · Private Relay"),
                PathKind::Public => tr(" · 正在尝试直连", " · Finding Direct"),
                PathKind::None => "",
            };
            let ver = if d.version.is_empty() {
                String::new()
            } else {
                format!(" · v{}", d.version)
            };
            // This is the lobby's device connection, not the viewer's media link.
            // A missing selected path or zero sample means no RTT is available yet.
            let online = tr("在线", "Online");
            let link = tr("设备连接", "Device link");
            let label = if matches!(path, PathKind::None) {
                format!("{online} · {}{ver}", tr("设备连接路径待确认", "Device link: path pending"))
            } else if !rtt_ms.is_finite() || rtt_ms <= 0.0 {
                format!("{online} · {}{way}{ver}", tr("设备连接延迟待测", "Device link: latency pending"))
            } else if rtt_ms < 1.0 {
                format!("{online} · {link} <1 ms{way}{ver}")
            } else {
                format!("{online} · {link} {rtt_ms:.0} ms{way}{ver}")
            };
            (label, pal().text3, false)
        }
        Status::Checking => (tr("正在连接…", "Connecting…").into(), pal().text3, true),
        Status::Offline => (tr("离线", "Offline").into(), pal().text3, false),
        Status::Unreachable => (tr("无法连接", "Unable to connect").into(), pal().amber_text, false),
        Status::Refused(r) => (meet::refusal_text(r).into(), pal().amber_text, false),
    };
    (format!("{s}{via}"), color, busy)
}

// ---- The devices page's drawing helpers: the demo's cards (`lobby7.css` `.group.devs`) ----

/// The demo's `cubic-bezier(x1, y1, x2, y2)` at `t`.
fn dev_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let at = |a: f32, b: f32, u: f32| 3.0 * (1.0 - u) * (1.0 - u) * u * a + 3.0 * (1.0 - u) * u * u * b + u * u * u;
    // x(u) only grows (x1 and x2 lie in 0..1): halving finds u.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..22 {
        let mid = 0.5 * (lo + hi);
        if at(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(y1, y2, 0.5 * (lo + hi))
}

/// `--ease`.
fn dev_ease(t: f32) -> f32 {
    dev_bezier(0.2, 0.8, 0.2, 1.0, t)
}

/// `--ease-out`.
fn dev_ease_out(t: f32) -> f32 {
    dev_bezier(0.16, 1.0, 0.3, 1.0, t)
}

/// `--spring`: past the end, then back.
fn dev_spring(t: f32) -> f32 {
    dev_bezier(0.34, 1.56, 0.64, 1.0, t)
}

/// `--spring-soft`.
fn dev_spring_soft(t: f32) -> f32 {
    dev_bezier(0.25, 1.25, 0.4, 1.0, t)
}

/// CSS `ease`, what a transition without a timing function uses.
fn dev_css_ease(t: f32) -> f32 {
    dev_bezier(0.25, 0.1, 0.25, 1.0, t)
}

/// CSS `ease-in-out`.
fn dev_ease_in_out(t: f32) -> f32 {
    dev_bezier(0.42, 0.0, 0.58, 1.0, t)
}

#[derive(Clone, Copy)]
struct DevTween {
    from: f32,
    to: f32,
    t0: f64,
    dur: f32,
}

/// A CSS transition of one value: when `target` changes it runs from where
/// it is to `target` in `dur` seconds along `ease`; turning back before the
/// end takes only as long as it had gone (CSS's reversing rule).
fn dev_tween(ctx: &egui::Context, id: Id, target: f32, dur: f32, ease: fn(f32) -> f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let at = |tw: &DevTween| {
        if tw.dur <= 0.0 {
            return tw.to;
        }
        let p = ((now - tw.t0) as f32 / tw.dur).clamp(0.0, 1.0);
        tw.from + (tw.to - tw.from) * ease(p)
    };
    let mut tw = match ctx.data(|d| d.get_temp::<DevTween>(id)) {
        Some(tw) => tw,
        None => {
            let tw = DevTween { from: target, to: target, t0: now, dur: 0.0 };
            ctx.data_mut(|d| d.insert_temp(id, tw));
            tw
        }
    };
    if tw.to != target {
        let cur = at(&tw);
        let span = (tw.to - tw.from).abs();
        let mut dur = dur;
        if span > 1e-6 && (target - tw.from).abs() < 1e-6 {
            dur *= ((cur - target).abs() / span).clamp(0.0, 1.0);
        }
        tw = DevTween { from: cur, to: target, t0: now, dur };
        ctx.data_mut(|d| d.insert_temp(id, tw));
    }
    if now - tw.t0 < tw.dur as f64 {
        ctx.request_repaint();
    }
    at(&tw)
}

/// How far (0 to 1, linear) an animation that plays when something appears
/// has got: `dur` seconds from the first frame `on` held; 0 while it does not.
fn dev_enter(ctx: &egui::Context, id: Id, on: bool, dur: f32) -> f32 {
    if !on {
        ctx.data_mut(|d| d.remove::<f64>(id));
        return 0.0;
    }
    let now = ctx.input(|i| i.time);
    let t0 = ctx.data_mut(|d| *d.get_temp_mut_or(id, now));
    let p = ((now - t0) as f32 / dur).clamp(0.0, 1.0);
    if p < 1.0 {
        ctx.request_repaint();
    }
    p
}

/// Where the shapes painted from now on start, for [`dev_transform_since`].
fn dev_mark(ui: &egui::Ui) -> egui::layers::ShapeIdx {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| g.entry(layer).next_idx())
}

/// Moves and scales what was painted since `start` (CSS `transform`), its
/// clip with it when `clip` (an `overflow: hidden` box that moves too).
fn dev_transform_since(ui: &egui::Ui, start: egui::layers::ShapeIdx, t: egui::emath::TSTransform, clip: bool) {
    if t == egui::emath::TSTransform::IDENTITY {
        return;
    }
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        if clip {
            list.transform_range(start, end, t);
        } else {
            let outer = ui.clip_rect();
            for i in start.0..end.0 {
                list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                    s.shape.transform(t);
                    if s.clip_rect != outer {
                        s.clip_rect = (t * s.clip_rect).intersect(outer);
                    }
                });
            }
        }
    });
}

/// Scales by `s` about `c`.
fn dev_scale_about(c: Pos2, s: f32) -> egui::emath::TSTransform {
    egui::emath::TSTransform::new(c.to_vec2() * (1.0 - s), s)
}

/// `a` over `b`, both premultiplied (CSS's layered backgrounds).
fn dev_over(a: Color32, b: Color32) -> Color32 {
    let k = 1.0 - a.a() as f32 / 255.0;
    let mix = |x: u8, y: u8| (x as f32 + y as f32 * k).round().min(255.0) as u8;
    Color32::from_rgba_premultiplied(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

/// CSS `filter: brightness(k)`: on the straight colour, so white stays white.
fn dev_bright(c: Color32, k: f32) -> Color32 {
    if k == 1.0 || c.a() == 0 {
        return c;
    }
    let a = c.a() as f32;
    let f = |v: u8| ((v as f32 / a * k).min(1.0) * a).round() as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

/// `linear-gradient(deg, stops…)` over `rect` at `q`, CSS angles (0deg up,
/// clockwise) and gradient line.
fn dev_linear(rect: Rect, deg: f32, stops: &[(f32, Color32)], q: Pos2) -> Color32 {
    let a = deg.to_radians();
    let dir = vec2(a.sin(), -a.cos());
    let len = (rect.width() * dir.x.abs() + rect.height() * dir.y.abs()).max(1.0);
    let t = ((q - rect.center()).dot(dir) / len + 0.5).clamp(0.0, 1.0);
    let i = stops.iter().position(|s| s.0 >= t).unwrap_or(stops.len() - 1).max(1);
    let (t0, c0) = stops[i - 1];
    let (t1, c1) = stops[i];
    c0.lerp_to_gamma(c1, if t1 > t0 { ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) } else { 1.0 })
}

/// The light under the pointer: `radial-gradient(240px circle at pointer,
/// sheen, transparent 65%)`.
fn dev_sheen(at: Option<Pos2>, q: Pos2) -> Color32 {
    match at {
        Some(c) => pal().sheen.gamma_multiply((1.0 - q.distance(c) / (240.0 * 0.65)).max(0.0)),
        None => Color32::TRANSPARENT,
    }
}

/// The outline of `rect` with corners of `r`, clockwise from the top left
/// corner's left end; the same number of points for the same `nh`/`nv`
/// (points along the edges), so rings of it can be stitched together.
fn dev_outline(out: &mut Vec<Pos2>, rect: Rect, r: f32, nh: usize, nv: usize) {
    const K: usize = 8;
    let r = r.max(0.0).min(rect.width() / 2.0).min(rect.height() / 2.0);
    let (x0, y0, x1, y1) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let corner = |out: &mut Vec<Pos2>, c: Pos2, a0: f32| {
        for k in 0..=K {
            let a = (a0 + 90.0 * k as f32 / K as f32).to_radians();
            out.push(c + r * vec2(a.cos(), a.sin()));
        }
    };
    let edge = |out: &mut Vec<Pos2>, a: Pos2, b: Pos2, n: usize| {
        for j in 1..n {
            out.push(a.lerp(b, j as f32 / n as f32));
        }
    };
    corner(out, pos2(x0 + r, y0 + r), 180.0);
    edge(out, pos2(x0 + r, y0), pos2(x1 - r, y0), nh);
    corner(out, pos2(x1 - r, y0 + r), 270.0);
    edge(out, pos2(x1, y0 + r), pos2(x1, y1 - r), nv);
    corner(out, pos2(x1 - r, y1 - r), 0.0);
    edge(out, pos2(x1 - r, y1), pos2(x0 + r, y1), nh);
    corner(out, pos2(x0 + r, y1 - r), 90.0);
    edge(out, pos2(x0, y1 - r), pos2(x0, y0 + r), nv);
}

/// Rings of `n` points each, one after the other in `mesh`: triangles between neighbours.
fn dev_stitch(mesh: &mut egui::Mesh, rings: usize, n: usize) {
    for i in 0..rings.saturating_sub(1) {
        for j in 0..n {
            let a = (i * n + j) as u32;
            let b = (i * n + (j + 1) % n) as u32;
            let n = n as u32;
            mesh.add_triangle(a, b, a + n);
            mesh.add_triangle(b, b + n, a + n);
        }
    }
}

fn dev_ring_counts(rect: Rect) -> (usize, usize) {
    (((rect.width() / 10.0).ceil() as usize).max(1), ((rect.height() / 10.0).ceil() as usize).max(1))
}

/// A rounded rect filled with `color(pos)` (premultiplied), anti-aliased:
/// gradients and the light under the pointer, which `rect_filled` cannot do.
fn dev_fill(p: &egui::Painter, rect: Rect, r: f32, color: impl Fn(Pos2) -> Color32) {
    let aa = 0.5 / p.pixels_per_point();
    let half = 0.5 * rect.width().min(rect.height());
    let (nh, nv) = dev_ring_counts(rect);
    let mut insets = vec![-aa, aa];
    insets.extend([2.0, 4.0, 7.0, 11.0, 16.0, 22.0, 30.0, 40.0].into_iter().filter(|d| *d < half));
    insets.push(half);
    let mut mesh = egui::Mesh::default();
    let mut pts = Vec::new();
    for (i, d) in insets.iter().enumerate() {
        pts.clear();
        dev_outline(&mut pts, rect.shrink(*d), r - d, nh, nv);
        for &q in &pts {
            mesh.colored_vertex(q, if i == 0 { Color32::TRANSPARENT } else { color(q) });
        }
    }
    dev_stitch(&mut mesh, insets.len(), pts.len());
    p.add(mesh);
}

/// erf, to within 1.5e-7 (Abramowitz and Stegun 7.1.26).
fn dev_erf(x: f32) -> f32 {
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0 - (((((1.061_405_4 * t - 1.453_152) * t) + 1.421_413_8) * t - 0.284_496_74) * t + 0.254_829_6) * t * (-x * x).exp();
    s * y
}

/// How much of a rounded rect blurred by a Gaussian of `sigma` covers `q`.
fn dev_cover(q: Pos2, rect: Rect, r: f32, sigma: f32) -> f32 {
    let k = std::f32::consts::FRAC_1_SQRT_2 / sigma.max(0.01);
    let axis = |v: f32, a: f32, b: f32| 0.5 * (dev_erf((v - a) * k) - dev_erf((v - b) * k));
    let boxed = axis(q.x, rect.left(), rect.right()) * axis(q.y, rect.top(), rect.bottom());
    let r = r.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let h = (rect.size() / 2.0 - Vec2::splat(r)).max(Vec2::ZERO);
    let d = (q - rect.center()).abs() - h;
    let sd = vec2(d.x.max(0.0), d.y.max(0.0)).length() + d.x.max(d.y).min(0.0) - r;
    boxed.min(0.5 * (1.0 - dev_erf(sd * k)))
}

/// CSS `box-shadow: 0 dy blur spread color` around a rounded rect, outside
/// it only, as CSS paints it: nothing shows through a see-through card.
fn dev_shadow(p: &egui::Painter, rect: Rect, r: f32, dy: f32, blur: f32, spread: f32, color: Color32) {
    let sigma = (blur / 2.0).max(0.01);
    let shape = rect.translate(vec2(0.0, dy)).expand(spread);
    let shape_r = (r + spread).max(0.0);
    let reach = 1.5 * blur + dy.abs() + spread.max(0.0) + 1.0;
    let aa = 0.5 / p.pixels_per_point();
    let (nh, nv) = dev_ring_counts(rect);
    let mut outs = vec![-aa];
    outs.extend([1.0, 2.5, 4.5, 7.0, 10.0, 14.0, 19.0, 25.0, 32.0, 40.0, 50.0, 62.0].into_iter().filter(|e| *e < reach));
    outs.push(reach);
    let mut mesh = egui::Mesh::default();
    let mut pts = Vec::new();
    for e in &outs {
        pts.clear();
        dev_outline(&mut pts, rect.expand(*e), r + e, nh, nv);
        for &q in &pts {
            mesh.colored_vertex(q, color.gamma_multiply(dev_cover(q, shape, shape_r, sigma)));
        }
    }
    dev_stitch(&mut mesh, outs.len(), pts.len());
    p.add(mesh);
}

/// CSS `box-shadow: inset 0 dy blur color`: the inside darkened where the
/// box, moved by `dy` and blurred, does not reach.
fn dev_inset_shadow(p: &egui::Painter, rect: Rect, r: f32, dy: f32, blur: f32, color: Color32) {
    let hole = rect.translate(vec2(0.0, dy));
    dev_fill(p, rect, r, |q| color.gamma_multiply(1.0 - dev_cover(q, hole, r, blur / 2.0)));
}

/// CSS `box-shadow: inset 0 1px 0 color` (top, or `inset 0 -1px 0` at the
/// bottom): a hairline along the inside edge that thins down the corners.
fn dev_edge_light(p: &egui::Painter, rect: Rect, r: f32, color: Color32, top: bool) {
    let r = r.min(rect.height() / 2.0).min(rect.width() / 2.0);
    let mut pts = Vec::new();
    let corners = if top {
        [(pos2(rect.left() + r, rect.top() + r), 180.0), (pos2(rect.right() - r, rect.top() + r), 270.0)]
    } else {
        [(pos2(rect.right() - r, rect.bottom() - r), 0.0), (pos2(rect.left() + r, rect.bottom() - r), 90.0)]
    };
    for (c, a0) in corners {
        for k in 0..=8 {
            let a = (a0 + 90.0 * k as f32 / 8.0f32).to_radians();
            pts.push(c + r * vec2(a.cos(), a.sin()));
        }
    }
    let dy = if top { 1.0 } else { -1.0 };
    let mut mesh = egui::Mesh::default();
    for &q in &pts {
        mesh.colored_vertex(q, color);
        mesh.colored_vertex(q + vec2(0.0, dy), color);
    }
    for i in 0..pts.len() as u32 - 1 {
        let a = 2 * i;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    p.add(mesh);
}

/// `--sh-sm`: the shadow under cards, (dy, blur, spread, colour).
fn dev_sh_sm() -> (f32, f32, f32, Color32) {
    if theme::light() { (6.0, 16.0, -8.0, pal().shadow) } else { (6.0, 18.0, -6.0, pal().shadow) }
}

/// `--sh-md`: popups, two shadows.
fn dev_sh_md() -> [(f32, f32, f32, Color32); 2] {
    if theme::light() {
        [(18.0, 44.0, -10.0, rgba(0x282c36, 0.26)), (3.0, 10.0, 0.0, rgba(0x282c36, 0.07))]
    } else {
        [(18.0, 48.0, -8.0, rgba(0x000000, 0.6)), (4.0, 14.0, 0.0, rgba(0x000000, 0.25))]
    }
}

/// The demo keeps its blue for the field with the focus and its 添加
/// (`--accent`, `--accent-text`); its tints are neutral (`--accent-tint`, `-2`, `--accent-glow`).
fn dev_blue() -> Color32 {
    pal().accent
}

fn dev_blue_text() -> Color32 {
    pal().accent_text
}

fn dev_tint(strong: bool) -> Color32 {
    let c = pal();
    if c.tinted {
        if strong { c.av_ring } else { c.av_tint }
    } else {
        match (theme::light(), strong) {
            (true, false) => rgba(0x000000, 0.06),
            (true, true) => rgba(0x000000, 0.10),
            (false, false) => rgba(0xffffff, 0.10),
            (false, true) => rgba(0xffffff, 0.16),
        }
    }
}

fn dev_glow() -> Color32 {
    pal().accent_glow
}

/// The icon `c` centred on `at`, turned by `angle` (radians, clockwise).
fn dev_glyph(p: &egui::Painter, at: Pos2, c: char, size: f32, color: Color32, angle: f32) {
    let g = p.layout_no_wrap(c.to_string(), FontId::new(size, FontFamily::Name(ICONS.into())), color);
    let pos = at - g.size() / 2.0;
    p.add(egui::epaint::TextShape::new(pos, g, color).with_angle_and_anchor(angle, Align2::CENTER_CENTER));
}

/// `text` in one line at `size`, bold or regular.
fn dev_text(ui: &egui::Ui, text: &str, size: f32, strong: bool, color: Color32) -> Arc<Galley> {
    ui.painter().layout_no_wrap(text.to_string(), if strong { bold(size) } else { font(size) }, color)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DevLook {
    /// `button`: a glass fill with a rim.
    Normal,
    /// `button.ghost`: no fill until the pointer is on it.
    Ghost,
    /// `button.primary`.
    Primary,
    /// Warm amber primary (同意 on an asking card).
    Warm,
    /// `button.soft`: a tint and blue text (添加).
    Soft,
}

/// A button in the demo's sizes for this page (28 high on cards, 38 in the
/// head), which `Btn` does not come in.
struct DevBtn<'a> {
    text: &'a str,
    icon: Option<char>,
    look: DevLook,
    h: f32,
    size: f32,
    pad: f32,
    /// Corners; a pill when `None`.
    radius: Option<f32>,
    enabled: bool,
    name: Option<String>,
}

impl<'a> DevBtn<'a> {
    fn new(text: &'a str, look: DevLook, h: f32, size: f32, pad: f32) -> Self {
        DevBtn { text, icon: None, look, h, size, pad, radius: None, enabled: true, name: None }
    }

    fn icon(mut self, c: char) -> Self {
        self.icon = Some(c);
        self
    }

    fn radius(mut self, r: f32) -> Self {
        self.radius = Some(r);
        self
    }

    fn name(mut self, name: String) -> Self {
        self.name = Some(name);
        self
    }

    fn width(&self, ui: &egui::Ui) -> f32 {
        let tw = dev_text(ui, self.text, self.size, false, Color32::PLACEHOLDER).size().x;
        tw + if self.icon.is_some() { 14.0 + 6.0 } else { 0.0 } + 2.0 * self.pad
    }

    /// Draws it with its right edge at `right`, centred on `cy`.
    fn show_at(&self, ui: &mut egui::Ui, id: Id, right: f32, cy: f32) -> egui::Response {
        let w = self.width(ui);
        let rect = Rect::from_min_size(pos2(right - w, cy - self.h / 2.0), vec2(w, self.h));
        self.show_in(ui, id, rect)
    }

    fn show_in(&self, ui: &mut egui::Ui, id: Id, rect: Rect) -> egui::Response {
        let on = self.enabled;
        let r = ui.interact(rect, id, if on { Sense::click() } else { Sense::hover() });
        let name = self.name.clone().unwrap_or_else(|| self.text.to_string());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &name));
        let ctx = ui.ctx().clone();
        let hot = on && r.hovered();
        let down = on && r.is_pointer_button_down_on();
        let ht = dev_tween(&ctx, id.with("hot"), hot as u8 as f32, 0.2, dev_ease);
        let st = dev_tween(&ctx, id.with("glow"), hot as u8 as f32, 0.25, dev_ease);
        // `:active` shrinks it in 0.1 s; it springs back in 0.45 s.
        let scale = dev_tween(&ctx, id.with("down"), if down { 0.93 } else { 1.0 }, if down { 0.1 } else { 0.45 }, dev_spring);
        let start = dev_mark(ui);
        let p = ui.painter().clone();
        let c = pal();
        let fade = if on { 1.0 } else { 0.42 };
        let rad = self.radius.unwrap_or(rect.height() / 2.0);
        let fg = match self.look {
            DevLook::Normal => {
                p.rect_filled(rect, rad, c.fill.lerp_to_gamma(c.fill_hover, ht).gamma_multiply(fade));
                p.rect_stroke(rect, rad, Stroke::new(1.0, c.stroke.gamma_multiply(fade)), StrokeKind::Inside);
                dev_edge_light(&p, rect, rad, c.btn_rim.gamma_multiply(fade), true);
                c.text
            }
            DevLook::Ghost => {
                if ht > 0.0 {
                    p.rect_filled(rect, rad, c.fill.gamma_multiply(ht * fade));
                }
                c.text2.lerp_to_gamma(c.text, ht)
            }
            DevLook::Primary => {
                let (dy, blur) = (8.0 + 2.0 * st, 18.0 + 6.0 * st);
                dev_shadow(&p, rect, rad, dy, blur, -6.0, dev_glow().gamma_multiply(fade));
                let k = 1.0 + 0.06 * ht;
                let (hi, lo) = (dev_bright(c.btn_primary, k), dev_bright(c.btn_primary_lo, k));
                if hi == lo {
                    p.rect_filled(rect, rad, hi.gamma_multiply(fade));
                } else {
                    dev_fill(&p, rect, rad, |q| dev_linear(rect, 180.0, &[(0.0, hi), (1.0, lo)], q).gamma_multiply(fade));
                }
                dev_edge_light(&p, rect, rad, rgba(0xffffff, 0.38 + 0.07 * st).gamma_multiply(fade), true);
                dev_edge_light(&p, rect, rad, rgba(0x000000, 0.12).gamma_multiply(fade), false);
                c.on_accent
            }
            DevLook::Warm => {
                let (dy, blur) = (6.0 + 2.0 * st, 14.0 + 4.0 * st);
                let glow = if theme::light() { rgba(0xd47e00, 0.30) } else { rgba(0xd98a18, 0.36) };
                dev_shadow(&p, rect, rad, dy, blur, -5.0, glow.gamma_multiply(fade));
                let k = 1.0 + 0.06 * ht;
                let (hi, lo) = if theme::light() { (hex(0xe88d10), hex(0xcf7200)) } else { (hex(0xe8931a), hex(0xcf770a)) };
                let (hi, lo) = (dev_bright(hi, k), dev_bright(lo, k));
                dev_fill(&p, rect, rad, |q| dev_linear(rect, 180.0, &[(0.0, hi), (1.0, lo)], q).gamma_multiply(fade));
                dev_edge_light(&p, rect, rad, rgba(0xffffff, 0.34 + 0.06 * st).gamma_multiply(fade), true);
                dev_edge_light(&p, rect, rad, rgba(0x000000, 0.14).gamma_multiply(fade), false);
                Color32::WHITE
            }
            DevLook::Soft => {
                p.rect_filled(rect, rad, dev_tint(false).lerp_to_gamma(dev_tint(true), ht).gamma_multiply(fade));
                dev_edge_light(&p, rect, rad, c.btn_rim.gamma_multiply(fade), true);
                dev_blue_text()
            }
        };
        let fg = fg.gamma_multiply(fade);
        let g = dev_text(ui, self.text, self.size, false, fg);
        let icon_w = if self.icon.is_some() { 20.0 } else { 0.0 };
        let mut x = rect.center().x - (icon_w + g.size().x) / 2.0;
        if let Some(ch) = self.icon {
            let at = pos2(x + 7.0, rect.center().y);
            dev_glyph(&p, at, ch, 14.0, fg, 0.0);
            x += icon_w;
        }
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        dev_transform_since(ui, start, dev_scale_about(rect.center(), scale), false);
        if on { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
    }
}

/// `.dot`: a device's status, 8 across without an opaque cutout ring; `glow`
/// a soft halo; `pulse` the ring of one being controlled (`ring-green 1.8s`).
fn dev_dot(ui: &egui::Ui, at: Pos2, color: Color32, glow: bool, pulse: bool) {
    let p = ui.painter();
    if glow {
        dev_shadow(p, Rect::from_center_size(at, Vec2::splat(8.0)), 4.0, 0.0, 6.0, 0.0, color.gamma_multiply(0.55));
    }
    if pulse {
        let phase = ((ui.input(|i| i.time) / 1.8).fract()) as f32;
        let k = if phase < 0.5 { dev_ease_in_out(phase * 2.0) } else { 1.0 - dev_ease_in_out(phase * 2.0 - 1.0) };
        p.circle_filled(at, 4.0 + 1.5 + 4.0 * k, rgba(0x30d158, 0.45 * (1.0 - k)));
        ui.ctx().request_repaint();
    }
    p.circle_filled(at, 4.0, color);
}

/// Traveling warm golden glint along an asking card's 1px rim, synced to
/// `wave_x` so the border catches the light as the wave sweeps left ↔ right.
fn dev_ask_rim(p: &egui::Painter, rect: Rect, radius: f32, wave_x: f32) {
    use egui::epaint::{CornerRadiusF32, PathShape, PathStroke, tessellator::path::rounded_rectangle};
    let mut points = Vec::new();
    rounded_rectangle(&mut points, rect.shrink(0.5), CornerRadiusF32::same((radius - 0.5).max(0.0)));
    let span = (rect.width() * 0.42).max(1.0);
    let cy = rect.center().y;
    let base = if theme::light() { hex(0xff9f0a) } else { hex(0xffc966) };
    let (a_min, a_peak) = if theme::light() { (0.14, 0.46) } else { (0.14, 0.50) };
    let stroke = PathStroke::new_uv(1.15, move |_, pos| {
        let dx = ((pos.x - wave_x) + (pos.y - cy) * 0.25) / span;
        let f = (1.0 - dx * dx).max(0.0);
        let w = f * f;
        base.gamma_multiply(a_min + a_peak * w)
    });
    p.add(egui::Shape::Path(PathShape { points, closed: true, fill: Color32::TRANSPARENT, stroke }));
}

/// `.spin` before a card's second line: 13 across, a 2px track of
/// `--accent-tint-2` with a quarter of `--accent-text`, 0.7 s a turn.
fn dev_spin(ui: &egui::Ui, at: Pos2) {
    let p = ui.painter();
    p.circle_stroke(at, 5.5, Stroke::new(2.0, dev_tint(true)));
    let start = (ui.input(|i| i.time) / 0.7).fract() as f32 * std::f32::consts::TAU - 0.75 * std::f32::consts::PI;
    let points = (0..=10)
        .map(|k| {
            let a = start + k as f32 / 10.0 * std::f32::consts::FRAC_PI_2;
            at + 5.5 * vec2(a.cos(), a.sin())
        })
        .collect();
    p.add(egui::Shape::line(points, Stroke::new(2.0, dev_blue_text())));
    ui.ctx().request_repaint();
}

/// `.tip-box` of the top split code capsule: under the hovered half's right end
/// once the pointer has rested on it 0.35 s, dropping in (`--spring`).
fn dev_hover_tip(ctx: &egui::Context, id: Id, r: &egui::Response, text: &str) {
    let now = ctx.input(|i| i.time);
    let on = if r.hovered() {
        let t0 = ctx.data_mut(|d| *d.get_temp_mut_or(id.with("t0"), now));
        let wait = 0.35 - (now - t0);
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
        wait <= 0.0
    } else {
        ctx.data_mut(|d| d.remove::<f64>(id.with("t0")));
        false
    };
    let o = dev_tween(ctx, id.with("o"), on as u8 as f32, 0.18, dev_css_ease);
    let s = dev_tween(ctx, id.with("s"), on as u8 as f32, 0.35, dev_spring);
    if o <= 0.0 {
        return;
    }
    let c = pal();
    let anchor = pos2(r.rect.right(), r.rect.bottom() + 8.0);
    egui::Area::new(id).order(Order::Tooltip).fixed_pos(anchor).interactable(false).show(ctx, |ui| {
        ui.multiply_opacity(o.clamp(0.0, 1.0));
        let g = ui.painter().layout_no_wrap(text.to_string(), font(12.0), c.text);
        let size = g.size() + vec2(22.0, 14.0);
        let tip = Rect::from_min_size(anchor - vec2(size.x, 0.0), size);
        let mark = dev_mark(ui);
        let p = ui.painter().clone().with_clip_rect(ctx.content_rect());
        for (dy, blur, spread, col) in dev_sh_md().into_iter().rev() {
            dev_shadow(&p, tip, 10.0, dy, blur, spread, col);
        }
        p.rect_filled(tip, 10.0, c.pop);
        p.rect_stroke(tip, 10.0, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
        p.galley(tip.min + vec2(11.0, 7.0), g, c.text);
        let t = egui::emath::TSTransform::from_translation(vec2(0.0, -6.0 * (1.0 - s))) * dev_scale_about(anchor, 0.96 + 0.04 * s);
        dev_transform_since(ui, mark, t, false);
    });
}

/// Crisp 16×16 vector QR icon matching the prototype (`SVG.qr`).
fn paint_qr_icon(p: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let k = size / 16.0;
    let o = center - vec2(size * 0.5, size * 0.5);
    let st = Stroke::new((1.55 * k).max(1.1), color);
    let rrect = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(o + vec2(x * k, y * k), vec2(w * k, h * k));
    for (x, y) in [(2.0, 2.0), (9.2, 2.0), (2.0, 9.2)] {
        p.rect_stroke(rrect(x, y, 4.8, 4.8), 1.0 * k, st, StrokeKind::Middle);
    }
    p.rect_filled(rrect(9.0, 9.0, 2.3, 2.3), 0.5 * k, color);
    p.rect_filled(rrect(12.2, 9.0, 2.1, 1.8), 0.4 * k, color);
    p.rect_filled(rrect(9.0, 12.6, 2.5, 1.7), 0.4 * k, color);
    p.rect_filled(rrect(12.5, 11.8, 1.8, 2.5), 0.4 * k, color);
}

/// Crisp 16×16 vector picture icon matching the prototype (`SVG.img`).
fn paint_img_icon(p: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let k = size / 16.0;
    let o = center - vec2(size * 0.5, size * 0.5);
    let pt = |x: f32, y: f32| o + vec2(x * k, y * k);
    let st = Stroke::new((1.45 * k).max(1.0), color);
    p.rect_stroke(Rect::from_min_size(pt(2.0, 3.0), vec2(12.0 * k, 10.0 * k)), 1.8 * k, st, StrokeKind::Middle);
    p.circle_filled(pt(5.8, 6.4), 1.15 * k, color);
    p.add(egui::Shape::line(vec![pt(2.6, 11.4), pt(5.7, 8.5), pt(8.1, 10.6), pt(9.9, 9.0), pt(13.4, 12.0)], st));
}

/// Crisp vector close cross (`×`).
fn paint_close_x(p: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.34;
    let st = Stroke::new(1.5, color);
    p.line_segment([center + vec2(-r, -r), center + vec2(r, r)], st);
    p.line_segment([center + vec2(r, -r), center + vec2(-r, r)], st);
}

/// Paints an ISO/IEC 18004 QR code inside `rect` with rounded finder patterns and
/// subtly rounded `#14161c` modules on a crisp `#ffffff` stage (matching `RC_QR.toSvg`).
fn paint_qr_matrix(p: &egui::Painter, rect: Rect, qr: &qr::QrCode, alpha: f32) {
    let pad = 2.0f32;
    let n = qr.size as f32;
    let cell = rect.width() / (n + pad * 2.0);
    let fg = hex(0x14161c).gamma_multiply(alpha);
    let bg = Color32::WHITE.gamma_multiply(alpha);
    let inset = if qr.size <= 37 { 0.05 } else { 0.02 };
    let mod_r = if qr.size <= 37 { cell * 0.24 } else { cell * 0.14 };

    for r in 0..qr.size {
        for c in 0..qr.size {
            if !qr.get(r, c) || qr.is_finder(r, c) {
                continue;
            }
            let x = rect.left() + (c as f32 + pad + inset) * cell;
            let y = rect.top() + (r as f32 + pad + inset) * cell;
            let s = (1.0 - 2.0 * inset) * cell;
            p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(s, s)), mod_r, fg);
        }
    }

    for (fr, fc) in [(0usize, 0usize), (0, qr.size - 7), (qr.size - 7, 0)] {
        let x = rect.left() + (fc as f32 + pad) * cell;
        let y = rect.top() + (fr as f32 + pad) * cell;
        p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(7.0 * cell, 7.0 * cell)), 1.55 * cell, fg);
        p.rect_filled(Rect::from_min_size(pos2(x + cell, y + cell), vec2(5.0 * cell, 5.0 * cell)), 0.90 * cell, bg);
        p.rect_filled(
            Rect::from_min_size(pos2(x + 2.0 * cell, y + 2.0 * cell), vec2(3.0 * cell, 3.0 * cell)),
            0.70 * cell,
            fg,
        );
    }
}

/// Truncates a long `rc1...` connection code as `rc1xxxxxxxxx…xxxxxx` for the pill display.
fn short_qr_code(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    if chars.len() <= 21 {
        return code.to_string();
    }
    let head: String = chars[..12].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    format!("{head}…{tail}")
}

/// A banner of the devices page: in place at once while it holds, sliding
/// down into it (`slide-down .4s --spring-soft`); gone at once after, as
/// in the demo.
fn dev_reveal(ui: &mut egui::Ui, id: Id, open: bool, gap: f32, add: impl FnOnce(&mut egui::Ui)) {
    let e = dev_enter(ui.ctx(), id, open, 0.4);
    if !open {
        return;
    }
    let k = dev_spring_soft(e);
    let w = ui.available_width();
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(ui.cursor().min, vec2(w, f32::INFINITY))));
    child.multiply_opacity(k.clamp(0.0, 1.0));
    let mark = dev_mark(&child);
    add(&mut child);
    dev_transform_since(&child, mark, egui::emath::TSTransform::from_translation(vec2(0.0, -8.0 * (1.0 - k))), false);
    let h = child.min_rect().height();
    ui.allocate_space(vec2(w, h + gap));
}

/// `.banner.quiet`: someone asks to control this computer; the consent
/// window does the asking, 查看 brings it up. True when 查看 was clicked.
fn dev_quiet_banner(ui: &mut egui::Ui, name: &str) -> bool {
    let c = pal();
    let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 44.0));
    let p = ui.painter().clone();
    p.rect_filled(rect, 10.0, c.card);
    p.rect_stroke(rect, 10.0, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
    p.circle_filled(pos2(rect.left() + 14.0 + 3.5, rect.center().y), 3.5, c.amber);
    let r = DevBtn::new(tr("查看", "Show"), DevLook::Ghost, 30.0, 12.5, 12.0).radius(7.0).show_at(
        ui,
        Id::new("dev-quiet-show"),
        rect.right() - 6.0,
        rect.center().y,
    );
    let tx = rect.left() + 14.0 + 7.0 + 12.0;
    let mut job = LayoutJob::default();
    let strong = TextFormat { font_id: font(13.0), color: c.text, ..Default::default() };
    let plain = TextFormat { font_id: font(13.0), color: c.text2, ..Default::default() };
    job.append(name, 0.0, strong);
    job.append(tr(" 正在请求控制本机", " wants to control this PC"), 0.0, plain);
    job.wrap.max_width = (r.rect.left() - 12.0 - tx).max(20.0);
    job.wrap.max_rows = 1;
    let g = ui.painter().layout_job(job);
    p.galley(pos2(tx, rect.center().y - g.size().y / 2.0), g, c.text2);
    ui.advance_cursor_after_rect(rect);
    r.clicked()
}

/// `relay.example.com` of `https://relay.example.com:7843/`; an address stays whole.
fn short_host(urls: &str) -> String {
    let first = host_of(urls.split(',').next().unwrap_or(""));
    let h = first.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map_or(first.as_str(), |(h, _)| h);
    let h = h.trim_matches(['[', ']']);
    if h.chars().any(|c| c.is_ascii_alphabetic()) && !h.contains(':') {
        h.split('.').next().unwrap_or(h).to_string()
    } else {
        h.to_string()
    }
}

impl host::LobbyApp for App {
    /// Under everything: the window's tint over the backdrop, or its solid
    /// colour where there is none; premultiplied.
    fn clear_color(&self) -> [f32; 4] {
        if glass() { pal().tint } else { pal().solid }.to_normalized_gamma_f32()
    }

    fn bg_ambient(&self) -> host::BgAmbient {
        let axes = theme::axes().clamped();
        let light = theme::light();
        let solid = !glass();
        let d = theme::derive_theme(axes, light);
        let to_f32 = |c: [u8; 3]| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0];
        if !d.tinted {
            let base = if solid {
                let s = if light { LIGHT.solid } else { DARK.solid };
                [s.r() as f32 / 255.0, s.g() as f32 / 255.0, s.b() as f32 / 255.0]
            } else if light {
                [0xf8 as f32 / 255.0, 0xf9 as f32 / 255.0, 0xfc as f32 / 255.0]
            } else {
                [0x0a as f32 / 255.0, 0x0c as f32 / 255.0, 0x14 as f32 / 255.0]
            };
            return host::BgAmbient {
                c1: base,
                c2: base,
                c3: base,
                base,
                base_alpha: if solid { 1.0 } else { 0.30 },
                glow_boost: 0.0,
                angle_rad: 0.0,
                vivid: 0.0,
                style: axes.style.to_u8() as u32,
                solid,
                motion_speed: 0.0,
                animate: false,
            };
        }
        let v = axes.vivid as f32 / 100.0;
        let base_alpha = if solid {
            1.0
        } else if light {
            0.28 + 0.10 * v
        } else {
            0.30 + 0.11 * v
        };
        let glow_boost = (if solid { 0.46 } else { 0.36 }) * v.powf(0.9);
        let motion_speed = if axes.motion == 0 { 0.0 } else { 0.18 + (axes.motion as f32 / 100.0) * 1.15 };
        let animate = axes.motion > 0 && axes.vivid > 3 && self.b.sessions().is_empty() && !self.hosting_active;
        host::BgAmbient {
            c1: to_f32(d.c1),
            c2: to_f32(d.c2),
            c3: to_f32(d.c3),
            base: to_f32(if solid { d.solid_base } else { d.base_tint }),
            base_alpha,
            glow_boost,
            angle_rad: (axes.angle as f32 - 90.0).to_radians(),
            vivid: v,
            style: axes.style.to_u8() as u32,
            solid,
            motion_speed,
            animate,
        }
    }

    fn on_close(&mut self, _ctx: &egui::Context) {
        if super::backend::PREVIEW {
            std::process::exit(0);
        }
        self.hide_to_tray();
    }

    fn on_exit(&mut self) {
        self.flush_theme_save();
        self.b.flush_undoables();
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // Windows switched between light and dark since the last frame.
        static STYLED_LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let light = theme::light();
        if STYLED_LIGHT.swap(light, std::sync::atomic::Ordering::Relaxed) != light || ctx.theme() != if light { egui::Theme::Light } else { egui::Theme::Dark } {
            apply_theme(&ctx);
        }
        if let Some((axes, at)) = self.theme_save_due {
            if at.elapsed() >= Duration::from_millis(220) {
                self.theme_save_due = None;
                self.b.set_theme_axes(axes);
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }
        // The preview's demo states, on keys (F6: incoming consent, F8: host control capsule).
        #[cfg(feature = "preview")]
        if ctx.input(|i| i.key_pressed(egui::Key::F6)) {
            self.b.preview_incoming("台式机");
        }
        #[cfg(feature = "preview")]
        if ctx.input(|i| i.key_pressed(egui::Key::F8)) {
            self.b.preview_ctlbar("台式机");
        }
        let snap = self.b.snap();
        self.host_only = snap.host_only;
        self.fleet_mode = snap.fleet_mode;
        self.hosting_active = snap.hosting.is_some();
        self.take_notices(&snap);
        if let Some(res) = self.net_check.take_fix_done() {
            match res {
                Ok(msg) => {
                    self.toast(Tone::Ok, msg);
                    self.start_net_check(&ctx, &snap, None, None);
                }
                Err(err) => {
                    self.toast(Tone::Warn, err);
                }
            }
        }
        let drained: Vec<_> = self
            .admin_events
            .lock()
            .map(|mut evs| evs.drain(..).collect())
            .unwrap_or_default();
        for ev in drained {
            if !ev.is_current(self.remote_cfg_generation) {
                continue;
            }
            match ev {
                RemoteAdminEvent::Toast { tone, text } => self.toast(tone, text),
                RemoteAdminEvent::ConfigLoaded { id, result, .. } => {
                    if let Some(m) = self.remote_cfg.as_mut().filter(|m| m.id == id) {
                        m.loading = false;
                        match result {
                            Ok(text) => {
                                m.error = None;
                                m.relays.clear();
                                for line in text.lines() {
                                    let Some((k, v)) = line.split_once('=') else { continue };
                                    let v = v.trim();
                                    match k.trim() {
                                        "version" => m.version = v.to_string(),
                                        "service" => m.service = v == "1",
                                        "relay" if !v.is_empty() => m.relays.push(v.to_string()),
                                        "relay_primary" => m.relay_primary = v == "1",
                                        "public_relays" => m.public_relays = v != "0",
                                        "lan_visible" => m.lan_visible = v != "0",
                                        "boot_online" => m.boot_online = v != "0",
                                        "lock_control" => m.lock_control = v != "0",
                                        "stay_awake" => m.stay_awake = v != "0",
                                        "host_only" => m.host_only = v == "1",
                                        _ => {}
                                    }
                                }
                            }
                            Err(err) => m.error = Some(err),
                        }
                    }
                }
                RemoteAdminEvent::ConfigSaved { id, result, .. } => {
                    if let Some(m) = self.remote_cfg.as_mut().filter(|m| m.id == id) {
                        m.saving = false;
                        match result {
                            Ok(_) => {
                                let dev_name = m.name.clone();
                                self.remote_cfg = None;
                                let msg = if is_en() {
                                    format!("Updated remote config for \"{dev_name}\"")
                                } else {
                                    format!("已更新「{dev_name}」的远程配置")
                                };
                                self.toast(Tone::Ok, msg);
                            }
                            Err(err) => m.error = Some(err),
                        }
                    }
                }
            }
        }
        if let Some((stage, expected_ver)) = self.self_update.take_ready() {
            let controlling_others = !self.b.sessions().is_empty();
            let being_controlled = snap.hosting.is_some();
            if controlling_others {
                let msg = tr("当前正在远控其他设备，请先关闭远控窗口后再更新", "Close active viewer windows before updating");
                self.self_update.fail(msg.into());
                self.toast(Tone::Warn, msg);
            } else {
                let svc = self.b.service_installed() && !self.b.service_other();
                if being_controlled
                    && let Err(e) = crate::update::can_apply_unattended(svc)
                {
                    let msg = format!("{e:#}");
                    self.self_update.fail(msg.clone());
                    self.toast(Tone::Warn, msg);
                } else {
                    self.b.prepare_for_self_update();
                    if let Err(e) = crate::update::launch_apply_and_exit(&stage, svc, true, Some(&expected_ver), None) {
                        let msg = format!("{e:#}");
                        self.self_update.fail(msg.clone());
                        self.toast(Tone::Err, msg);
                    }
                }
            }
        }
        if self.confirm.is_none() {
            self.paste_anywhere(&ctx);
        }
        let esc = ctx.memory(|m| m.focused().is_none()) && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if esc && self.remote_cfg.is_some() {
            self.remote_cfg = None;
        } else if esc && self.confirm.is_some() {
            self.confirm = None;
        } else if esc && self.qr.is_some() {
            self.qr = None;
        } else if esc && self.page == Page::Settings {
            self.set_page(Page::Devices);
        }
        if self.page != Page::Devices {
            self.renaming = None;
            self.qr = None;
        }

        egui::Panel::top("chrome-title")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(host::CAPTION_H)
            .frame(Frame::NONE)
            .show(ui, chrome_titlebar);
        egui::Panel::left("me")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(240.0)
            .frame(Frame::new().inner_margin(Margin { left: 12, right: 12, top: 4, bottom: 14 }))
            .show(ui, |ui| self.left(ui, &snap));
        // The cards lie on the window's tint, no sheet under them
        // (`lobby7.css`); `.scroll` pads them 18 / 26 / 26 / 14.
        let layer = Frame::new().inner_margin(Margin { left: 14, right: 0, top: 0, bottom: 0 });
        // A new page fades in and rises 12 points (`.scroll.page-enter`:
        // `page-in` .42 s and `rise` .5 s, both `--ease-out`), from the top.
        let (fade, rise) = match self.page_anim.map(|t0| t0.elapsed().as_secs_f32()) {
            Some(s) if s < 0.5 => {
                ctx.request_repaint();
                let b = chrome_ease_out(s / 0.5);
                (chrome_ease_out((s / 0.42).min(1.0)) * b, 12.0 * (1.0 - b))
            }
            Some(_) => {
                self.page_anim = None;
                (1.0, 0.0)
            }
            None => (1.0, 0.0),
        };
        let on_devices = self.page == Page::Devices;
        let page_changed = ctx.data_mut(|d| {
            let was = d.get_temp::<bool>(Id::new("chrome-page"));
            d.insert_temp(Id::new("chrome-page"), on_devices);
            was.is_some_and(|was| was != on_devices)
        });
        let content = egui::CentralPanel::default()
            .frame(layer)
            .show(ui, |ui| {
                let mut area = egui::ScrollArea::vertical()
                    .id_salt("chrome-scroll")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .scroll_source(egui::scroll_area::ScrollSource {
                        scroll_bar: false,
                        drag: egui::scroll_area::DragScroll::Never,
                        mouse_wheel: true,
                    });
                if page_changed {
                    area = area.vertical_scroll_offset(0.0);
                }
                let out = area.show(ui, |ui| {
                    // The padding is inside the scrolled part, so rows scroll
                    // up to the edges.
                    ui.set_width(ui.available_width() - 26.0);
                    let lift = egui::emath::TSTransform::from_translation(vec2(0.0, rise));
                    ui.with_visual_transform(lift, |ui| {
                        if fade < 1.0 {
                            ui.multiply_opacity(fade);
                        }
                        ui.add_space(18.0);
                        match self.page {
                            Page::Devices => self.devices(ui, &snap),
                            Page::Settings => self.settings(ui, &snap),
                        }
                        ui.add_space(26.0);
                    });
                });
                chrome_scrollbar(ui, &out, page_changed);
            })
            .response
            .rect;
        self.qr_popover(&ctx, &snap);
        self.toasts(&ctx, content);
        self.confirm_dialog(&ctx);
        self.remote_config_dialog(&ctx, &snap);
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

impl App {
    fn flush_theme_save(&mut self) {
        if let Some((axes, _)) = self.theme_save_due.take() {
            self.b.set_theme_axes(axes);
        }
    }

    /// Closing the window: it goes to the tray, and counts as closed.
    fn hide_to_tray(&mut self) {
        self.flush_theme_save();
        self.b.flush_undoables();
        self.toasts.clear();
        self.renaming = None;
        self.confirm = None;
        self.qr = None;
        self.update_later = false;
        super::tray::hide();
        self.b.set_visible(false);
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn toast(&mut self, tone: Tone, text: impl Into<String>) {
        self.push_toast(tone, text.into(), None);
    }

    fn push_toast(&mut self, tone: Tone, text: String, undo: Option<u64>) {
        let open = self.toasts.iter().filter(|t| t.closing.is_none()).count();
        if open >= TOASTS_MAX
            && let Some(old) = self.toasts.iter_mut().find(|t| t.closing.is_none())
        {
            // The demo takes the oldest away at once.
            let now = Instant::now();
            old.closing = Some(now.checked_sub(Duration::from_secs_f32(TOAST_OUT)).unwrap_or(now));
        }
        let id = self.new_id();
        let life = if undo.is_some() { TOAST_UNDO_LIFE } else { TOAST_LIFE };
        self.toasts.push(Toast {
            id,
            tone,
            text,
            undo,
            life,
            shown: 0.0,
            last_tick: Instant::now(),
            hovered: false,
            born: Instant::now(),
            closing: None,
            acted: false,
        });
    }

    /// Hides `what` at once and carries it out when its toast is gone,
    /// unless 撤回 was clicked.
    fn undoable(&mut self, what: Undoable, text: String) {
        let id = self.new_id();
        self.b.defer_undoable(id, what);
        self.push_toast(Tone::Info, text, Some(id));
    }

    /// Deleting a device takes effect at once, on both sides: waiting for an
    /// undo would leave the other side showing it for as long.
    fn delete(&mut self, c: Confirm) {
        if self.renaming.as_ref().is_some_and(|(id, _)| *id == c.id) {
            self.renaming = None;
        }
        self.b.act(&format!("remove\t{}", c.id));
        let msg = if is_en() {
            let there = if c.there {
                "also removed from the remote device"
            } else {
                "it will also remove this device when back online"
            };
            format!("Removed \"{}\"; {there}", c.name)
        } else {
            let there = if c.there { "已同步从对端移除本机" } else { "对端上线后将自动移除本机" };
            format!("已删除「{}」，{there}", c.name)
        };
        self.toast(Tone::Ok, msg);
    }

    fn hidden_relay(&self, url: &str) -> bool {
        self.b.has_pending_relay(url)
    }

    fn set_page(&mut self, page: Page) {
        if self.page != page {
            if page != Page::Devices {
                self.renaming = None;
            }
            if page == Page::Settings {
                self.skill_state = crate::term::skill_state();
            }
            self.page = page;
            self.page_anim = Some(Instant::now());
        }
    }

    fn jump_settings(&mut self, target: SettingsTarget) {
        self.why = None;
        self.set_page(Page::Settings);
        self.scroll_to_settings = Some(target);
        self.highlight_settings = Some((target, Instant::now()));
        if target == SettingsTarget::SelfName {
            self.focus_name = true;
        }
    }

    fn settings_highlight(&mut self, ctx: &egui::Context, target: SettingsTarget) -> f32 {
        let Some((t, at)) = self.highlight_settings else { return 0.0 };
        if t != target {
            return 0.0;
        }
        // `flash-border 1.4s var(--ease)`: from the ring and glow back to the shadow.
        let p = at.elapsed().as_secs_f32() / 1.4;
        if p >= 1.0 {
            self.highlight_settings = None;
            0.0
        } else {
            ctx.request_repaint();
            1.0 - W_EASE.at(p)
        }
    }

    /// How bright the card that was just added or moved still is
    /// (`card-flash .9s --ease`: from `brightness(1.3)` back to 1), 1 to 0.
    fn dev_highlight(&mut self, ctx: &egui::Context, id: EndpointId) -> f32 {
        let Some((hid, at)) = self.highlight_dev else { return 0.0 };
        if hid != id {
            return 0.0;
        }
        let p = at.elapsed().as_secs_f32() / 0.9;
        if p >= 1.0 {
            self.highlight_dev = None;
            0.0
        } else {
            ctx.request_repaint();
            1.0 - dev_ease(p)
        }
    }

    /// Messages of the node and of the backend become toasts.
    fn take_notices(&mut self, snap: &Snap) {
        if let Some((n, text)) = &snap.notice
            && self.seen_notice.as_ref() != Some(n)
        {
            self.seen_notice = Some(n.clone());
            self.b.act(&format!("dismiss\t{n}"));
            let remembered = text.contains("互相记住") || text.contains("remembered each other");
            let tone = if remembered { Tone::Ok } else { Tone::Warn };
            let msg = if remembered && !text.contains("我的设备") && !text.contains("My Devices") {
                if is_en() {
                    format!("{text}; if this is your own device, set it as \"My Devices\" via ···")
                } else {
                    format!("{text}；若为本人设备，可在 ··· 设为「我的设备」")
                }
            } else {
                text.clone()
            };
            self.toast(tone, msg);
        }
        for n in self.b.take_notices() {
            self.toast(n.tone, n.text);
        }
    }

    /// Ctrl+V with no text field focused: a connection code or `rc-theme:` code goes in.
    fn paste_anywhere(&mut self, ctx: &egui::Context) {
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) => Some(t.clone()),
                _ => None,
            })
        });
        if let Some(t) = pasted {
            let is_theme = t.trim().to_ascii_lowercase().starts_with("rc-theme:");
            if !self.host_only || is_theme {
                self.submit_code(&t);
            }
        }
    }

    fn submit_code(&mut self, text: &str) {
        if text.trim().to_ascii_lowercase().starts_with("rc-theme:") {
            match theme::ThemeAxes::parse(text) {
                Some(axes) => {
                    self.theme_save_due = None;
                    self.b.set_theme_axes(axes);
                    self.paste.clear();
                    self.toast(Tone::Ok, tr("已应用主题配色", "Theme palette applied"));
                }
                None => {
                    self.toast(Tone::Err, tr("主题码格式无效", "Invalid theme code"));
                }
            }
            return;
        }
        let line = match ConnCode::find(text) {
            Some((c, _)) => c.encode(),
            None => text.split_whitespace().collect::<Vec<_>>().join(" "),
        };
        match self.b.request(&format!("paste\t{line}")) {
            Ok(id) => {
                self.paste.clear();
                self.set_page(Page::Devices);
                let trimmed = id.trim();
                if let Ok(eid) = trimmed.parse::<EndpointId>() {
                    self.scroll_to_dev = Some(eid);
                    self.highlight_dev = Some((eid, Instant::now()));
                }
                // The card may have been there already (found on the LAN): say it went in.
                let snap = self.b.snap();
                let dev = snap.devs.iter().find(|d| d.id.to_string() == trimmed);
                let text = match dev {
                    Some(d) if matches!(d.status, Status::Online { .. }) => {
                        if is_en() {
                            format!("Added \"{}\". Click \"Control\" to start or \"Remember\" to save", d.name)
                        } else {
                            format!("已添加「{}」，点「控制」开始或点「记住」保存", d.name)
                        }
                    }
                    Some(d) => {
                        if is_en() {
                            format!("Added \"{}\", finding connection…", d.name)
                        } else {
                            format!("已添加「{}」，正在查找连接…", d.name)
                        }
                    }
                    None => tr("已提交连接码，正在查找对方…", "Connection code submitted, looking up device…").to_string(),
                };
                self.toast(Tone::Ok, text);
            }
            Err(e) => self.toast(Tone::Err, format!("{e:#}")),
        }
    }

    fn left(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let ctx = ui.ctx().clone();
        // This computer (`.me`): a click goes to its name in Settings.
        let (rect, me) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
        me.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tr("修改本机设备名称", "Change this device's name")));
        let bg = chrome_tween(&ctx, me.id.with("bg"), me.hovered() as u8 as f32, 0.2, chrome_ease_demo);
        let press = chrome_press(&ctx, me.id, me.is_pointer_button_down_on());
        ui.with_visual_transform(chrome_scale_about(rect.center(), press), |ui| {
            let p = ui.painter();
            if bg > 0.0 {
                p.rect_filled(rect, 14.0, pal().fill.gamma_multiply(bg));
            }
            let c = pal();
            let av = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 20.0), Vec2::splat(40.0));
            let (av_bg, av_edge, av_fg) = if c.tinted { (c.av_tint, c.av_ring, c.av_fg) } else { (c.av, c.stroke, c.text) };
            p.rect(av, 10.0, av_bg, Stroke::new(1.0, av_edge), StrokeKind::Inside);
            glyph(p, av.center(), self_form_icon(snap.form), 17.0, av_fg);
            let x = av.right() + 12.0;
            let name = if snap.name.is_empty() { "…" } else { &snap.name };
            let g = one_line(ui, name, bold(16.0), pal().text, rect.right() - x - 8.0);
            p.galley(pos2(x, rect.top() + 19.3 - g.size().y / 2.0), g, pal().text);
            let state = if snap.me.is_empty() {
                tr("本机 · 正在启动", "This PC · Starting")
            } else if snap.host_only {
                tr("本机 · 只被控", "This PC · Host Only")
            } else {
                tr("本机", "This PC")
            };
            p.text(pos2(x, rect.top() + 38.0), Align2::LEFT_CENTER, state, font(12.0), pal().text2);
        });
        if me
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tr("点击前往设置修改设备名称", "Click to change device name in Settings"))
            .clicked()
        {
            self.jump_settings(SettingsTarget::SelfName);
        }
        ui.add_space(14.0);

        // The slider goes under the lines, where the page shown is.
        let ind = ui.painter().add(egui::Shape::Noop);
        let dev = nav(ui, ic::DEVICES, tr("设备", "Devices"), self.page == Page::Devices, Some(snap.devs.len()));
        ui.add_space(3.0);
        let set = nav(ui, ic::GEAR, tr("设置", "Settings"), self.page == Page::Settings, None);
        chrome_nav_ind(ui, ind, if self.page == Page::Devices { dev.rect } else { set.rect });
        if dev.clicked() {
            self.set_page(Page::Devices);
        }
        if set.clicked() {
            self.set_page(Page::Settings);
        }

        // At the foot: the virtual displays on, then the relays.
        let relays: Vec<_> = snap.relays.iter().filter(|r| !self.hidden_relay(&r.url)).collect();
        if relays.is_empty() && snap.vdisplays.is_empty() {
            return;
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if !relays.is_empty() {
                let lines: Vec<_> = relays
                    .iter()
                    .map(|relay| {
                        let (color, glow, state) = match relay.state.as_str() {
                            "home" => (pal().green, true, tr("首选 · 已连接", "Primary · Connected")),
                            "on" => (pal().green, true, tr("已连接", "Connected")),
                            "pdown" => (pal().amber, true, tr("首选不可用", "Primary down")),
                            "down" => (pal().amber, true, tr("未连接", "Not connected")),
                            "fail" => (pal().amber, true, tr("连接失败", "Unreachable")),
                            _ => (pal().gone, false, "…"),
                        };
                        (color, glow, short_host(&relay.url), state.to_string())
                    })
                    .collect();
                let r = chrome_side_card(ui, tr("自建中转", "Private Relays"), &lines, tr("管理自建中转", "Manage private relays"));
                if r.on_hover_text(tr("前往设置管理自建中转", "Manage private relays in Settings")).clicked() {
                    self.jump_settings(SettingsTarget::Relays);
                }
                if !snap.vdisplays.is_empty() {
                    ui.add_space(4.0);
                }
            }
            if !snap.vdisplays.is_empty() {
                let lines: Vec<_> = snap
                    .vdisplays
                    .iter()
                    .map(|vd| {
                        let name = if is_en() { format!("Virtual {}", vd.slot) } else { format!("虚拟屏 {}", vd.slot) };
                        (chrome_accent_text(), true, name, format!("{}×{}", vd.width, vd.height))
                    })
                    .collect();
                let r = chrome_side_card(ui, tr("虚拟屏", "Virtual Displays"), &lines, tr("管理虚拟屏", "Manage virtual displays"));
                if r.on_hover_text(tr("本机当前开启了虚拟屏，点击管理", "Virtual displays are active on this PC — click to manage"))
                    .clicked()
                {
                    self.jump_settings(SettingsTarget::Vdisplay);
                }
            }
        });
    }

    /// What is going on now, above the device list; each banner folds away
    /// when it no longer holds.
    fn banners(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        // `.banner { margin-bottom: 20px }`.
        const GAP: f32 = 20.0;
        let trouble = self.b.trouble();
        if let Some(t) = &trouble {
            self.cards.trouble = t.clone();
        }
        let text = self.cards.trouble.clone();
        dev_reveal(ui, Id::new("card-trouble"), trouble.is_some(), GAP, |ui| banner(ui, Tint::Blue, Lead::Spin, &text, |_| {}));

        let busy = self.b.busy();
        if let Some(t) = &busy {
            self.cards.busy = t.clone();
        }
        let text = self.cards.busy.clone();
        dev_reveal(ui, Id::new("card-busy"), busy.is_some(), GAP, |ui| banner(ui, Tint::Blue, Lead::Spin, &text, |_| {}));

        if let Some(n) = &snap.hosting {
            self.cards.hosting = if is_en() {
                format!("\"{n}\" is controlling this PC")
            } else {
                format!("「{n}」正在控制本机")
            };
        }
        let text = self.cards.hosting.clone();
        let b = self.b.clone();
        dev_reveal(ui, Id::new("card-hosting"), snap.hosting.is_some(), GAP, |ui| {
            banner(ui, Tint::Red, Lead::Icon(self_form_icon(snap.form)), &text, |ui| {
                if Btn::new(tr("断开", "Disconnect")).look(Look::Danger).show(ui).clicked() {
                    b.act("disconnect");
                }
            })
        });

        if let Some(n) = &snap.asking {
            self.cards.asking = n.clone();
        }
        let who = self.cards.asking.clone();
        let mut show = false;
        // `.banner.quiet { margin-bottom: 14px }`.
        dev_reveal(ui, Id::new("card-asking"), snap.asking.is_some(), 14.0, |ui| show = dev_quiet_banner(ui, &who));
        if show {
            crate::consent::peek();
        }

        let suggest = snap.suggest.is_some() && snap.hosting.is_none();
        let idle = self.b.busy().is_none();
        dev_reveal(ui, Id::new("card-suggest"), suggest, GAP, |ui| {
            banner(
                ui,
                Tint::Blue,
                Lead::Icon(ic::SERVICE),
                tr("安装后台服务，可在锁屏界面接受控制", "Install the background service to allow control on the lock screen"),
                |ui| {
                    if Btn::new(tr("安装", "Install")).icon(ic::SHIELD).look(Look::Primary).enabled(idle).show(ui).clicked() {
                        b.act("unsuggest");
                        b.service(true);
                    }
                    if Btn::new(tr("以后", "Later")).look(Look::Ghost).show(ui).clicked() {
                        b.act("unsuggest");
                    }
                },
            )
        });

        let other = self.b.service_other() && !self.update_later;
        let missing = self.b.service_missing();
        let mut later = false;
        dev_reveal(ui, Id::new("card-update"), other, GAP, |ui| {
            let msg = if missing {
                tr(
                    "后台服务原程序路径无效（可能已被重命名或移动），建议切换至此版本",
                    "The background service cannot find its original executable (renamed or moved) — switch to this one",
                )
            } else {
                tr(
                    "后台服务当前指向其他路径的程序，建议切换至此版本",
                    "The background service points to a different executable — switch to this one",
                )
            };
            banner(
                ui,
                Tint::Blue,
                Lead::Icon(ic::SERVICE),
                msg,
                |ui| {
                    if Btn::new(tr("切换至此版本", "Use This Version"))
                        .icon(ic::SHIELD)
                        .look(Look::Primary)
                        .enabled(idle)
                        .show(ui)
                        .clicked()
                    {
                        b.service(true);
                    }
                    later = Btn::new(tr("以后", "Later")).look(Look::Ghost).show(ui).clicked();
                },
            )
        });
        self.update_later |= later;

        let show_trans_tip = theme::has_backdrop()
            && !theme::transparency_enabled()
            && !snap.hide_trans_tip
            && !self.trans_tip_dismissed
            && snap.hosting.is_none();
        let mut open_trans = false;
        let mut dismiss_trans = false;
        dev_reveal(ui, Id::new("card-trans"), show_trans_tip, GAP, |ui| {
            banner(
                ui,
                Tint::Blue,
                Lead::Icon(ic::THEME),
                tr(
                    "开启 Windows「透明效果」可体验毛玻璃界面",
                    "Turn on Windows \"Transparency effects\" for the translucent glass look",
                ),
                |ui| {
                    if Btn::new(tr("去开启", "Open Settings")).look(Look::Primary).show(ui).clicked() {
                        open_trans = true;
                    }
                    if Btn::new(tr("不再提示", "Dismiss")).look(Look::Ghost).show(ui).clicked() {
                        dismiss_trans = true;
                    }
                },
            )
        });
        if open_trans {
            self.open_transparency_settings();
        }
        if dismiss_trans {
            self.trans_tip_dismissed = true;
            b.act("set\thide-trans-tip\t1");
        }

        #[cfg(target_os = "macos")]
        self.mac_permission_banners(ui, GAP);
    }

    /// macOS: the two permissions this Mac needs to be controlled, each with
    /// the way to its switch in System Settings, until both are on.
    #[cfg(target_os = "macos")]
    fn mac_permission_banners(&mut self, ui: &mut egui::Ui, gap: f32) {
        let (screen, input) = crate::macsys::host_permissions();
        let later = self.perm_later;
        let mut act = None;
        dev_reveal(ui, Id::new("card-perm-screen"), !screen && !later, gap, |ui| {
            banner(
                ui,
                Tint::Blue,
                Lead::Icon(ic::DESKTOP),
                tr(
                    "允许「录屏与系统录音」，别的设备才能看到这台 Mac 的画面、听到声音",
                    "Allow Screen & System Audio Recording so other devices can see and hear this Mac",
                ),
                |ui| {
                    if Btn::new(tr("去开启", "Open Settings")).look(Look::Primary).show(ui).clicked() {
                        act = Some("screen");
                    }
                    if Btn::new(tr("开了仍无效", "Still Off?")).look(Look::Ghost).show(ui).clicked() {
                        act = Some("reset");
                    }
                    if Btn::new(tr("以后", "Later")).look(Look::Ghost).show(ui).clicked() {
                        act = Some("later");
                    }
                },
            )
        });
        dev_reveal(ui, Id::new("card-perm-input"), !input && !later, gap, |ui| {
            banner(
                ui,
                Tint::Blue,
                Lead::Icon(ic::SHIELD),
                tr(
                    "允许「辅助功能」（新版系统叫「设备控制」），别的设备才能操作这台 Mac 的键盘鼠标",
                    "Allow Accessibility so other devices can use this Mac's keyboard and mouse",
                ),
                |ui| {
                    if Btn::new(tr("去开启", "Open Settings")).look(Look::Primary).show(ui).clicked() {
                        act = Some("input");
                    }
                    if Btn::new(tr("开了仍无效", "Still Off?")).look(Look::Ghost).show(ui).clicked() {
                        act = Some("reset");
                    }
                    if Btn::new(tr("以后", "Later")).look(Look::Ghost).show(ui).clicked() {
                        act = Some("later");
                    }
                },
            )
        });
        if !(screen && input) && !later {
            // The banners go away by themselves once the switches are on.
            ui.ctx().request_repaint_after(Duration::from_secs(2));
        }
        match act {
            Some("screen") => crate::macsys::ask_screen_recording(),
            Some("input") => crate::macsys::ask_accessibility(),
            Some("reset") => {
                crate::macsys::reset_permissions();
                if !screen {
                    crate::macsys::ask_screen_recording();
                } else {
                    crate::macsys::ask_accessibility();
                }
            }
            Some("later") => self.perm_later = true,
            _ => {}
        }
    }

    fn open_transparency_settings(&mut self) {
        let res = crate::doctor::open_shell_target("ms-settings:easeofaccess-visualeffects")
            .or_else(|_| crate::doctor::open_shell_target("ms-settings:personalization-colors"));
        if let Err(e) = res {
            let msg = if is_en() {
                format!("Could not open Windows Settings: {e:#}")
            } else {
                format!("无法打开 Windows 设置：{e:#}")
            };
            self.toast(Tone::Err, msg);
        }
    }

    fn devices(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        ui.scope(|ui| {
            // The demo's own spacing throughout (margins, `.gap18`, gaps of the grid).
            ui.spacing_mut().item_spacing.y = 0.0;
            self.dev_head(ui, snap);
            if !snap.codes.is_empty() {
                ui.add_space(10.0);
                self.dev_codes(ui, snap);
            }
            ui.add_space(20.0);
            self.banners(ui, snap);

            let sessions = self.b.sessions();
            let at_own_relay = snap.relays.iter().any(|r| r.state == "home");
            type Kind = (&'static str, &'static str, fn(&Dev) -> bool);
            let kinds: [Kind; 3] = [
                (tr("我的设备", "My Devices"), tr("连入本机免确认", "Auto-accept connections"), |d| d.listed && d.auto),
                (tr("信任设备", "Trusted Devices"), tr("连入本机需确认", "Ask before connecting"), |d| d.listed && !d.auto),
                (tr("临时设备", "Temporary Devices"), tr("关窗口后移除", "Removed when window closes"), |d| !d.listed),
            ];
            let mut any = false;
            for (title, note, is) in kinds {
                let ds: Vec<&Dev> = snap.devs.iter().filter(|d| is(d)).collect();
                if ds.is_empty() {
                    continue;
                }
                if any {
                    ui.add_space(22.0);
                }
                any = true;
                section_head(ui, title, Some(note));
                self.dev_grid(ui, &ds, &sessions, at_own_relay);
            }
            let empty = !any && !snap.me.is_empty();
            dev_enter(ui.ctx(), Id::new("dev-empty"), empty, 0.5);
            if empty {
                self.dev_empty(ui, snap.host_only);
            }
        });
    }

    /// `.head.devhead`: the title, the field for the other side's code and the
    /// split 「复制本机连接码 | QR」 capsule in one line, 38 high.
    fn dev_head(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        let c = pal();
        let ctx = ui.ctx().clone();
        let w = ui.available_width();
        let row = Rect::from_min_size(ui.cursor().min, vec2(w, 38.0));
        let title = dev_text(ui, tr("设备", "Devices"), 22.0, true, c.text);
        let title_w = title.size().x;
        ui.painter().galley(pos2(row.left(), row.center().y - title.size().y / 2.0), title, c.text);

        let enabled = !snap.me.is_empty();
        let fade = if enabled { 1.0 } else { 0.42 };
        let done = self.copied.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        if done {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        let main_label = if done {
            tr("已复制，1 小时内有效", "Copied (valid 1 hr)")
        } else {
            tr("复制本机连接码", "Copy Connection Code")
        };
        let label_g = dev_text(ui, main_label, 13.0, false, c.text);
        let main_w = (15.0 + 14.0 + 7.0 + label_g.size().x + 14.0).ceil();
        const SEP_W: f32 = 1.0;
        const QR_W: f32 = 39.0;
        let split_w = main_w + SEP_W + QR_W;
        let split_rect = Rect::from_min_size(pos2(row.right() - split_w, row.top()), vec2(split_w, 38.0));
        let main_rect = Rect::from_min_size(split_rect.min, vec2(main_w, 38.0));
        let qr_rect = Rect::from_min_size(pos2(split_rect.right() - QR_W, split_rect.top()), vec2(QR_W, 38.0));

        if let Some(q) = &mut self.qr {
            q.split_rect = split_rect;
        }

        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let main_id = Id::new("dev-copy");
        let qr_id = Id::new("dev-qr-toggle");
        let r_main = ui.interact(main_rect, main_id, sense);
        r_main.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, main_label));
        let r_qr = ui.interact(qr_rect, qr_id, sense);
        r_qr.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tr("显示二维码", "Show QR code")));

        let main_ht = dev_tween(&ctx, main_id.with("hot"), (enabled && r_main.hovered()) as u8 as f32, 0.18, dev_ease);
        let qr_ht = dev_tween(&ctx, qr_id.with("hot"), (enabled && r_qr.hovered()) as u8 as f32, 0.18, dev_ease);
        let qr_down = enabled && r_qr.is_pointer_button_down_on();
        let qr_scale = dev_tween(&ctx, qr_id.with("press"), if qr_down { 0.90 } else { 1.0 }, if qr_down { 0.08 } else { 0.35 }, dev_spring);
        let qr_open = self.qr.is_some();

        let p = ui.painter().clone();
        let light = theme::light();
        // Unified `.code-split` pill container.
        let (pill_bg, pill_stroke, pill_rim, sh_dy, sh_blur, sh_spread, sh_col) = if light {
            (rgba(0xffffff, 0.86), rgba(0x0f172a, 0.09), rgba(0xffffff, 0.95), 2.0, 8.0, -2.0, rgba(0x181e30, 0.12))
        } else {
            (rgba(0xffffff, 0.075), rgba(0xffffff, 0.11), rgba(0xffffff, 0.14), 4.0, 14.0, -4.0, rgba(0x000000, 0.45))
        };
        dev_shadow(&p, split_rect, 19.0, sh_dy, sh_blur, sh_spread, sh_col.gamma_multiply(fade));
        p.rect_filled(split_rect, 19.0, pill_bg.gamma_multiply(fade));

        // Left half (`split-main`) hover / copied background.
        let left_cr = CornerRadius { nw: 19, sw: 19, ne: 0, se: 0 };
        if done {
            p.rect_filled(main_rect, left_cr, c.green_tint);
        } else if main_ht > 0.0 {
            p.rect_filled(main_rect, left_cr, c.fill_hover.gamma_multiply(main_ht * fade));
        }

        // Right half (`split-qr`) active / hover background.
        let right_cr = CornerRadius { nw: 0, sw: 0, ne: 19, se: 19 };
        if qr_open {
            let open_bg = if c.tinted {
                c.av_tint
            } else if light {
                rgba(0x007aff, 0.14)
            } else {
                rgba(0x0a84ff, 0.22)
            };
            p.rect_filled(qr_rect, right_cr, open_bg);
        } else if qr_ht > 0.0 {
            p.rect_filled(qr_rect, right_cr, c.fill_hover.gamma_multiply(qr_ht * fade));
        }

        // Outer pill stroke, top specular rim, and vertical divider.
        p.rect_stroke(split_rect, 19.0, Stroke::new(1.0, pill_stroke.gamma_multiply(fade)), StrokeKind::Inside);
        dev_edge_light(&p, split_rect, 19.0, pill_rim.gamma_multiply(fade), true);
        let sep_x = main_rect.right() + 0.5;
        p.vline(sep_x, (split_rect.top() + 8.0)..=(split_rect.bottom() - 8.0), Stroke::new(1.0, c.sep.gamma_multiply(fade)));

        // Left half icon + label.
        let main_fg = if done { c.green } else { c.text.gamma_multiply(fade) };
        let main_g = dev_text(ui, main_label, 13.0, false, main_fg);
        let icon_center = pos2(main_rect.left() + 15.0 + 7.0, main_rect.center().y);
        let pop = if done { dev_spring(dev_enter(&ctx, main_id.with("pop"), true, 0.4)) } else { 1.0 };
        if !done {
            dev_enter(&ctx, main_id.with("pop"), false, 0.4);
        }
        let icon_ch = if done { ic::CHECK } else { ic::COPY };
        let mark = dev_mark(ui);
        dev_glyph(&p, icon_center, icon_ch, 14.0, main_fg.gamma_multiply(pop.clamp(0.0, 1.0)), (-30.0f32 * (1.0 - pop)).to_radians());
        dev_transform_since(ui, mark, dev_scale_about(icon_center, 0.3 + 0.7 * pop), false);
        p.galley(pos2(main_rect.left() + 15.0 + 14.0 + 7.0, main_rect.center().y - main_g.size().y / 2.0), main_g, main_fg);

        // Right half vector QR icon.
        let qr_fg = if qr_open {
            c.accent_text
        } else {
            c.text2.lerp_to_gamma(c.text, qr_ht).gamma_multiply(fade)
        };
        paint_qr_icon(&p, qr_rect.center(), 16.0 * qr_scale, qr_fg);

        let r_main = if enabled { r_main.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r_main };
        let r_qr = if enabled { r_qr.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r_qr };

        if !done && r_main.clicked() {
            match self.b.request("code") {
                Ok(code) => {
                    ctx.copy_text(code.clone());
                    self.copied = Some(Instant::now());
                    if let Some(q) = &mut self.qr
                        && let Some(matrix) = qr::QrCode::encode(&code)
                    {
                        q.code = code;
                        q.matrix = matrix;
                        q.fresh_at = Instant::now();
                        q.copied_text_at = None;
                        q.copied_img_at = None;
                        q.seen_in_snap = false;
                    }
                }
                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
            }
        }
        if r_qr.clicked() {
            if self.qr.is_some() {
                self.qr = None;
            } else {
                let code_res = snap
                    .codes
                    .iter()
                    .rev()
                    .find(|c| !c.text.is_empty())
                    .map(|c| Ok(c.text.clone()))
                    .unwrap_or_else(|| self.b.request("code"));
                match code_res {
                    Ok(code) => match qr::QrCode::encode(&code) {
                        Some(matrix) => {
                            let now = Instant::now();
                            self.qr = Some(QrPop {
                                code,
                                matrix,
                                split_rect,
                                opened_at: now,
                                fresh_at: now,
                                copied_text_at: None,
                                copied_img_at: None,
                                seen_in_snap: false,
                                just_opened: true,
                            });
                        }
                        None => self.toast(Tone::Err, tr("连接码过长，无法生成二维码", "Connection code is too long for a QR code")),
                    },
                    Err(e) => self.toast(Tone::Err, format!("{e:#}")),
                }
            }
        }

        dev_hover_tip(
            &ctx,
            Id::new("dev-copy-tip"),
            &r_main,
            tr("一次性有效（1 小时），对方连入时会弹窗等你允许", "Single-use (valid 1 hr); prompts for approval when peer connects"),
        );
        if self.qr.is_none() {
            dev_hover_tip(
                &ctx,
                Id::new("dev-qr-tip"),
                &r_qr,
                tr("显示二维码，手机扫码或复制发给好友", "Show QR code to scan or share as image"),
            );
        }
        if !snap.host_only {
            let field = Rect::from_min_max(pos2(row.left() + title_w + 14.0, row.top()), pos2(split_rect.left() - 14.0, row.bottom()));
            self.connect_field(ui, field);
        }
        ui.advance_cursor_after_rect(row);
    }

    /// `.qr-pop`: frosted Liquid Glass popover showing this PC's scannable QR code,
    /// single-use refresh, copy same text code, and copy QR share card image.
    fn qr_popover(&mut self, ctx: &egui::Context, snap: &Snap) {
        let Some(q) = &mut self.qr else { return };
        if self.page != Page::Devices {
            self.qr = None;
            return;
        }
        let present = snap.codes.iter().any(|c| c.text == q.code);
        if present {
            q.seen_in_snap = true;
        } else if q.seen_in_snap || q.fresh_at.elapsed() > Duration::from_secs(2) {
            self.qr = None;
            return;
        }

        let open_age = q.opened_at.elapsed().as_secs_f32();
        let fresh_age = q.fresh_at.elapsed().as_secs_f32();
        let txt_ok = q.copied_text_at.is_some_and(|t| t.elapsed() < Duration::from_millis(1700));
        let img_ok = q.copied_img_at.is_some_and(|t| t.elapsed() < Duration::from_millis(1700));
        if open_age < 0.34 || fresh_age < 0.36 {
            ctx.request_repaint();
        } else if txt_ok || img_ok {
            ctx.request_repaint_after(Duration::from_millis(150));
        }

        let pop_w = 288.0f32;
        let screen = ctx.content_rect();
        let split_rect = q.split_rect;
        let left = (split_rect.right() - pop_w).clamp(16.0, (screen.right() - pop_w - 12.0).max(16.0));
        let top = (split_rect.bottom() + 10.0).clamp(host::CAPTION_H + 8.0, (screen.bottom() - 376.0).max(host::CAPTION_H + 8.0));
        let c = pal();
        let light = theme::light();
        let self_name = if snap.name.is_empty() { tr("本机", "This PC") } else { snap.name.as_str() };
        let short_code = short_qr_code(&q.code);
        let full_code = q.code.clone();
        let matrix = q.matrix.clone();
        let just_opened = std::mem::replace(&mut q.just_opened, false);

        let e_in = dev_spring_soft((open_age / 0.32).min(1.0));
        let alpha = (open_age / 0.16).min(1.0);
        let fresh_k = dev_ease((fresh_age / 0.34).min(1.0));
        let qr_alpha = 0.30 + 0.70 * fresh_k;
        let qr_scale = 0.95 + 0.05 * fresh_k;

        let mut act_close = false;
        let mut act_refresh = false;
        let mut act_copy_text = false;
        let mut act_copy_img = false;

        let shown = egui::Area::new(Id::new("qr-pop"))
            .order(Order::Foreground)
            .fixed_pos(pos2(left, top))
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                let bg_slot = ui.painter().add(egui::Shape::Noop);
                let inner_w = pop_w - 30.0;
                let frame = Frame::new().inner_margin(Margin { left: 15, right: 15, top: 14, bottom: 12 }).show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    // 1. Header: title + subtitle on left, 26×26 circular close button on right.
                    let hd_rect = Rect::from_min_size(ui.cursor().min, vec2(inner_w, 36.0));
                    let close_rect = Rect::from_min_size(pos2(hd_rect.right() - 26.0, hd_rect.top()), Vec2::splat(26.0));
                    let r_close = ui.interact(close_rect, Id::new("qr-close"), Sense::click());
                    r_close.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tr("关闭", "Close")));
                    let close_ht = dev_tween(ctx, Id::new("qr-close-ht"), r_close.hovered() as u8 as f32, 0.15, dev_ease);
                    let p = ui.painter().clone();
                    p.circle_filled(close_rect.center(), 13.0, c.fill.lerp_to_gamma(c.fill_hover, close_ht));
                    paint_close_x(&p, close_rect.center(), 11.0, c.text2.lerp_to_gamma(c.text, close_ht));
                    if r_close.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        act_close = true;
                    }

                    let title_g = dev_text(ui, tr("扫码连接这台电脑", "Scan to Connect"), 14.5, true, c.text);
                    p.galley(hd_rect.min, title_g, c.text);
                    let sub_y = hd_rect.top() + 22.0;
                    p.circle_filled(pos2(hd_rect.left() + 3.0, sub_y + 6.5), 3.0, c.green);
                    let sub_txt = format!("{self_name} · {}", tr("一次性 · 1 小时有效", "Single-use · 1 hr"));
                    let mut sub_job = LayoutJob::default();
                    sub_job.append(&sub_txt, 0.0, TextFormat { font_id: font(11.5), color: c.text2, ..Default::default() });
                    sub_job.wrap.max_width = (close_rect.left() - hd_rect.left() - 18.0).max(40.0);
                    sub_job.wrap.max_rows = 1;
                    let sub_g = p.layout_job(sub_job);
                    p.galley(pos2(hd_rect.left() + 11.0, sub_y), sub_g, c.text2);
                    ui.advance_cursor_after_rect(hd_rect);

                    ui.add_space(12.0);

                    // 2. Centered 186×186 white rounded QR stage.
                    let stage_row = Rect::from_min_size(ui.cursor().min, vec2(inner_w, 186.0));
                    let stage = Rect::from_center_size(stage_row.center(), Vec2::splat(186.0));
                    let p = ui.painter().clone();
                    dev_shadow(&p, stage, 17.0, 8.0, 22.0, -10.0, rgba(0x0f172a, 0.22));
                    p.rect_filled(stage, 17.0, Color32::WHITE);
                    p.rect_stroke(stage, 17.0, Stroke::new(1.0, rgba(0x0f172a, 0.06)), StrokeKind::Inside);
                    let qr_inner = stage.shrink(9.0);
                    let qr_mark = dev_mark(ui);
                    paint_qr_matrix(&p, qr_inner, &matrix, qr_alpha);
                    if qr_scale < 0.999 {
                        dev_transform_since(ui, qr_mark, dev_scale_about(qr_inner.center(), qr_scale), false);
                    }
                    ui.advance_cursor_after_rect(stage_row);

                    ui.add_space(10.0);

                    // 3. Monospace code pill + 「换一码」 button.
                    let pill_rect = Rect::from_min_size(ui.cursor().min, vec2(inner_w, 34.0));
                    let p = ui.painter().clone();
                    p.rect_filled(pill_rect, 10.0, c.field);
                    p.rect_stroke(pill_rect, 10.0, Stroke::new(1.0, c.sep), StrokeKind::Inside);

                    let ref_label = tr("换一码", "Refresh");
                    let ref_g = dev_text(ui, ref_label, 11.0, false, c.text2);
                    let ref_w = (8.0 + 12.0 + 4.0 + ref_g.size().x + 8.0).ceil();
                    let ref_rect = Rect::from_min_size(pos2(pill_rect.right() - 6.0 - ref_w, pill_rect.center().y - 12.0), vec2(ref_w, 24.0));
                    let r_ref = ui.interact(ref_rect, Id::new("qr-refresh"), Sense::click());
                    r_ref.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, ref_label));
                    let ref_ht = dev_tween(ctx, Id::new("qr-ref-ht"), r_ref.hovered() as u8 as f32, 0.15, dev_ease);
                    p.rect_filled(ref_rect, 7.0, c.fill.lerp_to_gamma(c.fill_hover, ref_ht));
                    let ref_fg = c.text2.lerp_to_gamma(c.text, ref_ht);
                    dev_glyph(&p, pos2(ref_rect.left() + 8.0 + 6.0, ref_rect.center().y), ic::REFRESH, 11.5, ref_fg, 0.0);
                    let ref_g = dev_text(ui, ref_label, 11.0, false, ref_fg);
                    p.galley(pos2(ref_rect.left() + 8.0 + 12.0 + 4.0, ref_rect.center().y - ref_g.size().y / 2.0), ref_g, ref_fg);
                    if r_ref.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        act_refresh = true;
                    }

                    let code_rect = Rect::from_min_max(pos2(pill_rect.left() + 10.0, pill_rect.top()), pos2(ref_rect.left() - 6.0, pill_rect.bottom()));
                    let mut code_job = LayoutJob::default();
                    code_job.append(
                        &short_code,
                        0.0,
                        TextFormat { font_id: FontId::monospace(11.5), color: c.text2, ..Default::default() },
                    );
                    code_job.wrap.max_width = code_rect.width().max(20.0);
                    code_job.wrap.max_rows = 1;
                    let code_g = p.layout_job(code_job);
                    p.galley(pos2(code_rect.left(), code_rect.center().y - code_g.size().y / 2.0), code_g, c.text2);
                    ui.interact(code_rect, Id::new("qr-code-text"), Sense::hover()).on_hover_text(&full_code);
                    ui.advance_cursor_after_rect(pill_rect);

                    ui.add_space(10.0);

                    // 4. Action buttons: 「复制文字码」 (secondary) & 「复制二维码图」 (primary).
                    let acts_rect = Rect::from_min_size(ui.cursor().min, vec2(inner_w, 34.0));
                    let bw = ((inner_w - 8.0) * 0.5).floor();
                    let b_txt_rect = Rect::from_min_size(acts_rect.min, vec2(bw, 34.0));
                    let b_img_rect = Rect::from_min_size(pos2(acts_rect.right() - bw, acts_rect.top()), vec2(bw, 34.0));

                    let r_txt = ui.interact(b_txt_rect, Id::new("qr-copy-txt"), Sense::click());
                    let r_img = ui.interact(b_img_rect, Id::new("qr-copy-img"), Sense::click());
                    let txt_ht = dev_tween(ctx, Id::new("qr-txt-ht"), r_txt.hovered() as u8 as f32, 0.15, dev_ease);
                    let img_ht = dev_tween(ctx, Id::new("qr-img-ht"), r_img.hovered() as u8 as f32, 0.15, dev_ease);

                    let p = ui.painter().clone();
                    // Secondary button: 复制文字码
                    p.rect_filled(b_txt_rect, 11.0, c.fill.lerp_to_gamma(c.fill_hover, txt_ht));
                    p.rect_stroke(b_txt_rect, 11.0, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
                    let txt_lbl = if txt_ok { tr("已复制", "Copied") } else { tr("复制文字码", "Copy Text") };
                    let txt_fg = if txt_ok { c.green } else { c.text };
                    let txt_g = dev_text(ui, txt_lbl, 12.5, true, txt_fg);
                    let txt_x = b_txt_rect.center().x - (14.0 + 6.0 + txt_g.size().x) * 0.5;
                    dev_glyph(&p, pos2(txt_x + 7.0, b_txt_rect.center().y), if txt_ok { ic::CHECK } else { ic::COPY }, 13.0, txt_fg, 0.0);
                    p.galley(pos2(txt_x + 20.0, b_txt_rect.center().y - txt_g.size().y * 0.5), txt_g, txt_fg);
                    if r_txt.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        act_copy_text = true;
                    }

                    // Primary monochrome button: 复制二维码图
                    let (pri_bg, pri_fg) = if light {
                        (dev_bright(hex(0x1f1f1f), 1.0 + 0.12 * img_ht), Color32::WHITE)
                    } else {
                        (dev_bright(hex(0xf2f2f4), 1.0 - 0.07 * img_ht), hex(0x16171b))
                    };
                    p.rect_filled(b_img_rect, 11.0, pri_bg);
                    let img_lbl = if img_ok { tr("已复制图", "Copied") } else { tr("复制二维码图", "Copy Image") };
                    let img_fg = if img_ok { c.green } else { pri_fg };
                    let img_g = dev_text(ui, img_lbl, 12.5, true, img_fg);
                    let img_x = b_img_rect.center().x - (14.0 + 6.0 + img_g.size().x) * 0.5;
                    if img_ok {
                        dev_glyph(&p, pos2(img_x + 7.0, b_img_rect.center().y), ic::CHECK, 13.0, img_fg, 0.0);
                    } else {
                        paint_img_icon(&p, pos2(img_x + 7.0, b_img_rect.center().y), 14.0, img_fg);
                    }
                    p.galley(pos2(img_x + 20.0, b_img_rect.center().y - img_g.size().y * 0.5), img_g, img_fg);
                    if r_img.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        act_copy_img = true;
                    }
                    ui.advance_cursor_after_rect(acts_rect);

                    ui.add_space(9.0);

                    // 5. Footer hint.
                    let foot_txt = tr("对方连入时仍需你确认 · 可在下方随时撤销", "Still asks for approval · Revoke anytime below");
                    let foot_g = dev_text(ui, foot_txt, 11.0, false, c.text3);
                    let foot_rect = Rect::from_min_size(ui.cursor().min, vec2(inner_w, foot_g.size().y));
                    ui.painter().galley(pos2(foot_rect.center().x - foot_g.size().x * 0.5, foot_rect.top()), foot_g, c.text3);
                    ui.advance_cursor_after_rect(foot_rect);
                });

                // Paint `.qr-pop` Liquid Glass backdrop + dual shadows + specular top rim.
                let rect = frame.response.rect;
                let (far_sh, near_sh, bg_top, bg_bot, border_col, rim_col) = if light {
                    (
                        w_shadow(rect, 22.0, WShadow::outer(0.0, 20.0, 52.0, -12.0, rgba(0x121c34, 0.24))),
                        w_shadow(rect, 22.0, WShadow::outer(0.0, 4.0, 14.0, -4.0, rgba(0x121c34, 0.10))),
                        rgba(0xffffff, 0.97),
                        rgba(0xf5f7fc, 0.96),
                        rgba(0x0f172a, 0.09),
                        rgba(0xffffff, 0.98),
                    )
                } else {
                    (
                        w_shadow(rect, 22.0, WShadow::outer(0.0, 22.0, 58.0, -12.0, rgba(0x000000, 0.68))),
                        w_shadow(rect, 22.0, WShadow::outer(0.0, 4.0, 16.0, -4.0, rgba(0x000000, 0.36))),
                        rgba(0x232631, 0.97),
                        rgba(0x171922, 0.96),
                        rgba(0xffffff, 0.13),
                        rgba(0xffffff, 0.20),
                    )
                };
                // Subtle gradient glass body via 2-step layered fill + top rim.
                let mut shapes = vec![far_sh, near_sh];
                shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(
                    rect,
                    22.0,
                    bg_bot,
                    Stroke::NONE,
                    StrokeKind::Inside,
                )));
                shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(
                    rect,
                    22.0,
                    bg_top.gamma_multiply(0.55),
                    Stroke::new(1.0, border_col),
                    StrokeKind::Inside,
                )));
                shapes.push(chrome_top_light(rect, 22.0, rim_col));
                ui.painter().set(bg_slot, egui::Shape::Vec(shapes));
                rect
            });

        let pop_rect = shown.inner;
        let s = 0.92 + 0.08 * e_in;
        let anchor_origin = pos2(pop_rect.right(), pop_rect.top());
        let xform = if open_age >= 0.34 {
            egui::emath::TSTransform::IDENTITY
        } else {
            egui::emath::TSTransform::from_translation(vec2(0.0, -6.0 * (1.0 - e_in))) * dev_scale_about(anchor_origin, s)
        };
        ctx.set_transform_layer(shown.response.layer_id, xform);

        // Outside-click dismiss (ignore the split capsule so toggling or re-copying works smoothly).
        if !just_opened && ctx.input(|i| i.pointer.primary_clicked()) {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
                && !pop_rect.contains(pos)
                && !split_rect.expand(2.0).contains(pos)
            {
                act_close = true;
            }
        }

        if act_close {
            self.qr = None;
            return;
        }
        if act_refresh {
            match self.b.request("code") {
                Ok(code) => match qr::QrCode::encode(&code) {
                    Some(matrix) => {
                        if let Some(q) = &mut self.qr {
                            q.code = code;
                            q.matrix = matrix;
                            q.fresh_at = Instant::now();
                            q.copied_text_at = None;
                            q.copied_img_at = None;
                            q.seen_in_snap = false;
                        }
                        self.toast(Tone::Info, tr("已刷新为新的一次性二维码", "Generated a fresh single-use QR code"));
                    }
                    None => self.toast(Tone::Err, tr("连接码过长，无法生成二维码", "Connection code is too long for a QR code")),
                },
                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
            }
        } else if act_copy_text {
            ctx.copy_text(full_code);
            if let Some(q) = &mut self.qr {
                q.copied_text_at = Some(Instant::now());
            }
            self.toast(Tone::Ok, tr("已复制同一枚文字连接码（未重复生成）", "Copied the exact same text code"));
        } else if act_copy_img {
            let caption = tr("Remote Control · 扫码连接", "Remote Control · Scan to Connect");
            let img = matrix.to_share_image(caption);
            match crate::clipboard::copy_image(self.hwnd, &img) {
                Ok(()) => {
                    if let Some(q) = &mut self.qr {
                        q.copied_img_at = Some(Instant::now());
                    }
                    self.toast(
                        Tone::Ok,
                        tr("已复制二维码图片，可直接 Ctrl+V 发到微信 / QQ", "QR image copied — paste directly into chat"),
                    );
                }
                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
            }
        }
    }

    /// `.codes`: the codes copied and not used yet, each with 撤销.
    fn dev_codes(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        let c = pal();
        let w = ui.available_width();
        let top = ui.cursor().min;
        let right = top.x + w;
        let (mut x, mut y) = (top.x, top.y);
        let label = dev_text(
            ui,
            tr("未使用的连接码（对端连入时需确认）", "Unused connection codes (you'll be asked before connecting)"),
            12.0,
            false,
            c.text2,
        );
        let lw = label.size().x;
        ui.painter().galley(pos2(x, y + 14.0 - label.size().y / 2.0), label, c.text2);
        x += lw + 6.0;
        for code in &snap.codes {
            let age = ago(code.age_s);
            let text = if is_en() { format!("Copied {age}") } else { format!("{age}复制") };
            let acc = if is_en() { format!("Revoke connection code copied {age}") } else { format!("撤销 {age}复制的连接码") };
            let g = dev_text(ui, &text, 12.0, false, c.text);
            let btn = DevBtn::new(tr("撤销", "Revoke"), DevLook::Ghost, 22.0, 12.0, 9.0).name(acc);
            let cw = 12.0 + g.size().x + 4.0 + btn.width(ui) + 3.0;
            if x + cw > right && x > top.x {
                x = top.x;
                y += 28.0 + 6.0;
            }
            let chip = Rect::from_min_size(pos2(x, y), vec2(cw, 28.0));
            let p = ui.painter();
            p.rect_filled(chip, 14.0, c.card);
            p.rect_stroke(chip, 14.0, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
            p.galley(pos2(chip.left() + 12.0, chip.center().y - g.size().y / 2.0), g, c.text);
            if btn.show_at(ui, Id::new(("dev-revoke", &code.token)), chip.right() - 3.0, chip.center().y).clicked() {
                if self.qr.as_ref().is_some_and(|q| !code.text.is_empty() && q.code == code.text) {
                    self.qr = None;
                }
                self.b.act(&format!("revoke\t{}", code.token));
                self.toast(Tone::Info, tr("已撤销，该连接码已失效", "Revoked — this connection code can no longer be used"));
            }
            x += cw + 6.0;
        }
        ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(right, y + 28.0)));
    }

    /// A section's cards (`.group.devs`): as many columns of at least 268 as
    /// fit, 8 apart; why a device cannot connect opens across the whole
    /// width under its row.
    fn dev_grid(
        &mut self,
        ui: &mut egui::Ui,
        ds: &[&Dev],
        sessions: &std::collections::BTreeMap<EndpointId, (String, SessionInfo)>,
        at_own_relay: bool,
    ) {
        let w = ui.available_width();
        let cols = (((w + DEV_GAP) / (DEV_CARD_MIN + DEV_GAP)).floor() as usize).max(1);
        let cw = (w - DEV_GAP * (cols - 1) as f32) / cols as f32;
        let top = ui.cursor().min;
        let (mut y, mut col) = (top.y, 0usize);
        for d in ds {
            let rect = Rect::from_min_size(pos2(top.x + col as f32 * (cw + DEV_GAP), y), vec2(cw, ROW_HEIGHT));
            self.row(ui, d, sessions.get(&d.id).map(|(_, info)| *info), rect);
            col += 1;
            if col == cols {
                col = 0;
                y += ROW_HEIGHT + DEV_GAP;
            }
            let why_id = Id::new(("dev-why", d.id));
            if d.status == Status::Unreachable && self.why == Some(d.id) {
                if col != 0 {
                    col = 0;
                    y += ROW_HEIGHT + DEV_GAP;
                }
                // `margin-top: -2px`: 6 under the row above.
                let h = self.dev_why(ui, d, pos2(top.x, y - 2.0), w, at_own_relay);
                y += h - 2.0 + DEV_GAP;
            } else {
                dev_enter(ui.ctx(), why_id, false, 0.35);
            }
        }
        let bottom = if col == 0 { y - DEV_GAP } else { y + ROW_HEIGHT };
        ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(top.x + w, bottom.max(top.y))));
    }

    /// `.why`: why a device cannot connect, and what to do about it.
    fn dev_why(&mut self, ui: &mut egui::Ui, d: &Dev, top: Pos2, w: f32, at_own_relay: bool) -> f32 {
        let ctx = ui.ctx().clone();
        let id = Id::new(("dev-why", d.id));
        // `slide-down .35s --ease-out`.
        let e = dev_ease_out(dev_enter(&ctx, id, true, 0.35));
        let c = pal();
        let why = if at_own_relay {
            tr(
                "对端无法连接至您的自建中转，也无法建立直连，可能是对端网络无法连接至中转服务器。",
                "The remote device cannot reach your private relay or establish a direct connection. Its network may be blocking access to the relay.",
            )
        } else {
            tr(
                "两台设备之间无法直连，通常由网络限制所致。可尝试启用路由器 IPv6，或在设置中配置自建中转。",
                "Cannot establish a direct connection, usually due to NAT/firewall restrictions. Try enabling IPv6 on your router or adding a private relay in Settings.",
            )
        };
        let g = ui.painter().layout(why.to_string(), font(13.0), c.text2, w - 32.0);
        let gh = g.size().y;
        let h = 12.0 + gh + 10.0 + 32.0 + 14.0;
        let rect = Rect::from_min_size(top, vec2(w, h));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        child.multiply_opacity(e);
        let mark = dev_mark(&child);
        let p = child.painter().clone();
        let (dy, blur, spread, sh) = dev_sh_sm();
        dev_shadow(&p, rect, DEV_RADIUS, dy, blur, spread, sh);
        p.rect_filled(rect, DEV_RADIUS, c.card);
        p.rect_stroke(rect, DEV_RADIUS, Stroke::new(1.0, c.amber_tint), StrokeKind::Inside);
        p.galley(pos2(rect.left() + 16.0, rect.top() + 12.0), g, c.text2);
        let by = rect.top() + 12.0 + gh + 10.0 + 16.0;
        let mut bx = rect.left() + 16.0;
        let mut next = |child: &mut egui::Ui, b: DevBtn, key: &str| {
            let bw = b.width(child);
            let r = b.show_at(child, id.with(key), bx + bw, by);
            bx += bw + 8.0;
            r.clicked()
        };
        let retry = next(&mut child, DevBtn::new(tr("重试", "Retry"), DevLook::Normal, 32.0, 13.0, 14.0), "retry");
        let check = next(
            &mut child,
            DevBtn::new(tr("检测网络", "Check Network"), DevLook::Primary, 32.0, 13.0, 14.0).icon(ic::BOLT),
            "check",
        );
        let to_settings = next(&mut child, DevBtn::new(tr("去设置", "Go to Settings"), DevLook::Normal, 32.0, 13.0, 14.0), "settings");
        dev_transform_since(&child, mark, egui::emath::TSTransform::from_translation(vec2(0.0, -8.0 * (1.0 - e))), false);
        if retry {
            self.b.act(&format!("retry\t{}", d.id));
        }
        if check {
            self.why = None;
            let snap = self.b.snap();
            self.jump_settings(SettingsTarget::NetCheck);
            self.start_net_check(&ctx, &snap, None, None);
        } else if to_settings {
            self.why = None;
            self.jump_settings(SettingsTarget::Relays);
        }
        h
    }

    /// `.empty`: no devices yet, rising into place (`rise .5s --ease-out`).
    fn dev_empty(&self, ui: &mut egui::Ui, host_only: bool) {
        let e = dev_ease_out(dev_enter(ui.ctx(), Id::new("dev-empty"), true, 0.5));
        let c = pal();
        let w = ui.available_width();
        let top = ui.cursor().min;
        let hint = if host_only {
            tr(
                "同一局域网会自动出现；跨网请复制连接码发给对方",
                "Devices on the same LAN appear automatically; across networks, copy your code and send it",
            )
        } else {
            tr(
                "同一局域网会自动出现；跨网请复制连接码发给对方，或贴到上方",
                "LAN devices appear automatically; across networks, copy your connection code or paste one above.",
            )
        };
        let title = dev_text(ui, tr("还没有设备", "No devices yet"), 16.0, true, c.text);
        let desc = ui.painter().layout(hint.to_string(), font(12.5), c.text2, w - 40.0);
        let (th, dh) = (title.size().y, desc.size().y);
        let h = 70.0 + 66.0 + 14.0 + th + 4.0 + dh + 70.0;
        let area = Rect::from_min_size(top, vec2(w, h));
        let mut child = ui.new_child(UiBuilder::new().max_rect(area));
        child.multiply_opacity(e);
        let mark = dev_mark(&child);
        let p = child.painter().clone();
        let cx = area.center().x;
        let icon = Rect::from_center_size(pos2(cx, top.y + 70.0 + 33.0), Vec2::splat(66.0));
        p.rect_filled(icon, 22.0, c.fill);
        dev_glyph(&p, icon.center(), ic::DEVICES, 30.0, c.text2, 0.0);
        let y = icon.bottom() + 14.0;
        p.galley(pos2(cx - title.size().x / 2.0, y), title, c.text);
        p.galley(pos2(cx - desc.size().x / 2.0, y + th + 4.0), desc, c.text2);
        dev_transform_since(&child, mark, egui::emath::TSTransform::from_translation(vec2(0.0, 12.0 * (1.0 - e))), false);
        ui.advance_cursor_after_rect(area);
    }

    /// Where the other side's connection code goes (`.connect`, a 38 high
    /// pill): a code goes in as soon as it is pasted (or typed whole).
    fn connect_field(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let id = Id::new("connect");
        let ctx = ui.ctx().clone();
        let c = pal();
        let focused = ui.memory(|m| m.has_focus(id));
        let hovered = ui.rect_contains_pointer(rect);
        let bg_t = dev_tween(&ctx, id.with("bg"), (focused || hovered) as u8 as f32, 0.3, dev_ease);
        // Its shadows change from two inset ones to a ring and a glow: CSS
        // cannot blend those lists, so they swap halfway through the 0.3 s.
        let ring = dev_tween(&ctx, id.with("ring"), focused as u8 as f32, 0.3, dev_ease) >= 0.5;
        let r = rect.height() / 2.0;
        let p = ui.painter().clone();
        let back = ui.interact(rect, id.with("back"), Sense::click());
        if ring {
            dev_shadow(&p, rect, r, 12.0, 30.0, -10.0, dev_glow());
            p.rect_stroke(rect.expand(2.5), r + 2.5, Stroke::new(5.0, dev_tint(false)), StrokeKind::Middle);
        }
        p.rect_filled(rect, r, c.field.lerp_to_gamma(c.field_focus, bg_t));
        if ring {
            p.rect_stroke(rect, r, Stroke::new(1.5, dev_blue()), StrokeKind::Inside);
        } else {
            dev_inset_shadow(&p, rect, r, 2.0, 4.0, rgba(0x000000, 0.08));
            p.rect_stroke(rect, r, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
        }
        // The link icon turns and grows a little with the focus (`--spring`).
        let turn = dev_tween(&ctx, id.with("turn"), focused as u8 as f32, 0.45, dev_spring);
        let tint = dev_tween(&ctx, id.with("tint"), focused as u8 as f32, 0.2, dev_css_ease);
        let at = pos2(rect.left() + 14.0 + 8.0, rect.center().y);
        let mark = dev_mark(ui);
        dev_glyph(&p, at, ic::LINK, 16.0, c.text3.lerp_to_gamma(dev_blue_text(), tint), (-20.0 * turn).to_radians());
        dev_transform_since(ui, mark, dev_scale_about(at, 1.0 + 0.1 * turn), false);

        let empty = self.paste.trim().is_empty();
        let add = DevBtn::new(tr("添加", "Add"), DevLook::Soft, 32.0, 12.5, 14.0);
        let add_w = if empty { 0.0 } else { add.width(ui) + 8.0 };
        let input = Rect::from_min_max(pos2(at.x + 8.0 + 8.0, rect.top()), pos2(rect.right() - 3.0 - add_w, rect.bottom()));
        let mut submit = None;
        let ph = dev_tween(&ctx, id.with("ph"), if focused { 0.45 } else { 1.0 }, 0.2, dev_css_ease);
        let mut child = ui.new_child(UiBuilder::new().max_rect(input).layout(Layout::left_to_right(Align::Center)));
        let e = child.add(
            TextEdit::singleline(&mut self.paste)
                .id(id)
                .frame(Frame::NONE)
                .font(font(13.5))
                .text_color(c.text)
                .margin(Margin::ZERO)
                .desired_width(input.width())
                .hint_text(
                    RichText::new(tr("粘贴对方连接码，加入设备列表", "Paste peer connection code to add device"))
                        .color(c.text3.gamma_multiply(ph)),
                ),
        );
        if e.changed() && ConnCode::find(&self.paste).is_some() {
            submit = Some(self.paste.clone());
        }
        if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.paste.trim().is_empty() {
            submit = Some(self.paste.clone());
        }
        // 添加 pops in once there is something to add (`btn-swap .4s --spring`).
        let pop = dev_enter(&ctx, id.with("add"), !empty, 0.4);
        if !empty {
            let k = dev_spring(pop);
            let mut slot = ui.new_child(UiBuilder::new().max_rect(rect));
            slot.multiply_opacity(k.clamp(0.0, 1.0));
            let mark = dev_mark(&slot);
            let r = add.show_at(&mut slot, id.with("add-btn"), rect.right() - 3.0, rect.center().y);
            dev_transform_since(&slot, mark, dev_scale_about(r.rect.center(), 0.7 + 0.3 * k), false);
            if r.clicked() {
                submit = Some(self.paste.clone());
            }
        }
        if back.clicked() && submit.is_none() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if back.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Text);
        }
        if let Some(t) = submit {
            self.submit_code(&t);
        }
    }

    /// One device's card (`.group.devs > .row`): its picture with a dot for
    /// its status, its name and what is going on, and on the right what can
    /// be done: buttons when there is something to answer, else 「控制」 and
    /// 「…」 showing while the pointer is on it. A click does what the card
    /// is for (control, or why it cannot connect); a right click opens the
    /// same menu as 「…」.
    fn row(&mut self, ui: &mut egui::Ui, d: &Dev, session: Option<SessionInfo>, rect: Rect) {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Tap {
            Control,
            Why,
            Phone,
            Offline,
            Nothing,
        }
        #[derive(Clone, Copy)]
        enum Act {
            Agree,
            Decline,
            Cancel,
            CancelRemember,
            Remember,
        }
        let ctx = ui.ctx().clone();
        let id = Id::new(("dev-card", d.id));
        let state = session.map(|s| s.state);
        if state == Some(SessionState::Waiting) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let online = matches!(d.status, Status::Online { .. });
        let unreachable = d.status == Status::Unreachable;
        let asked = d.ask == Ask::In;
        let renaming = self.renaming.as_ref().is_some_and(|(rid, _)| *rid == d.id);
        // A session that was up and connects again is reconnecting (`view.rs`
        // says `connecting` again after a drop or a route switch): the card
        // stays green.
        let up = matches!(state, Some(SessionState::Connected | SessionState::Paused));
        let was_up: bool = ctx.data(|m| m.get_temp(id.with("up"))).unwrap_or(false);
        let reconnecting = was_up && state == Some(SessionState::Connecting);
        let ctl = up || reconnecting;
        ctx.data_mut(|m| m.insert_temp(id.with("up"), ctl));
        let tap = if renaming || session.is_some() || asked || d.ask == Ask::Out {
            Tap::Nothing
        } else if unreachable {
            Tap::Why
        } else if d.phone {
            Tap::Phone
        } else if d.status == Status::Offline {
            Tap::Offline
        } else if online && !self.host_only {
            Tap::Control
        } else {
            Tap::Nothing
        };

        let card = ui.interact(rect, id, Sense::click());
        card.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &d.name));
        if self.scroll_to_dev == Some(d.id) {
            self.scroll_to_dev = None;
            ui.scroll_to_rect(rect, Some(Align::Center));
        }
        let more_id = id.with("more");
        let menu_open = egui::Popup::is_id_open(&ctx, more_id.with("popup")) || egui::Popup::is_id_open(&ctx, id.with("popup"));
        // `:hover` (also over the card's buttons); `:focus-within` keeps 「…」.
        let hot = ui.rect_contains_pointer(rect);
        let shown = hot || menu_open || renaming;
        let pointer = if hot { ctx.pointer_latest_pos() } else { None };
        let c = pal();
        let flash = self.dev_highlight(&ctx, d.id);
        let lit = |col: Color32| dev_bright(col, 1.0 + 0.3 * flash);
        let bg_t = dev_tween(&ctx, id.with("bg"), hot as u8 as f32, 0.2, dev_ease);
        let av_s = dev_tween(&ctx, id.with("av"), if hot { 1.06 } else { 1.0 }, 0.5, dev_spring);
        let down = tap == Tap::Control && card.is_pointer_button_down_on();
        let press = dev_tween(&ctx, id.with("press"), if down { 0.975 } else { 1.0 }, if down { 0.08 } else { 0.5 }, dev_spring);

        let start = dev_mark(ui);
        let p = ui.painter().clone();
        let (dy, blur, spread, sh) = dev_sh_sm();
        dev_shadow(&p, rect, DEV_RADIUS, dy, blur, spread, sh);
        // Smooth left ↔ right warm wave for an asking card (~2.4 s full sway).
        let ask_sway = if asked {
            let phase = (ctx.input(|i| i.time) / 2.4).fract() as f32;
            ctx.request_repaint_after(Duration::from_millis(16));
            0.5 - 0.5 * (phase * std::f32::consts::TAU).cos()
        } else {
            0.0
        };
        let ask_wave_x = rect.left() + rect.width() * (0.12 + 0.76 * ask_sway);
        if asked {
            let glow_k = 0.72 + 0.28 * (1.0 - (2.0 * ask_sway - 1.0).abs());
            dev_shadow(&p, rect, DEV_RADIUS, 10.0, 28.0, -14.0, c.ask_glow.gamma_multiply(glow_k));
        }
        if ctl {
            dev_shadow(&p, rect, DEV_RADIUS, 0.0, 18.0, -4.0, c.green);
        }
        let base = if ctl { c.green_tint } else { c.card.lerp_to_gamma(c.fill_hover, bg_t) };
        if asked || pointer.is_some() {
            let wave_span = (rect.width() * 0.44).max(1.0);
            let cy_card = rect.center().y;
            dev_fill(&p, rect, DEV_RADIUS, |q| {
                let mut col = base;
                if asked {
                    let dx = ((q.x - ask_wave_x) + (q.y - cy_card) * 0.25) / wave_span;
                    let f = (1.0 - dx * dx).max(0.0);
                    let w = f * f;
                    col = dev_over(c.ask[0], col);
                    if w > 0.0 {
                        col = dev_over(c.ask[1].gamma_multiply(w), col);
                        col = dev_over(c.ask[2].gamma_multiply(w * w), col);
                    }
                }
                lit(dev_over(dev_sheen(pointer, q), col))
            });
        } else {
            p.rect_filled(rect, DEV_RADIUS, lit(base));
        }
        if state == Some(SessionState::Waiting) {
            // `.row.waiting`: light sweeps across while the other side is asked.
            let phase = dev_ease((ctx.input(|i| i.time) / 1.8).fract() as f32);
            let band = rect.expand2(vec2(0.4 * rect.width(), 0.0));
            let band = band.translate(vec2((-0.6 + 1.2 * phase) * band.width(), 0.0));
            let clear = Color32::TRANSPARENT;
            let stops = [(0.0, clear), (0.35, clear), (0.5, c.sheen), (0.65, clear), (1.0, clear)];
            dev_fill(&p, rect, DEV_RADIUS, |q| dev_linear(band, 100.0, &stops, q));
            ctx.request_repaint();
        }

        // The picture: a neutral tile, faded when the device is not there,
        // green while controlled, warm while it asks.
        let av = Rect::from_min_size(pos2(rect.left() + 12.0, rect.center().y - 18.0), Vec2::splat(36.0));
        let av_mark = dev_mark(ui);
        let faded = !ctl && !online && !unreachable;
        let warm = asked && !ctl && !faded;
        if ctl {
            dev_shadow(&p, av, 11.0, 4.0, 12.0, -4.0, c.green);
        } else if warm {
            let av_glow = 0.36 + 0.32 * (1.0 - ask_sway);
            dev_shadow(&p, av, 11.0, 4.0, 14.0, -3.0, rgba(0xff9f0a, av_glow));
        } else {
            dev_shadow(&p, av, 11.0, 2.0, 6.0, -3.0, rgba(0x000000, 0.35));
        }
        let (fill, fg, edge) = if ctl {
            (c.green, Color32::WHITE, rgba(0xffffff, 0.35))
        } else if faded {
            (c.fill, c.text3, c.btn_rim)
        } else if warm {
            (Color32::TRANSPARENT, Color32::WHITE, rgba(0xffffff, 0.4))
        } else if c.tinted {
            (c.av_tint, c.av_fg, c.av_ring)
        } else {
            (c.fill_hover, c.text, c.btn_rim)
        };
        if warm {
            let stops = [(0.0, hex(0xffd36b)), (1.0, hex(0xff9f0a))];
            dev_fill(&p, av, 11.0, |q| lit(dev_linear(av, 150.0, &stops, q)));
        } else {
            p.rect_filled(av, 11.0, lit(fill));
        }
        dev_edge_light(&p, av, 11.0, edge, true);
        let form_glyph = match d.form {
            rc_proto::proto::FORM_TABLET => ic::TABLET,
            rc_proto::proto::FORM_PHONE => ic::PHONE,
            rc_proto::proto::FORM_LAPTOP => ic::LAPTOP,
            _ if d.phone => ic::PHONE,
            _ => ic::DESKTOP,
        };
        dev_glyph(&p, av.center(), form_glyph, 18.0, lit(fg), 0.0);
        let (dot, glow) = if ctl {
            (c.green, false)
        } else if online {
            (c.green, true)
        } else if unreachable {
            (c.amber, true)
        } else {
            (c.gone, false)
        };
        dev_dot(ui, av.right_bottom() - vec2(3.5, 3.5), lit(dot), glow, ctl);
        dev_transform_since(ui, av_mark, dev_scale_about(av.center(), av_s), false);

        // From the right: 「…」, then 「控制」 (or 查看原因) when there are no
        // buttons, else the buttons. Hide 「…」 during pending decisions or
        // waits so their buttons stay anchored; pin 「…」 on normal temporary
        // cards (alongside 「记住」) so hovering only brightens it instead of
        // pushing 「记住」 away from the cursor.
        let cancel_remember = !asked && !d.listed && d.ask == Ask::Out && session.is_none();
        let cancel_ctl = !asked && matches!(state, Some(SessionState::Connecting | SessionState::Waiting)) && !reconnecting;
        let hide_more = asked || cancel_remember || cancel_ctl;
        let pin_more = !hide_more && !d.listed && d.ask == Ask::None;
        let (mw_to, mo_to) = if hide_more {
            (0.0, 0.0)
        } else if pin_more {
            (1.0, if shown { 1.0 } else { 0.55 })
        } else {
            (shown as u8 as f32, shown as u8 as f32)
        };
        let cy = rect.center().y;
        let mut x = rect.right() - 8.0;
        let mw = dev_tween(&ctx, more_id.with("w"), mw_to, 0.25, dev_ease);
        let mo = dev_tween(&ctx, more_id.with("o"), mo_to, 0.15, dev_css_ease);
        let more_rect = Rect::from_min_max(pos2(x - 28.0 * mw, cy - 14.0), pos2(x, cy + 14.0));
        x -= 32.0 * mw - 4.0;
        let more = ui.interact(more_rect, more_id, if !hide_more && mw > 0.5 { Sense::click() } else { Sense::hover() });
        let more_label = if is_en() { format!("More for {}", d.name) } else { format!("更多 {}", d.name) };
        more.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &more_label));
        if mo > 0.0 {
            let mhot = !hide_more && (more.hovered() || menu_open);
            let mh = dev_tween(&ctx, more_id.with("hot"), mhot as u8 as f32, 0.15, dev_css_ease);
            let mdown = !hide_more && more.is_pointer_button_down_on();
            let ms = dev_tween(&ctx, more_id.with("down"), if mdown { 0.93 } else { 1.0 }, if mdown { 0.1 } else { 0.45 }, dev_spring);
            let mark = dev_mark(ui);
            let mp = if mw < 0.995 { p.with_clip_rect(p.clip_rect().intersect(more_rect)) } else { p.clone() };
            mp.rect_filled(more_rect, 14.0, c.fill.gamma_multiply(mh * mo));
            let fg = if mhot { c.text } else { c.text2 };
            dev_glyph(&mp, more_rect.center(), ic::MORE, 14.0, fg.gamma_multiply(mo), 0.0);
            dev_transform_since(ui, mark, dev_scale_about(more_rect.center(), ms), false);
        }

        let mut btns: Vec<(&str, DevLook, Option<char>, Act, String)> = Vec::new();
        let named = |zh: &str, en: &str| if is_en() { format!("{en} {}", d.name) } else { format!("{zh} {}", d.name) };
        if asked {
            btns.push((tr("拒绝", "Decline"), DevLook::Ghost, None, Act::Decline, named("拒绝", "Decline")));
            btns.push((tr("同意", "Agree"), DevLook::Warm, None, Act::Agree, named("同意", "Agree")));
        } else {
            if !d.listed && d.ask == Ask::None {
                btns.push((tr("记住", "Remember"), DevLook::Ghost, Some(ic::PLUS), Act::Remember, named("记住", "Remember")));
            } else if cancel_remember {
                btns.push((tr("取消", "Cancel"), DevLook::Ghost, None, Act::CancelRemember, named("取消记住", "Cancel remember")));
            }
            if cancel_ctl {
                btns.push((tr("取消", "Cancel"), DevLook::Ghost, None, Act::Cancel, named("取消控制", "Cancel controlling")));
            }
        }
        let hint = match tap {
            _ if !btns.is_empty() => None,
            Tap::Control => Some((tr("控制", "Control"), false)),
            Tap::Why => Some((tr("查看原因", "Details"), true)),
            _ => None,
        };
        if let Some((text, why_look)) = hint {
            // `.hint7`: not a button, the card takes the click.
            let hw = dev_tween(&ctx, id.with("hint-w"), hot as u8 as f32, 0.25, dev_ease);
            let ho = dev_tween(&ctx, id.with("hint-o"), hot as u8 as f32, 0.18, dev_css_ease);
            let hs = dev_tween(&ctx, id.with("hint-s"), hot as u8 as f32, 0.45, dev_spring);
            let g = dev_text(ui, text, 12.0, false, Color32::PLACEHOLDER);
            let w = (96.0 * hw).min(g.size().x + 24.0 * hw);
            x -= 4.0;
            let hr = Rect::from_min_max(pos2(x - w, cy - 13.0), pos2(x, cy + 13.0));
            x -= w - 4.0 + 4.0 * hw;
            if ho > 0.01 && w > 1.0 {
                let mark = dev_mark(ui);
                let hp = if hw < 0.995 { p.with_clip_rect(p.clip_rect().intersect(hr)) } else { p.clone() };
                let fg = if why_look {
                    hp.rect_filled(hr, 13.0, c.fill_hover.gamma_multiply(ho));
                    c.text
                } else if theme::light() {
                    let (hi, lo) = (hex(0x2c2d33).gamma_multiply(ho), hex(0x1b1c20).gamma_multiply(ho));
                    dev_fill(&hp, hr, 13.0, |q| dev_linear(hr, 180.0, &[(0.0, hi), (1.0, lo)], q));
                    hex(0xffffff)
                } else {
                    hp.rect_filled(hr, 13.0, hex(0xf2f2f4).gamma_multiply(ho));
                    hex(0x16171b)
                };
                hp.galley(pos2(hr.left() + 12.0 * hw, cy - g.size().y / 2.0), g, fg.gamma_multiply(ho));
                let t = egui::emath::TSTransform::from_translation(vec2(6.0 * (1.0 - hs), 0.0)) * dev_scale_about(hr.center(), 0.9 + 0.1 * hs);
                dev_transform_since(ui, mark, t, hw < 0.995);
            }
        }
        let mut act = None;
        for (i, (text, look, icon, a, name)) in btns.iter().enumerate().rev() {
            x -= 4.0;
            let mut b = DevBtn::new(text, *look, 28.0, 12.0, 11.0).name(name.clone());
            if let Some(ch) = icon {
                b = b.icon(*ch);
            }
            let r = b.show_at(ui, id.with(("btn", i)), x, cy);
            x = r.rect.left();
            if r.clicked() {
                act = Some(*a);
            }
        }

        // The name and the line under it.
        let tx = rect.left() + ROW_TEXT;
        let tw = (x.min(rect.right() - 8.0) - 11.0 - tx).max(10.0);
        let (mut sub, mut sub_color, mut spin) = sub_line(d, session);
        if asked {
            sub = tr("请求互相记住", "Wants to remember each other").into();
        } else if reconnecting {
            (sub, sub_color, spin) = (tr("正在重连…", "Reconnecting…").into(), c.amber_text, true);
        }
        let spin_w = if spin { 13.0 + 6.0 } else { 0.0 };
        let sub_g = one_line(ui, &sub, font(11.5), lit(sub_color), tw - spin_w);
        let sub_cy = rect.top() + if renaming { 45.5 } else { 41.3 };
        if renaming {
            let field = Rect::from_min_size(pos2(tx, rect.top() + 8.2), vec2(200f32.min(tw), 28.0));
            p.rect_stroke(field.expand(2.0), 12.0, Stroke::new(4.0, dev_tint(false)), StrokeKind::Middle);
            p.rect_filled(field, 10.0, c.field_focus);
            p.rect_stroke(field, 10.0, Stroke::new(1.5, dev_blue()), StrokeKind::Inside);
            let mut child = ui.new_child(UiBuilder::new().max_rect(field.shrink2(vec2(10.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
            let (_, text) = self.renaming.as_mut().unwrap();
            let e = child.add(
                TextEdit::singleline(text)
                    .id(id.with("rename"))
                    .frame(Frame::NONE)
                    .font(font(13.5))
                    .text_color(c.text)
                    .margin(Margin::ZERO)
                    .desired_width(field.width() - 20.0),
            );
            if !e.has_focus() && !e.lost_focus() {
                e.request_focus();
            }
            if child.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.renaming = None;
            } else if e.lost_focus() {
                let (rid, text) = self.renaming.take().unwrap();
                let cleaned = text.replace(['\t', '\r', '\n'], " ");
                let trimmed = cleaned.trim();
                if !trimmed.is_empty() && trimmed != d.name {
                    self.b.act(&format!("rename\t{rid}\t{trimmed}"));
                }
            }
        } else {
            let name_g = one_line(ui, &d.name, font(13.5), lit(c.text), tw);
            p.galley(pos2(tx, rect.top() + 21.8 - name_g.size().y / 2.0), name_g, c.text);
        }
        if spin {
            dev_spin(ui, pos2(tx + 6.5, sub_cy));
        }
        p.galley(pos2(tx + spin_w, sub_cy - sub_g.size().y / 2.0), sub_g, sub_color);

        // Its own rim on top (`::after`); a green ring while controlled,
        // and a traveling golden rim glint while asking to be remembered.
        if ctl {
            p.rect_stroke(rect, DEV_RADIUS, Stroke::new(1.5, c.green), StrokeKind::Inside);
        } else {
            rim(&p, rect, DEV_RADIUS);
            if asked {
                dev_ask_rim(&p, rect, DEV_RADIUS, ask_wave_x);
            }
        }
        dev_transform_since(ui, start, dev_scale_about(rect.center(), press), false);
        if card.hovered() && matches!(tap, Tap::Control | Tap::Why) {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        if card.clicked() {
            match tap {
                Tap::Control => self.b.control(d.id, &d.name),
                Tap::Why => self.why = if self.why == Some(d.id) { None } else { Some(d.id) },
                Tap::Phone => self.toast(Tone::Info, mobile_uncontrollable_msg(d.form)),
                Tap::Offline => {
                    let msg = if is_en() {
                        format!("\"{}\" is offline. Click it again once it's online.", d.name)
                    } else {
                        format!("「{}」离线，上线后点一下就能控制", d.name)
                    };
                    self.toast(Tone::Info, msg);
                }
                Tap::Nothing => {}
            }
        }
        let remembered = |d: &Dev| {
            if is_en() {
                format!("Remembered \"{}\" mutually; if this is your own device, set it as \"My Devices\" via ···", d.name)
            } else {
                format!("已和「{}」互相记住；若为本人设备，可在 ··· 设为「我的设备」", d.name)
            }
        };
        match act {
            Some(Act::Agree) => match self.b.request(&format!("agree\t{}", d.id)) {
                Ok(_) => {
                    self.scroll_to_dev = Some(d.id);
                    self.highlight_dev = Some((d.id, Instant::now()));
                    self.toast(Tone::Ok, remembered(d));
                }
                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
            },
            Some(Act::Decline) => self.b.act(&format!("refuse\t{}", d.id)),
            Some(Act::Cancel) => self.b.cancel_control(d.id),
            Some(Act::CancelRemember) => self.b.act(&format!("cancel-remember\t{}", d.id)),
            Some(Act::Remember) => match self.b.request(&format!("remember\t{}", d.id)) {
                Ok(both) if both.trim() == "both" => {
                    self.scroll_to_dev = Some(d.id);
                    self.highlight_dev = Some((d.id, Instant::now()));
                    self.toast(Tone::Ok, remembered(d));
                }
                Ok(_) => {}
                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
            },
            None => {}
        }
        if hide_more {
            egui::Popup::close_id(&ctx, more_id.with("popup"));
        } else {
            egui::Popup::menu(&more).align(RectAlign::BOTTOM_END).gap(4.0).show(|ui| {
                ui.set_width(MENU_WIDTH);
                ui.spacing_mut().item_spacing.y = 0.0;
                self.row_menu(ui, d);
            });
        }
        egui::Popup::context_menu(&card).show(|ui| {
            ui.set_width(MENU_WIDTH);
            ui.spacing_mut().item_spacing.y = 0.0;
            self.row_menu(ui, d);
        });
    }

    /// What 「…」 and a right click on a card offer.
    fn row_menu(&mut self, ui: &mut egui::Ui, d: &Dev) {
        let online = matches!(d.status, Status::Online { .. });
        let can_term = !self.host_only && !d.phone;
        if can_term && menu_item_enabled(ui, Some(ic::TERM), tr("终端", "Terminal"), None, false, false, online).clicked() {
            ui.close();
            if super::backend::PREVIEW {
                self.b.preview_only();
            } else if let Err(e) = crate::term::open_window(d.id, &d.name) {
                let msg = if is_en() { format!("Could not open terminal: {e:#}") } else { format!("无法打开终端：{e:#}") };
                self.toast(Tone::Err, msg);
            }
        }
        if can_term && d.listed {
            let upd_sub = if d.version.is_empty() {
                None
            } else if crate::update::is_newer(crate::update::APP_VERSION, &d.version) {
                Some(tr("有新版", "Outdated"))
            } else {
                None
            };
            if menu_item_enabled(ui, Some(ic::REFRESH), tr("远程升级", "Remote Update"), upd_sub, false, false, online).clicked() {
                ui.close();
                self.trigger_remote_update(ui.ctx(), d.id, d.name.clone());
            }
            if self.fleet_mode
                && menu_item_enabled(ui, Some(ic::GEAR), tr("远程配置", "Remote Config"), None, false, false, online).clicked()
            {
                ui.close();
                self.open_remote_config(ui.ctx(), d.id, d.name.clone());
            }
        }
        if d.listed {
            if menu_item(ui, Some(ic::RENAME), tr("重命名", "Rename"), None, false, false).clicked() {
                self.renaming = Some((d.id, d.name.clone()));
                ui.close();
            }
            menu_sep(ui);
            menu_head(ui, tr("该设备连入本机时", "When controlling this PC"));
            for (auto, title, sub) in [
                (true, tr("我的设备", "My Devices"), tr("免确认", "Auto-accept")),
                (false, tr("信任设备", "Trusted Devices"), tr("需确认", "Ask first")),
            ] {
                if menu_item(ui, None, title, Some(sub), d.auto == auto, false).clicked() {
                    ui.close();
                    if d.auto != auto {
                        self.b.act(&format!("auto\t{}\t{}", d.id, auto as u8));
                        self.scroll_to_dev = Some(d.id);
                        self.highlight_dev = Some((d.id, Instant::now()));
                        let msg = if auto {
                            if is_en() {
                                format!(
                                    "\"{}\" can now connect without confirmation (set it on the other device too for two-way auto-accept)",
                                    d.name
                                )
                            } else if d.phone {
                                format!("「{}」以后连入本机免确认", d.name)
                            } else {
                                format!("「{}」以后连入本机免确认（如需双向免确认，请在对方设备同样设置）", d.name)
                            }
                        } else if is_en() {
                            format!("\"{}\" will now ask before connecting to this PC", d.name)
                        } else {
                            format!("「{}」以后连入本机需确认", d.name)
                        };
                        self.toast(Tone::Ok, msg);
                    }
                }
            }
        }
        if d.listed || can_term {
            menu_sep(ui);
        }
        if menu_item(ui, Some(ic::DEL), tr("删除", "Remove"), None, false, true).clicked() {
            ui.close();
            let there = matches!(d.status, Status::Online { .. } | Status::Unreachable);
            self.confirm = Some(Confirm { id: d.id, name: d.name.clone(), there });
        }
    }

    /// 删除 asks first (`.veil` and `.dialog`): the window dims, and the
    /// dialog springs up in the middle (`dlg-in`).
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = self.confirm.clone() else { return };
        let screen = ctx.content_rect();
        let now = ctx.input(|i| i.time);
        let since = |id: Id| egui::AreaState::load(ctx, id).and_then(|s| s.last_became_visible_at).map_or(0.0, |t| (now - t) as f32);
        // `.veil`: `fade .3s var(--ease)`; egui has no blur for what is under it.
        let veil = Id::new("veil");
        let fade = chrome_ease_demo((since(veil) / 0.3).min(1.0));
        let scrim = if theme::light() { rgba(0xe4e5e9, 0.38) } else { rgba(0x020308, 0.48) };
        egui::Area::new(veil).order(Order::Foreground).fixed_pos(screen.min).fade_in(false).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, 0.0, scrim.gamma_multiply(fade));
        });
        // `dlg-in .55s var(--spring-soft)`: from transparent, 86 % and 10 lower.
        let dlg = Id::new("confirm");
        let t = since(dlg);
        let p = chrome_spring_soft((t / 0.55).min(1.0));
        if t < 0.55 || fade < 1.0 {
            ctx.request_repaint();
        }
        let width = 400.0f32.min(screen.width() * 0.92);
        let (mut cancel, mut delete) = (false, false);
        let shown = egui::Area::new(dlg).order(Order::Tooltip).anchor(Align2::CENTER_CENTER, Vec2::ZERO).fade_in(false).show(ctx, |ui| {
            ui.set_opacity(p.clamp(0.0, 1.0));
            let bg = ui.painter().add(egui::Shape::Noop);
            let frame = Frame::new().inner_margin(22).show(ui, |ui| {
                ui.set_width(width - 44.0);
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let (badge, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                    ui.painter().rect_filled(badge, 14.0, pal().red_tint);
                    glyph(ui.painter(), badge.center(), ic::DEL, 19.0, pal().danger);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let title = if is_en() { format!("Remove \"{}\"?", c.name) } else { format!("删除「{}」？", c.name) };
                        ui.add(egui::Label::new(RichText::new(title).font(bold(17.0)).color(pal().text)).wrap());
                        ui.add(
                            egui::Label::new(
                                RichText::new(tr(
                                    "双方设备列表将互相移除，本机中转也会立即停止为其转发；后续如需连接请重新发送连接码。",
                                    "Both devices will forget each other, and this PC's relay will stop forwarding for it immediately. To reconnect later, share a new connection code.",
                                ))
                                .size(13.0)
                                .color(pal().text2),
                            )
                            .wrap(),
                        );
                    });
                });
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    // `.btns button { min-width: 88px; height: 36px }`.
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_space(ui.available_width() - 2.0 * 88.0 - 8.0);
                    cancel = Btn::new(tr("取消", "Cancel")).height(36.0).min_width(88.0).show(ui).clicked();
                    delete = Btn::new(tr("删除", "Remove")).look(Look::Danger).height(36.0).min_width(88.0).show(ui).clicked();
                });
            });
            // `--pop` with `inset 0 0 0 1px var(--stroke), inset 0 1px 0
            // var(--btn-rim), var(--sh-lg)`.
            let rect = frame.response.rect;
            let (far, near) = if theme::light() {
                (chrome_shadow(rect.shrink(24.0).translate(vec2(0.0, 40.0)), 22.0, 200.0, rgba(0x282c36, 0.32)), chrome_shadow(rect.translate(vec2(0.0, 10.0)), 22.0, 60.0, rgba(0x282c36, 0.1)))
            } else {
                (chrome_shadow(rect.shrink(20.0).translate(vec2(0.0, 40.0)), 22.0, 200.0, rgba(0x000000, 0.7)), chrome_shadow(rect.translate(vec2(0.0, 12.0)), 22.0, 64.0, rgba(0x000000, 0.35)))
            };
            let fill = egui::Shape::Rect(egui::epaint::RectShape::new(rect, 22.0, pal().pop, Stroke::new(1.0, pal().stroke), StrokeKind::Inside));
            ui.painter().set(bg, egui::Shape::Vec(vec![far, near, fill, chrome_top_light(rect, 22.0, pal().btn_rim)]));
        });
        let s = 0.86 + 0.14 * p;
        let lift = if p >= 1.0 {
            egui::emath::TSTransform::IDENTITY
        } else {
            egui::emath::TSTransform::new(shown.response.rect.center().to_vec2() * (1.0 - s) + vec2(0.0, 10.0 * (1.0 - p)), s)
        };
        ctx.set_transform_layer(shown.response.layer_id, lift);
        if delete {
            self.confirm = None;
            self.delete(c);
        } else if cancel {
            self.confirm = None;
        }
    }

    fn build_deploy_config(&self, snap: &Snap, allow_entry: String) -> crate::deploy::DeployConfig {
        let mut relays = Vec::new();
        for r in &snap.relays {
            if !r.url.is_empty() {
                relays.push(r.url.clone());
            }
        }
        let relay_primary = snap.relays.first().is_some_and(|r| r.state == "home" || r.state == "pdown");
        crate::deploy::DeployConfig {
            name: None,
            allow: if allow_entry.is_empty() { Vec::new() } else { vec![allow_entry] },
            relays,
            relay_primary: if snap.relays.is_empty() { None } else { Some(relay_primary) },
            public_relays: Some(snap.public),
            lan_visible: Some(snap.lan),
            boot_online: Some(true),
            lock_control: Some(snap.lock),
            stay_awake: Some(snap.awake),
            host_only: Some(self.deploy_opts.host_only),
            ai_admin: None,
            install_service: self.deploy_opts.install_service,
            open_lobby: self.deploy_opts.open_lobby,
        }
    }

    fn push_admin_event(events: &Arc<Mutex<Vec<RemoteAdminEvent>>>, ctx: &egui::Context, ev: RemoteAdminEvent) {
        if let Ok(mut q) = events.lock() {
            q.push(ev);
        }
        ctx.request_repaint();
    }

    fn trigger_remote_update(&mut self, ctx: &egui::Context, id: EndpointId, name: String) {
        if super::backend::PREVIEW {
            self.b.preview_only();
            return;
        }
        let msg = if is_en() {
            format!("Requesting update on \"{name}\"…")
        } else {
            format!("正在通知「{name}」检查并更新…")
        };
        self.toast(Tone::Info, msg);
        let b = self.b.clone();
        let events = self.admin_events.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = b.request(&format!("admin-trigger-update\t{id}\treceipt-v1"));
            let (tone, text) = match res {
                Ok(body) => match remote_update_reply(&body) {
                    RemoteUpdateReply::Updating(ver, None) => (Tone::Info, if is_en() {
                        format!("\"{name}\" accepted the update to v{ver}; this host cannot confirm the result")
                    } else {
                        format!("「{name}」已受理 v{ver} 更新；此版本无法回报结果，升级未确认")
                    }),
                    RemoteUpdateReply::Updating(ver, Some(attempt)) => {
                        let t = if is_en() {
                            format!("\"{name}\" is updating to v{ver}; checking the running version…")
                        } else {
                            format!("「{name}」正在更新至 v{ver}，等待确认运行版本…")
                        };
                        Self::push_admin_event(&events, &ctx, RemoteAdminEvent::Toast { tone: Tone::Info, text: t });
                        let mut pending = vec![(id, ver.to_string(), attempt.to_string())];
                        let outcomes = verify_remote_versions(&b, &mut pending);
                        match outcomes.into_iter().next().map(|(_, o)| o) {
                            Some(RemoteVerifyOutcome::Updated) => (Tone::Ok, if is_en() {
                                format!("\"{name}\" is now running v{ver}")
                            } else {
                                format!("「{name}」已升级至 v{ver}")
                            }),
                            Some(RemoteVerifyOutcome::Failed { running, reason }) => {
                                let detail = if reason.is_empty() {
                                    running.map(|r| format!("v{r}")).unwrap_or_default()
                                } else {
                                    reason
                                };
                                (Tone::Warn, if is_en() {
                                    format!("\"{name}\" update to v{ver} failed ({detail})")
                                } else {
                                    format!("「{name}」升级至 v{ver} 失败（{detail}）")
                                })
                            }
                            Some(RemoteVerifyOutcome::Unconfirmed { running: Some(cur) }) => (Tone::Info, if is_en() {
                                format!("Update result for \"{name}\" is unconfirmed (still running v{cur}, target v{ver})")
                            } else {
                                format!("「{name}」升级结果待确认（当前仍运行 v{cur}，目标 v{ver}）")
                            }),
                            _ => (Tone::Info, if is_en() {
                                format!("Update result for \"{name}\" is not confirmed yet (target v{ver})")
                            } else {
                                format!("「{name}」升级结果待确认（目标 v{ver}）")
                            }),
                        }
                    }
                    RemoteUpdateReply::UpToDate(ver) => (Tone::Info, if is_en() {
                        format!("\"{name}\" is already up to date (v{ver})")
                    } else {
                        format!("「{name}」已是最新版本（v{ver}）")
                    }),
                    RemoteUpdateReply::Unknown => (Tone::Info, if is_en() {
                        format!("Update result for \"{name}\" is unknown; check its version when it is online")
                    } else {
                        format!("「{name}」升级结果未确认，请在设备上线后查看版本")
                    }),
                },
                Err(e) => (Tone::Warn, if is_en() {
                    format!("Remote update for \"{name}\" failed: {e:#}")
                } else {
                    format!("「{name}」远程升级失败：{e:#}")
                }),
            };
            Self::push_admin_event(&events, &ctx, RemoteAdminEvent::Toast { tone, text });
        });
    }

    fn trigger_batch_remote_update(&mut self, ctx: &egui::Context, targets: Vec<(EndpointId, String)>) {
        if super::backend::PREVIEW {
            self.b.preview_only();
            return;
        }
        let count = targets.len();
        let msg = if is_en() {
            format!("Triggering remote update on {count} online device(s)…")
        } else {
            format!("正在向 {count} 台在线设备下发更新指令…")
        };
        self.toast(Tone::Info, msg);
        let b = self.b.clone();
        let events = self.admin_events.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut pending = Vec::new();
            let mut up_to_date = 0usize;
            let mut failed = 0usize;
            let mut unknown = 0usize;
            for (id, _) in targets {
                match b.request(&format!("admin-trigger-update\t{id}\treceipt-v1")) {
                    Ok(body) => match remote_update_reply(&body) {
                        RemoteUpdateReply::Updating(ver, Some(attempt)) => pending.push((id, ver.to_string(), attempt.to_string())),
                        RemoteUpdateReply::Updating(_, None) => unknown += 1,
                        RemoteUpdateReply::UpToDate(_) => up_to_date += 1,
                        RemoteUpdateReply::Unknown => unknown += 1,
                    },
                    Err(_) => failed += 1,
                }
            }
            let outcomes = verify_remote_versions(&b, &mut pending);
            let mut updated = 0usize;
            for (_, outcome) in outcomes {
                match outcome {
                    RemoteVerifyOutcome::Updated => updated += 1,
                    RemoteVerifyOutcome::Failed { .. } => failed += 1,
                    RemoteVerifyOutcome::Unconfirmed { .. } => unknown += 1,
                }
            }
            let tone = if failed > 0 { Tone::Warn } else if unknown > 0 { Tone::Info } else { Tone::Ok };
            let text = if is_en() {
                format!("Batch update: {updated} updated, {up_to_date} up to date, {unknown} unconfirmed, {failed} failed")
            } else {
                format!("批量升级：{updated} 台已升级，{up_to_date} 台已是最新，{unknown} 台未确认，{failed} 台失败")
            };
            Self::push_admin_event(&events, &ctx, RemoteAdminEvent::Toast { tone, text });
        });
    }

    fn sync_relays_to_all(&mut self, ctx: &egui::Context, snap: &Snap, targets: Vec<(EndpointId, String)>) {
        if super::backend::PREVIEW {
            self.b.preview_only();
            return;
        }
        let mut lines = vec![
            "clear_relays=1".to_string(),
            format!("public_relays={}", snap.public as u8),
        ];
        let primary = snap.relays.first().is_some_and(|r| r.state == "home" || r.state == "pdown");
        lines.push(format!("relay_primary={}", primary as u8));
        for r in &snap.relays {
            if !r.url.is_empty() {
                lines.push(format!("relay={}", r.url));
            }
        }
        let encoded_payload = lines.join("\\n");
        let count = targets.len();
        let msg = if is_en() {
            format!("Syncing relay config to {count} online device(s)…")
        } else {
            format!("正在同步中转配置到 {count} 台在线设备…")
        };
        self.toast(Tone::Info, msg);
        let b = self.b.clone();
        let events = self.admin_events.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut ok = 0usize;
            let mut failed = 0usize;
            for (id, _) in targets {
                match b.request(&format!("admin-set-config\t{id}\t{encoded_payload}")) {
                    Ok(_) => ok += 1,
                    Err(_) => failed += 1,
                }
            }
            let tone = if failed > 0 && ok == 0 { Tone::Warn } else { Tone::Ok };
            let text = if is_en() {
                format!("Relay sync finished: {ok} succeeded, {failed} failed")
            } else {
                format!("中转配置同步完成：{ok} 台成功，{failed} 台失败")
            };
            Self::push_admin_event(&events, &ctx, RemoteAdminEvent::Toast { tone, text });
        });
    }

    fn open_remote_config(&mut self, ctx: &egui::Context, id: EndpointId, name: String) {
        if super::backend::PREVIEW {
            self.b.preview_only();
            return;
        }
        self.remote_cfg_generation = self.remote_cfg_generation.wrapping_add(1);
        let generation = self.remote_cfg_generation;
        self.remote_cfg = Some(RemoteConfigModal {
            id,
            name,
            loading: true,
            saving: false,
            version: String::new(),
            service: false,
            relays: Vec::new(),
            relay_primary: false,
            public_relays: true,
            lan_visible: true,
            boot_online: true,
            lock_control: true,
            stay_awake: true,
            host_only: false,
            sync_local_relays: false,
            error: None,
        });
        let b = self.b.clone();
        let events = self.admin_events.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = b.request(&format!("admin-get-config\t{id}")).map_err(|e| format!("{e:#}"));
            Self::push_admin_event(&events, &ctx, RemoteAdminEvent::ConfigLoaded { id, generation, result });
        });
    }

    fn remote_config_dialog(&mut self, ctx: &egui::Context, snap: &Snap) {
        if self.remote_cfg.is_none() {
            return;
        }
        let screen = ctx.content_rect();
        let scrim = if theme::light() { rgba(0xe4e5e9, 0.38) } else { rgba(0x020308, 0.48) };
        egui::Area::new(Id::new("remote-cfg-veil"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .fade_in(false)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(r, 0.0, scrim);
            });

        let width = 440.0f32.min(screen.width() * 0.92);
        let mut close_modal = false;
        let mut do_save = false;
        let mut save_payload: Option<(EndpointId, String)> = None;

        egui::Area::new(Id::new("remote-cfg-dlg"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fade_in(false)
            .show(ctx, |ui| {
                let bg = ui.painter().add(egui::Shape::Noop);
                let frame = Frame::new().inner_margin(22).show(ui, |ui| {
                    ui.set_width(width - 44.0);
                    let m = self.remote_cfg.as_mut().unwrap();
                    let title = if is_en() {
                        format!("Remote Config · {}", m.name)
                    } else {
                        format!("远程配置 · {}", m.name)
                    };
                    ui.add(egui::Label::new(RichText::new(title).font(bold(16.0)).color(pal().text)).wrap());
                    let meta = if m.loading {
                        tr("正在读取对方配置…", "Loading remote config…").to_string()
                    } else {
                        let svc = if m.service { tr("后台服务运行中", "Service running") } else { tr("普通模式", "User mode") };
                        let ver = if m.version.is_empty() { "?" } else { m.version.as_str() };
                        format!("v{ver} · {svc} · {} {}", m.relays.len(), tr("个自建中转", "private relay(s)"))
                    };
                    ui.add(egui::Label::new(RichText::new(meta).size(12.5).color(pal().text2)).wrap());
                    ui.add_space(12.0);

                    if let Some(err) = &m.error {
                        ui.add(egui::Label::new(RichText::new(err).size(12.5).color(pal().danger)).wrap());
                        ui.add_space(10.0);
                    }

                    if !m.loading && m.error.is_none() {
                        let rows: [(&str, &str, &mut bool); 7] = [
                            ("rc-pub", tr("公网中转辅助", "Public relay assist"), &mut m.public_relays),
                            ("rc-lan", tr("局域网发现", "LAN discovery"), &mut m.lan_visible),
                            ("rc-boot", tr("开机自动上线", "Start with Windows"), &mut m.boot_online),
                            ("rc-lock", tr("锁屏状态允许控制", "Control on lock screen"), &mut m.lock_control),
                            ("rc-awake", tr("插电时保持唤醒", "Keep awake on AC power"), &mut m.stay_awake),
                            ("rc-host", tr("仅被控模式（隐藏主控入口）", "Host-only mode"), &mut m.host_only),
                            ("rc-sync", tr("同时把本机中转列表同步过去", "Also sync this PC's relay list"), &mut m.sync_local_relays),
                        ];
                        for (id_tag, label, val) in rows {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(label).size(13.0).color(pal().text));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    switch(ui, val, !m.saving, id_tag);
                                });
                            });
                            ui.add_space(6.0);
                        }
                    }

                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add_space(ui.available_width() - 2.0 * 96.0 - 8.0);
                        if Btn::new(tr("取消", "Cancel")).height(36.0).min_width(96.0).show(ui).clicked() {
                            close_modal = true;
                        }
                        let save_lbl = if m.saving { tr("保存中…", "Saving…") } else { tr("保存配置", "Save") };
                        if Btn::new(save_lbl)
                            .look(Look::Primary)
                            .enabled(!m.loading && !m.saving && m.error.is_none())
                            .height(36.0)
                            .min_width(96.0)
                            .show(ui)
                            .clicked()
                        {
                            do_save = true;
                        }
                    });

                    if do_save {
                        m.saving = true;
                        let mut lines = vec![
                            format!("public_relays={}", m.public_relays as u8),
                            format!("lan_visible={}", m.lan_visible as u8),
                            format!("boot_online={}", m.boot_online as u8),
                            format!("lock_control={}", m.lock_control as u8),
                            format!("stay_awake={}", m.stay_awake as u8),
                            format!("host_only={}", m.host_only as u8),
                        ];
                        if m.sync_local_relays {
                            lines.push("clear_relays=1".into());
                            let primary = snap.relays.first().is_some_and(|r| r.state == "home" || r.state == "pdown");
                            lines.push(format!("relay_primary={}", primary as u8));
                            for r in &snap.relays {
                                if !r.url.is_empty() {
                                    lines.push(format!("relay={}", r.url));
                                }
                            }
                        }
                        save_payload = Some((m.id, lines.join("\\n")));
                    }
                });
                let rect = frame.response.rect;
                let (far, near) = if theme::light() {
                    (
                        chrome_shadow(rect.shrink(24.0).translate(vec2(0.0, 40.0)), 22.0, 200.0, rgba(0x282c36, 0.32)),
                        chrome_shadow(rect.translate(vec2(0.0, 10.0)), 22.0, 60.0, rgba(0x282c36, 0.1)),
                    )
                } else {
                    (
                        chrome_shadow(rect.shrink(20.0).translate(vec2(0.0, 40.0)), 22.0, 200.0, rgba(0x000000, 0.7)),
                        chrome_shadow(rect.translate(vec2(0.0, 12.0)), 22.0, 64.0, rgba(0x000000, 0.35)),
                    )
                };
                let fill = egui::Shape::Rect(egui::epaint::RectShape::new(
                    rect,
                    22.0,
                    pal().pop,
                    Stroke::new(1.0, pal().stroke),
                    StrokeKind::Inside,
                ));
                ui.painter().set(bg, egui::Shape::Vec(vec![far, near, fill, chrome_top_light(rect, 22.0, pal().btn_rim)]));
            });

        if close_modal {
            self.remote_cfg = None;
        } else if let Some((id, payload)) = save_payload {
            let generation = self.remote_cfg_generation;
            let b = self.b.clone();
            let events = self.admin_events.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = b.request(&format!("admin-set-config\t{id}\t{payload}")).map_err(|e| format!("{e:#}"));
                Self::push_admin_event(&events, &ctx, RemoteAdminEvent::ConfigSaved { id, generation, result });
            });
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        // The page spaces its parts itself (the demo's margins); put back at the end.
        let spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        set_title(ui, tr("设置", "Settings"));
        let b = self.b.clone();

        set_head(ui, tr("本机", "This Device"), None);
        let self_hi = self.settings_highlight(ui.ctx(), SettingsTarget::SelfName);
        let focus_name = std::mem::take(&mut self.focus_name);
        let mut open_trans_settings = false;
        let mut theme_toast: Option<String> = None;
        let theme_diy_open = &mut self.theme_diy_open;
        let theme_save_due = &mut self.theme_save_due;
        let show_trans_row = theme::has_backdrop() && !theme::transparency_enabled();
        let self_resp = group_highlighted(ui, self_hi, |ui| {
            let name = &mut self.name;
            let saved = &mut self.saved;
            let mut name_row = Item::new(Lead::Icon(ic::RENAME), tr("设备名称", "Device Name"));
            if snap.me.is_empty() {
                name_row = name_row.desc(tr("其他设备看到的本机名称", "Name shown to other devices"));
            } else {
                name_row.device_id = Some(&snap.me);
            }
            let copy_id = name_row
                .first(true)
                .right_width(276.0)
                .show(ui, |ui| {
                    let hint = RichText::new(&snap.name).color(pal().text3);
                    let edit = TextEdit::singleline(name).hint_text(hint);
                    let e = set_field(ui, edit, vec2(200.0, 32.0), 12, font(14.0), true);
                    if !e.has_focus() && !e.lost_focus() {
                        name.clone_from(&snap.set_name);
                    }
                    if focus_name {
                        // Jumped to from the side pane: ready to type over.
                        e.request_focus();
                        set_select_all(ui.ctx(), e.id, name.chars().count());
                    }
                    if e.lost_focus() {
                        let cleaned = name.replace(['\t', '\r', '\n'], " ");
                        let trimmed = cleaned.trim().to_string();
                        if trimmed != *name {
                            *name = trimmed.clone();
                        }
                        if trimmed != snap.set_name {
                            b.act(&format!("set-name\t{trimmed}"));
                            *saved = Some(Instant::now());
                        }
                    }
                    // `.saved`: pops in (.4s spring) and is gone after 1.8s.
                    if let Some(t) = saved.map(|t| t.elapsed().as_secs_f32()).filter(|t| *t < 1.8) {
                        ui.ctx().request_repaint();
                        let k = W_SPRING.at(t / 0.4);
                        let text = tr("✓ 已保存", "✓ Saved");
                        let g = ui.painter().layout_no_wrap(text.to_string(), font(12.0 * (0.9 + 0.1 * k)), pal().green);
                        let full = ui.painter().layout_no_wrap(text.to_string(), font(12.0), pal().green).size();
                        let (rect, _) = ui.allocate_exact_size(full, Sense::hover());
                        let at = rect.center() + vec2(0.0, -6.0 * (1.0 - k)) - g.size() / 2.0;
                        ui.painter().galley(at, g, pal().green.gamma_multiply(k.clamp(0.0, 1.0)));
                    }
                });
            if copy_id.is_some_and(|r| r.clicked()) {
                ui.ctx().copy_text(snap.me.clone());
                theme_toast = Some(tr("已复制本机设备 ID", "Device ID copied").into());
            }
            let cur_lang = i18n::pref();
            Item::new(Lead::Icon(ic::GLOBE), tr("语言", "Language"))
                .desc(tr(
                    "界面显示语言（默认跟随 Windows 系统语言）",
                    "Interface language (Auto follows Windows UI language)",
                ))
                .right_width(276.0)
                .show(ui, |ui| {
                    let prefs = [LangPref::En, LangPref::Zh, LangPref::Auto];
                    let labels = ["English", "简体中文", tr("跟随系统", "Auto")];
                    let on = prefs.iter().position(|p| *p == cur_lang).unwrap_or(2);
                    if let Some(i) = set_seg(ui, &labels, on) {
                        b.set_language(prefs[i]);
                    }
                });
            let cur_theme = theme::pref();
            Item::new(Lead::Icon(ic::THEME), tr("主题", "Theme"))
                .desc(tr(
                    "界面外观（默认跟随 Windows 系统主题）",
                    "Interface appearance (Auto follows Windows theme)",
                ))
                .right_width(220.0)
                .show(ui, |ui| {
                    let prefs = [ThemePref::Light, ThemePref::Dark, ThemePref::Auto];
                    let labels = [tr("浅色", "Light"), tr("深色", "Dark"), tr("跟随系统", "Auto")];
                    let on = prefs.iter().position(|p| *p == cur_theme).unwrap_or(2);
                    if let Some(i) = set_seg(ui, &labels, on) {
                        b.set_theme(prefs[i]);
                        ui.ctx().request_repaint();
                    }
                });
            let cur_axes = theme::axes();
            let preset_name = theme::PRESETS
                .iter()
                .find(|p| cur_axes.matches_preset(p))
                .map(|p| if is_en() { p.en } else { p.zh });
            let ambient_desc = match preset_name {
                Some(name) if is_en() => format!("{name} · ambient glass tint and accent"),
                Some(name) => format!("当前：{name} · 为毛玻璃添加柔和色彩与动效"),
                None if is_en() => format!("Custom ({}°) · expand 5-axis tuner", cur_axes.hue),
                None => format!("自定义（色相 {}°）· 展开 5 根自由轴微调", cur_axes.hue),
            };
            Item::new(Lead::Icon(ic::BRUSH), tr("氛围配色", "Ambient Color"))
                .desc(&ambient_desc)
                .right_width(280.0)
                .show(ui, |ui| {
                    let open_lbl = tr("自定义", "Customize");
                    let close_lbl = tr("收起", "Hide");
                    let toggle_min_w = {
                        let w1 = ui.painter().layout_no_wrap(open_lbl.into(), font(12.0), Color32::PLACEHOLDER).size().x;
                        let w2 = ui.painter().layout_no_wrap(close_lbl.into(), font(12.0), Color32::PLACEHOLDER).size().x;
                        // Match Btn::height(28.0) metrics: trail_icon (11 + 5) + horizontal padding (2 * 10).
                        w1.max(w2) + 36.0
                    };
                    let (toggle_label, toggle_icon) = if *theme_diy_open {
                        (close_lbl, ic::CHEVRON_UP)
                    } else {
                        (open_lbl, ic::CHEVRON_DOWN)
                    };
                    if Btn::new(toggle_label).trail_icon(toggle_icon).min_width(toggle_min_w).height(28.0).show(ui).clicked() {
                        *theme_diy_open = !*theme_diy_open;
                    }
                    ui.add_space(4.0);
                    if let Some(picked) = theme_swatch_strip(ui, cur_axes) {
                        *theme_save_due = None;
                        b.set_theme_axes(picked);
                        ui.ctx().request_repaint();
                    }
                });
            if *theme_diy_open
                && let Some(action) = theme_diy_drawer(ui, cur_axes, !show_trans_row)
            {
                match action {
                    ThemeDiyAction::Drag(next) => {
                        theme::set_axes(next);
                        *theme_save_due = Some((next, Instant::now()));
                        ui.ctx().request_repaint();
                    }
                    ThemeDiyAction::Save(next, msg) => {
                        *theme_save_due = None;
                        b.set_theme_axes(next);
                        ui.ctx().request_repaint();
                        if let Some(m) = msg {
                            theme_toast = Some(m);
                        }
                    }
                    ThemeDiyAction::CopyCode(code) => {
                        ui.ctx().copy_text(code);
                        theme_toast = Some(
                            tr("已复制主题码，粘贴到任意位置即可应用", "Theme code copied — paste anywhere to apply").into(),
                        );
                    }
                }
            }
            if show_trans_row {
                Item::new(Lead::Icon(ic::INFO), tr("透明效果未开启", "Transparency Effects Off"))
                    .desc(tr(
                        "Windows 已关闭「透明效果」，当前以纯色显示；开启后将实时切换为毛玻璃",
                        "Windows \"Transparency effects\" is off, showing a solid surface; turning it on switches to glass live",
                    ))
                    .right_width(150.0)
                    .show(ui, |ui| {
                        if Btn::new(tr("打开系统设置", "Open Settings")).show(ui).clicked() {
                            open_trans_settings = true;
                        }
                    });
            }
        });
        if let Some(msg) = theme_toast {
            self.toast(Tone::Ok, msg);
        }
        if open_trans_settings {
            self.open_transparency_settings();
        }
        if self.scroll_to_settings == Some(SettingsTarget::SelfName) {
            self.scroll_to_settings = None;
            ui.scroll_to_rect(self_resp.rect, Some(Align::Center));
        }

        ui.add_space(22.0);
        set_head(ui, tr("网络与发现", "Network & Discovery"), None);
        let net_hi = self.settings_highlight(ui.ctx(), SettingsTarget::NetCheck);
        let (check_running, check_fixing, check_report, check_collapsed) = self.net_check.snapshot();
        let mut start_check = false;
        let mut toggle_collapse = false;
        let mut pending_action: Option<crate::doctor::FixAction> = None;
        let mut copy_report_text: Option<String> = None;
        let net_resp = group_highlighted(ui, net_hi, |ui| {
            let mut public = snap.public;
            let public_title = tr("公网辅助连接", "Public Relay Assist");
            Item::new(Lead::Icon(ic::GLOBE), public_title)
                .desc(tr(
                    "跨网直连时用于交换地址，不转发画面和数据",
                    "Exchanges addresses for cross-network P2P; never forwards video or data",
                ))
                .first(true)
                .show(ui, |ui| {
                    if switch(ui, &mut public, true, public_title).changed() {
                        b.act(&format!("set\tpublic\t{}", public as u8));
                    }
                });
            let mut lan = snap.lan;
            let lan_title = tr("局域网发现", "LAN Discovery");
            Item::new(Lead::Icon(ic::WIFI), lan_title)
                .desc(tr("允许与同一局域网的陌生设备自动互相发现", "Allow automatic mutual discovery with new devices on the same LAN"))
                .show(ui, |ui| {
                    if switch(ui, &mut lan, true, lan_title).changed() {
                        b.act(&format!("set\tlan\t{}", lan as u8));
                    }
                });
            let check_desc: String = if let Some(what) = &check_fixing {
                if is_en() {
                    format!("Applying fix: {what}…")
                } else {
                    format!("正在执行修复：{what}…")
                }
            } else if check_running {
                tr(
                    "正在检测 NAT 穿透条件、IPv6、代理/TUN、防火墙与中转…",
                    "Testing NAT hole-punching, IPv6, proxy/TUN, firewall & relays…",
                )
                .into()
            } else if let Some(rep) = check_report.as_ref().filter(|_| check_collapsed) {
                if rep.summary.is_empty() {
                    rep.headline.clone()
                } else {
                    format!("{} · {}", rep.headline, rep.summary)
                }
            } else {
                tr(
                    "检测 NAT 穿透条件、IPv6、代理/TUN 与防火墙状态，并提供修复建议",
                    "Check NAT P2P, IPv6, proxy/TUN, firewall & relays with guided fixes",
                )
                .into()
            };
            let lead = if check_running || check_fixing.is_some() {
                Lead::Spin
            } else {
                Lead::Pulse
            };
            Item::new(lead, tr("网络检测", "Network Check"))
                .desc(&check_desc)
                .right_width(210.0)
                .show(ui, |ui| {
                    if check_fixing.is_some() {
                        Btn::new(tr("修复中…", "Fixing…")).enabled(false).show(ui);
                    } else if check_running {
                        Btn::new(tr("检测中…", "Checking…")).enabled(false).show(ui);
                    } else if check_report.is_some() {
                        let lbl = if check_collapsed { tr("展开", "Expand") } else { tr("收起", "Collapse") };
                        if Btn::new(lbl).look(Look::Ghost).show(ui).clicked() {
                            toggle_collapse = true;
                        }
                        if Btn::new(tr("重新检测", "Re-test")).show(ui).clicked() {
                            start_check = true;
                        }
                    } else if Btn::new(tr("开始检测", "Run Check")).show(ui).clicked() {
                        start_check = true;
                    }
                });

            if let Some(rep) = &check_report {
                let busy = check_running || check_fixing.is_some();
                reveal(ui, Id::new("net-check-panel"), !check_collapsed, 0.0, |ui| {
                    self.net_check_panel(ui, rep, busy, &mut pending_action, &mut copy_report_text);
                });
            }
        });
        if toggle_collapse {
            self.net_check.toggle_collapsed();
        }
        if self.scroll_to_settings == Some(SettingsTarget::NetCheck) {
            self.scroll_to_settings = None;
            ui.scroll_to_rect(net_resp.rect, Some(Align::Center));
        }
        if start_check {
            self.start_net_check(ui.ctx(), snap, None, None);
        }
        if let Some(text) = copy_report_text {
            ui.ctx().copy_text(text);
            self.toast(Tone::Ok, tr("诊断报告已复制", "Diagnostic report copied"));
        }
        if let Some(act) = pending_action {
            self.handle_doctor_action(ui.ctx(), snap, act);
        }

        ui.add_space(22.0);
        self.relays(ui, snap);

        ui.add_space(22.0);
        let other = self.b.service_other();
        let missing = self.b.service_missing();
        // The Mac has no service: the lobby is the host, and these are its
        // own options (a LaunchAgent, power assertions).
        let mac = cfg!(target_os = "macos");
        let head = if mac { tr("后台运行", "Background") } else { tr("后台服务", "Background Service") };
        set_head(ui, head, None);
        group(ui, |ui| {
            if !mac {
                let installed = b.service_installed();
                let busy = b.busy();
                let (title, desc) = match (installed, snap.service) {
                    (true, true) if missing => (
                        tr("运行中（原程序已被重命名或移动）", "Running (original executable renamed or moved)"),
                        tr("点击「切换至此版本」以更新后台服务路径", "Click \"Use This Version\" to update the background service path"),
                    ),
                    (true, true) if other => (
                        tr("运行中（程序路径不一致）", "Running (different executable path)"),
                        tr("点击「切换至此版本」以使用当前版本", "Click \"Use This Version\" to switch to this executable"),
                    ),
                    (true, true) => (
                        tr("运行中", "Running"),
                        tr("关闭窗口后仍保持在线", "Keeps this PC online after closing the window"),
                    ),
                    (true, false) if missing => (
                        tr("已安装（原程序路径无效）", "Installed (original executable not found)"),
                        tr("原程序可能已被重命名或移动，点击「切换至此版本」恢复", "The original executable may have been renamed or moved — click \"Use This Version\" to restore"),
                    ),
                    (true, false) if other => (
                        tr("已安装（未运行，程序路径不一致）", "Installed (not running, different path)"),
                        tr("点击「切换至此版本」以使用当前版本", "Click \"Use This Version\" to switch to this executable"),
                    ),
                    (true, false) => (
                        tr("已安装（未运行）", "Installed (not running)"),
                        tr("安装后支持开机自启并允许锁屏界面控制（需管理员权限）", "Enables online at boot & lock-screen control (requires admin)"),
                    ),
                    _ => (
                        tr("未安装", "Not installed"),
                        tr("安装后支持开机自启并允许锁屏界面控制（需管理员权限）", "Enables online at boot & lock-screen control (requires admin)"),
                    ),
                };
                Item::new(Lead::Icon(ic::SERVICE), title).desc(desc).first(true).right_width(280.0).show(ui, |ui| {
                    if let Some(what) = &busy {
                        let label = if what.contains("卸载") || what.to_ascii_lowercase().contains("uninstall") {
                            tr("卸载中…", "Uninstalling…")
                        } else {
                            tr("安装中…", "Installing…")
                        };
                        Btn::new(label).busy().enabled(false).show(ui);
                    } else if !installed {
                        if Btn::new(tr("安装", "Install")).icon(ic::SHIELD).look(Look::Primary).show(ui).clicked() {
                            b.service(true);
                        }
                    } else {
                        if installed && other && Btn::new(tr("切换至此版本", "Use This Version")).icon(ic::SHIELD).look(Look::Primary).show(ui).clicked() {
                            b.service(true);
                        }
                        if Btn::new(tr("卸载", "Uninstall")).icon(ic::SHIELD).show(ui).clicked() {
                            b.service(false);
                        }
                    }
                });
            }
            let on = snap.service || mac;
            for (key, icon, title, desc, value) in [
                (
                    "boot",
                    ic::POWER,
                    if mac { tr("登录后自动上线", "Start at Login") } else { tr("开机自启", "Start with Windows") },
                    if mac {
                        tr("登录后在菜单栏后台保持在线，意外退出会自动重启", "Stays online in the menu bar after you log in; restarts if it crashes")
                    } else {
                        tr("系统启动后自动在后台保持在线", "Stay online in the background after Windows starts")
                    },
                    snap.boot,
                ),
                (
                    "lock",
                    ic::LOCK,
                    tr("允许锁屏控制", "Allow Lock Screen Control"),
                    tr("仅允许「我的设备」在锁屏状态下免确认连入", "Auto-accept connections from \"My Devices\" only"),
                    snap.lock,
                ),
                (
                    "awake",
                    ic::BOLT,
                    tr("接通电源时阻止睡眠", "Keep Awake on AC Power"),
                    if mac {
                        tr("保持在线，显示器仍按系统设置熄屏、锁屏", "Stays online; the display still sleeps and the screen still locks")
                    } else {
                        tr("保持在线，显示器仍按系统设置熄屏", "Stay online while allowing the display to turn off")
                    },
                    snap.awake,
                ),
            ] {
                let mut v = if on { value } else { false };
                let shown_desc = if on { desc } else { tr("安装后台服务后可用", "Available after installing the background service") };
                Item::new(Lead::Icon(icon), title)
                    .desc(shown_desc)
                    .first(mac && key == "boot")
                    .enabled(on)
                    .show(ui, |ui| {
                        if switch(ui, &mut v, on, title).changed() {
                            b.act(&format!("set\t{key}\t{}", v as u8));
                        }
                    });
            }
        });

        ui.add_space(22.0);
        self.vdisplays(ui, snap);

        ui.add_space(22.0);
        enum SkillAct {
            Install,
            Update,
            Uninstall,
        }
        let mut skill_act = None;
        let skill_desc = match self.skill_state {
            crate::term::SkillState::NotInstalled => tr(
                "为 Claude Code、Codex 安装远程控制 Skill，支持通过终端操作设备",
                "Install the remote-control Skill for Claude Code & Codex",
            ),
            crate::term::SkillState::Installed => tr("已安装 · 支持 Claude Code、Codex", "Installed · Claude Code & Codex"),
            crate::term::SkillState::Outdated => tr("已安装（当前程序路径或版本已变更）", "Installed (executable path or version changed)"),
        };
        if !snap.host_only {
            set_head(ui, tr("AI 集成", "AI Integration"), None);
            group(ui, |ui| {
                Item::new(Lead::Icon(ic::BOT), tr("配置 AI Skills", "Configure AI Skills"))
                    .desc(skill_desc)
                    .first(true)
                    .show(ui, |ui| match self.skill_state {
                        crate::term::SkillState::NotInstalled => {
                            if Btn::new(tr("安装", "Install")).show(ui).clicked() {
                                skill_act = Some(SkillAct::Install);
                            }
                        }
                        crate::term::SkillState::Installed => {
                            if Btn::new(tr("卸载", "Uninstall")).show(ui).clicked() {
                                skill_act = Some(SkillAct::Uninstall);
                            }
                        }
                        crate::term::SkillState::Outdated => {
                            if Btn::new(tr("卸载", "Uninstall")).show(ui).clicked() {
                                skill_act = Some(SkillAct::Uninstall);
                            }
                            if Btn::new(tr("更新", "Update")).look(Look::Primary).show(ui).clicked() {
                                skill_act = Some(SkillAct::Update);
                            }
                        }
                    });
            });
            ui.add_space(22.0);
        }
        if skill_act.is_some() && super::backend::PREVIEW {
            self.b.preview_only();
        } else if let Some(act) = skill_act {
            match act {
                SkillAct::Install => match crate::term::install_skill() {
                    Ok(where_) => {
                        let msg = if is_en() {
                            format!("Installed to {where_}; takes effect in new AI chats")
                        } else {
                            format!("已安装至 {where_}，将在新建 AI 对话中生效")
                        };
                        self.toast(Tone::Ok, msg);
                    }
                    Err(e) => {
                        let msg = if is_en() { format!("Install failed: {e:#}") } else { format!("安装失败：{e:#}") };
                        self.toast(Tone::Err, msg);
                    }
                },
                SkillAct::Update => match crate::term::install_skill() {
                    Ok(_) => self.toast(Tone::Ok, tr("已更新 AI Skills", "Updated AI Skills")),
                    Err(e) => {
                        let msg = if is_en() { format!("Update failed: {e:#}") } else { format!("更新失败：{e:#}") };
                        self.toast(Tone::Err, msg);
                    }
                },
                SkillAct::Uninstall => match crate::term::uninstall_skill() {
                    Ok(()) => self.toast(Tone::Ok, tr("已卸载 AI Skills", "Uninstalled AI Skills")),
                    Err(e) => {
                        let msg = if is_en() { format!("Uninstall failed: {e:#}") } else { format!("卸载失败：{e:#}") };
                        self.toast(Tone::Err, msg);
                    }
                },
            }
            self.skill_state = crate::term::skill_state();
        }

        if !self.host_only && snap.fleet_mode {
            let online_pcs: Vec<(EndpointId, String, String)> = snap
                .devs
                .iter()
                .filter(|d| d.listed && !d.phone && matches!(d.status, Status::Online { .. }))
                .map(|d| (d.id, d.name.clone(), d.version.clone()))
                .collect();
            let outdated_count = online_pcs
                .iter()
                .filter(|(_, _, v)| v.is_empty() || crate::update::is_newer(crate::update::APP_VERSION, v))
                .count();
            set_head(
                ui,
                tr("远程运维与批量部署", "Fleet Management & Batch Deploy"),
                Some(tr(
                    "仅对已设本机为「我的设备」（免确认）的在线电脑生效，升级均为手动触发",
                    "Applies only to online PCs that auto-accept this computer; updates are strictly manual",
                )),
            );
            group(ui, |ui| {
                let batch_desc = if is_en() {
                    format!("{} online PC(s), {} older/unknown version", online_pcs.len(), outdated_count)
                } else {
                    format!("当前 {} 台在线电脑，其中 {} 台版本较旧或未知", online_pcs.len(), outdated_count)
                };
                Item::new(Lead::Icon(ic::REFRESH), tr("批量远程升级", "Batch Remote Update"))
                    .desc(&batch_desc)
                    .first(true)
                    .show(ui, |ui| {
                        let targets: Vec<(EndpointId, String)> = online_pcs
                            .iter()
                            .filter(|(_, _, v)| v.is_empty() || crate::update::is_newer(crate::update::APP_VERSION, v))
                            .map(|(id, name, _)| (*id, name.clone()))
                            .collect();
                        if Btn::new(tr("升级旧版设备", "Update Outdated"))
                            .enabled(!targets.is_empty())
                            .show(ui)
                            .clicked()
                        {
                            self.trigger_batch_remote_update(ui.ctx(), targets);
                        }
                    });
                let sync_desc = if snap.relays.is_empty() {
                    tr("同步本机公网中转开关到全部在线设备", "Sync public relay setting to all online PCs")
                } else {
                    tr("把本机自建中转列表和策略同步到全部在线设备", "Sync this PC's private relays and policy to all online PCs")
                };
                Item::new(Lead::Icon(ic::SERVER), tr("批量同步中转配置", "Sync Relay Config"))
                    .desc(sync_desc)
                    .show(ui, |ui| {
                        let targets: Vec<(EndpointId, String)> =
                            online_pcs.iter().map(|(id, name, _)| (*id, name.clone())).collect();
                        if Btn::new(tr("同步到全部在线设备", "Sync to Online PCs"))
                            .enabled(!targets.is_empty())
                            .show(ui)
                            .clicked()
                        {
                            self.sync_relays_to_all(ui.ctx(), snap, targets);
                        }
                    });
                Item::new(Lead::Icon(ic::SHIELD), tr("批量部署：仅被控模式", "Batch Deploy: Host-Only"))
                    .desc(tr("部署后的电脑隐藏主控入口，只接受远控", "Provisioned PCs hide viewer UI and only accept control"))
                    .show(ui, |ui| {
                        switch(ui, &mut self.deploy_opts.host_only, true, "deploy-host-only");
                    });
                Item::new(Lead::Icon(ic::SERVICE), tr("批量部署：安装后台服务", "Batch Deploy: Install Service"))
                    .desc(tr("自动安装系统服务，支持开机上线与锁屏/UAC 远控", "Install Windows service for boot-online, lock screen & UAC"))
                    .show(ui, |ui| {
                        switch(ui, &mut self.deploy_opts.install_service, true, "deploy-install-svc");
                    });
                if let Some(batch) = &snap.batch {
                    let rem = if batch.remaining_secs == 0 {
                        tr("已过期", "expired").to_string()
                    } else if batch.remaining_secs >= 3600 {
                        if is_en() {
                            format!("{}h left", batch.remaining_secs / 3600)
                        } else {
                            format!("剩余 {} 小时", batch.remaining_secs / 3600)
                        }
                    } else {
                        let mins = (batch.remaining_secs / 60).max(1);
                        if is_en() {
                            format!("{mins}m left")
                        } else {
                            format!("剩余 {mins} 分钟")
                        }
                    };
                    let status_desc = if is_en() {
                        format!(
                            "Enrolled {}/{} ({}){}",
                            batch.enrolled,
                            batch.max_devices,
                            rem,
                            if batch.usable { "" } else { " — inactive" }
                        )
                    } else {
                        format!(
                            "已注册 {}/{} 台（{}）{}",
                            batch.enrolled,
                            batch.max_devices,
                            rem,
                            if batch.usable { "" } else { " — 已失效" }
                        )
                    };
                    Item::new(Lead::Icon(ic::SHIELD), tr("当前批量注册码", "Active Batch Code"))
                        .desc(&status_desc)
                        .show(ui, |ui| {
                            if Btn::new(tr("撤销注册码", "Revoke")).show(ui).clicked() {
                                if super::backend::PREVIEW {
                                    self.b.preview_only();
                                } else {
                                    match self.b.request("batch-revoke") {
                                        Ok(reply) if reply.is_empty() => self.toast(Tone::Ok, tr(
                                            "已撤销批量注册码（已注册设备不受影响）", "Batch code revoked (enrolled devices kept)",
                                        )),
                                        _ => self.toast(Tone::Err, tr("撤销失败，请检查后台服务版本和连接", "Revocation failed; check the service version and connection")),
                                    }
                                }
                            }
                        });
                }
                Item::new(Lead::Icon(ic::COPY), tr("导出批量部署配置", "Export Batch Deploy Config"))
                    .desc(tr(
                        "生成含批量注册码与当前中转的 deploy.toml，放 exe 同目录双击或运行 deploy 命令即可",
                        "Generate deploy.toml with a batch enrollment code and current relays; place next to exe or run `deploy`",
                    ))
                    .show(ui, |ui| {
                        let export = Btn::new(tr("导出 deploy.toml", "Export deploy.toml")).show(ui).clicked();
                        let copy = Btn::new(tr("复制 PowerShell 命令", "Copy PowerShell")).look(Look::Primary).show(ui).clicked();
                        if !export && !copy { return; }
                        if super::backend::PREVIEW { self.b.preview_only(); return; }
                        let Ok(code) = self.b.request("batch-code-reuse") else {
                            self.toast(Tone::Err, tr("未能生成批量注册码，请检查后台服务是否在线且已更新", "Could not get a batch code; check that the service is online and up to date"));
                            return;
                        };
                        let code = code.trim();
                        if !rc_ident::batch_code::BatchCode::decode(code).is_ok_and(|c| c.controller.to_string() == snap.me) {
                            self.toast(Tone::Err, tr("未收到本机的有效批量注册码", "No valid batch code for this controller"));
                            return;
                        }
                        let cfg = self.build_deploy_config(snap, code.to_owned());
                        if export {
                            match crate::deploy::export_config(&cfg) {
                                Ok(path) => self.toast(Tone::Ok, format!("{} {}", tr("已导出至", "Saved to"), path.display())),
                                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
                            }
                        } else {
                            ui.ctx().copy_text(crate::deploy::render_powershell_command(&cfg));
                            self.toast(Tone::Ok, tr("已复制；命令含有效注册码，请仅交给管理员", "Copied; this command contains a live enrollment code. Share only with administrators."));
                        }
                    });
            });
        }

        let phase = self.self_update.snapshot();
        let controlling_others = !self.b.sessions().is_empty();
        let being_controlled = snap.hosting.is_some();
        let title = format!("Remote Control v{}", crate::update::APP_VERSION);
        let desc = match &phase {
            UpdatePhase::Idle => tr("仅支持手动检查更新，不在后台自动弹窗", "Check for updates manually; never prompts in background").to_string(),
            UpdatePhase::Checking => tr("正在检查更新…", "Checking for updates…").to_string(),
            UpdatePhase::UpToDate => tr("已是最新版本", "You are on the latest version").to_string(),
            UpdatePhase::Available(m) => {
                let next = m.version.trim().trim_start_matches('v');
                let note = m.notes.lines().next().map(str::trim).unwrap_or("");
                if is_en() {
                    if note.is_empty() {
                        format!("New version v{next} available")
                    } else {
                        format!("New version v{next} available · {note}")
                    }
                } else if note.is_empty() {
                    format!("发现新版本 v{next}")
                } else {
                    format!("发现新版本 v{next} · {note}")
                }
            }
            UpdatePhase::Downloading { version, done, total } => match total.filter(|&t| t > 0) {
                Some(t) => {
                    let pct = done.saturating_mul(100) / t;
                    if is_en() {
                        format!("Downloading v{version} · {pct}% ({:.1} / {:.1} MB)", *done as f64 / 1e6, t as f64 / 1e6)
                    } else {
                        format!("正在下载 v{version} · {pct}%（{:.1} / {:.1} MB）", *done as f64 / 1e6, t as f64 / 1e6)
                    }
                }
                None => {
                    if is_en() {
                        format!("Downloading v{version} ({:.1} MB)…", *done as f64 / 1e6)
                    } else {
                        format!("正在下载 v{version}（{:.1} MB）…", *done as f64 / 1e6)
                    }
                }
            },
            UpdatePhase::ReadyToApply(..) => tr("正在应用更新并重启…", "Applying update and restarting…").to_string(),
            UpdatePhase::Error(e) => {
                if is_en() {
                    format!("Update check failed: {e}")
                } else {
                    format!("更新失败：{e}")
                }
            }
        };
        let mut open_repo = false;
        set_head_with(ui, tr("关于", "About"), None, 0.0, |ui| {
            if set_head_link(ui, "GitHub", crate::update::GITHUB_URL).clicked() {
                open_repo = true;
            }
        });
        if open_repo && let Err(e) = crate::doctor::open_shell_target(crate::update::GITHUB_URL) {
            self.toast(Tone::Warn, format!("{e:#}"));
        }
        group(ui, |ui| {
            Item::new(Lead::Icon(ic::INFO), &title).desc(&desc).first(true).show(ui, |ui| match &phase {
                UpdatePhase::Idle => {
                    if Btn::new(tr("检查更新", "Check for Updates")).show(ui).clicked() {
                        self.self_update.start_check(ui.ctx());
                    }
                }
                UpdatePhase::Checking => {
                    Btn::new(tr("检查中…", "Checking…")).enabled(false).show(ui);
                }
                UpdatePhase::UpToDate => {
                    if Btn::new(tr("重新检查", "Check Again")).show(ui).clicked() {
                        self.self_update.start_check(ui.ctx());
                    }
                }
                UpdatePhase::Available(m) => {
                    if Btn::new(tr("重新检查", "Recheck")).show(ui).clicked() {
                        self.self_update.start_check(ui.ctx());
                    }
                    if Btn::new(tr("立即更新", "Update Now")).look(Look::Primary).show(ui).clicked() {
                        if controlling_others {
                            self.toast(
                                Tone::Warn,
                                tr("当前正在远控其他设备，请先关闭远控窗口后再更新", "Close active viewer windows before updating"),
                            );
                        } else {
                            let svc = self.b.service_installed() && !self.b.service_other();
                            if being_controlled
                                && let Err(e) = crate::update::can_apply_unattended(svc)
                            {
                                self.toast(Tone::Warn, format!("{e:#}"));
                            } else {
                                if being_controlled {
                                    self.toast(
                                        Tone::Info,
                                        tr("正在下载更新，完成后将短暂断开并自动重连", "Downloading update; remote session will reconnect automatically"),
                                    );
                                }
                                self.self_update.start_download(ui.ctx(), m.clone());
                            }
                        }
                    }
                }
                UpdatePhase::Downloading { .. } | UpdatePhase::ReadyToApply(..) => {
                    Btn::new(tr("更新中…", "Updating…")).enabled(false).show(ui);
                }
                UpdatePhase::Error(_) => {
                    if Btn::new(tr("重试", "Retry")).show(ui).clicked() {
                        self.self_update.start_check(ui.ctx());
                    }
                }
            });
        });
        ui.spacing_mut().item_spacing = spacing;
    }

    fn start_net_check(&self, ctx: &egui::Context, snap: &Snap, public_override: Option<bool>, lan_override: Option<bool>) {
        let own_relays = snap
            .relays
            .iter()
            .map(|r| crate::store::relay_urls(&r.url))
            .filter(|v| !v.is_empty())
            .collect();
        let input = crate::doctor::DoctorInput {
            public_relays: public_override.unwrap_or(snap.public),
            lan_visible: lan_override.unwrap_or(snap.lan),
            own_relays,
        };
        self.net_check.start(ctx, input);
    }

    fn handle_doctor_action(&mut self, ctx: &egui::Context, snap: &Snap, action: crate::doctor::FixAction) {
        use crate::doctor::FixAction;
        match action {
            FixAction::EnablePublicRelays => {
                self.b.act("set\tpublic\t1");
                self.toast(Tone::Ok, tr("已开启公网辅助连接，正在重新检测…", "Enabled Public Assist, re-testing…"));
                self.start_net_check(ctx, snap, Some(true), None);
            }
            FixAction::EnableLanDiscovery => {
                self.b.act("set\tlan\t1");
                self.toast(Tone::Ok, tr("已开启局域网发现，正在重新检测…", "Enabled LAN Discovery, re-testing…"));
                self.start_net_check(ctx, snap, None, Some(true));
            }
            FixAction::EnableIpv6 { .. } | FixAction::AllowFirewall | FixAction::SetPrivateNetwork => {
                let label = action.label().to_string();
                self.net_check.start_fix(ctx, action, label);
            }
            FixAction::CopyText { text, .. } => {
                ctx.copy_text(text.clone());
                self.toast(
                    Tone::Ok,
                    if is_en() {
                        format!("Copied: {text}")
                    } else {
                        format!("已复制：{text}")
                    },
                );
            }
            FixAction::OpenUrl { url, .. } => {
                if let Err(e) = crate::doctor::open_shell_target(&url) {
                    self.toast(Tone::Err, format!("{e:#}"));
                }
            }
            FixAction::OpenNetworkAdapters => {
                if let Err(e) = crate::doctor::open_shell_target("ncpa.cpl") {
                    self.toast(Tone::Err, format!("{e:#}"));
                }
            }
            FixAction::OpenNetworkSettings => {
                if let Err(e) = crate::doctor::open_shell_target("ms-settings:network-status") {
                    self.toast(Tone::Err, format!("{e:#}"));
                }
            }
            FixAction::JumpRelays => {
                self.jump_settings(SettingsTarget::Relays);
            }
        }
    }

    fn net_check_panel(
        &mut self,
        ui: &mut egui::Ui,
        rep: &crate::doctor::DoctorReport,
        busy: bool,
        pending_action: &mut Option<crate::doctor::FixAction>,
        copy_report: &mut Option<String>,
    ) {
        use crate::doctor::{FixAction, Level};
        let c = pal();
        // `.doc`: under the network check line, past its icon (padding 4 16 16 48).
        let top = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, c.sep));
        // Icon, its colour, and the tint of the card it is on.
        let look = |l: Level| match l {
            Level::Ok => (ic::OK, c.green, c.green_tint),
            Level::Warn => (ic::WARN, c.amber_text, c.amber_tint),
            Level::Err => (ic::ERR, c.danger, c.red_tint),
            Level::Info => (ic::INFO, w_accent_text(), w_accent_tint()),
        };
        Frame::new().inner_margin(Margin { left: 48, right: 16, top: 4, bottom: 16 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);

            // `.doc-verdict`: the overall result on its colour, 复制报告 at the top right.
            let (v_icon, v_fg, v_bg) = look(rep.level);
            Frame::new().fill(v_bg).corner_radius(14).inner_margin(Margin { left: 14, right: 10, top: 12, bottom: 12 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let full = ui.available_rect_before_wrap();
                let mut acts = ui.new_child(
                    UiBuilder::new().max_rect(Rect::from_min_size(full.min, vec2(full.width(), 30.0))).layout(Layout::right_to_left(Align::Min)),
                );
                if Btn::new(tr("复制报告", "Copy Report")).icon(ic::COPY).look(Look::Ghost).height(30.0).show(&mut acts).clicked() {
                    *copy_report = Some(rep.to_plain_text());
                }
                let text_x = full.left() + 19.0 + 10.0;
                let text_w = (acts.min_rect().left() - 10.0 - text_x).max(60.0);
                glyph(ui.painter(), pos2(full.left() + 9.5, full.top() + 10.5), v_icon, 17.0, v_fg);
                let mut y = full.top();
                let h = set_text(ui, &rep.headline, font(13.5), c.text, 19.6, text_w);
                let hh = h.size().y;
                ui.painter().galley(pos2(text_x, y), h, c.text);
                y += hh;
                if !rep.summary.is_empty() {
                    let s = set_text(ui, &rep.summary, font(12.0), c.text2, 17.4, text_w);
                    let sh = s.size().y;
                    ui.painter().galley(pos2(text_x, y), s, c.text2);
                    y += sh;
                }
                ui.allocate_exact_size(vec2(full.width(), (y - full.top()).max(30.0)), Sense::hover());
            });

            // `.doc-issue`: what to fix, each on a faint card ringed in its colour.
            let expanded: Vec<_> = rep
                .items
                .iter()
                .filter(|it| matches!(it.level, Level::Err | Level::Warn) || (it.level == Level::Info && (!it.guidance.is_empty() || !it.actions.is_empty())))
                .collect();
            for item in expanded {
                ui.add_space(8.0);
                let (icon, fg, ring) = look(item.level);
                let card = Frame::new().fill(w_row_hover()).corner_radius(14).inner_margin(Margin::symmetric(13, 11)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let w = ui.available_width();
                    let g = set_text(ui, &item.title, font(13.0), c.text, 18.85, w - 24.0);
                    let (head, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
                    glyph(ui.painter(), pos2(head.left() + 8.0, head.center().y), icon, 15.0, fg);
                    ui.painter().galley(pos2(head.left() + 24.0, head.top()), g, c.text);
                    if !item.detail.is_empty() {
                        ui.add_space(2.0);
                        set_para(ui, &item.detail, font(12.0), c.text2, 17.4, 24.0);
                    }
                    if !item.guidance.is_empty() {
                        ui.add_space(4.0);
                        set_para(ui, &item.guidance, font(12.5), c.text, 18.1, 24.0);
                    }
                    if !item.actions.is_empty() {
                        ui.add_space(9.0);
                        let at = ui.cursor().min + vec2(24.0, 0.0);
                        let mut row = ui.new_child(
                            UiBuilder::new()
                                .max_rect(Rect::from_min_size(at, vec2(w - 24.0, f32::INFINITY)))
                                .layout(Layout::left_to_right(Align::Min).with_main_wrap(true)),
                        );
                        row.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        for act in &item.actions {
                            let is_direct_fix = matches!(
                                act,
                                FixAction::EnablePublicRelays
                                    | FixAction::EnableLanDiscovery
                                    | FixAction::EnableIpv6 { .. }
                                    | FixAction::AllowFirewall
                                    | FixAction::SetPrivateNetwork
                            );
                            let mut btn = Btn::new(act.label()).height(30.0);
                            if is_direct_fix {
                                btn = btn.look(Look::Primary).enabled(!busy);
                                if act.needs_admin() {
                                    btn = btn.icon(ic::SHIELD);
                                }
                            } else if matches!(act, FixAction::CopyText { .. }) {
                                btn = btn.icon(ic::COPY);
                            } else if matches!(act, FixAction::OpenUrl { .. } | FixAction::OpenNetworkAdapters | FixAction::OpenNetworkSettings) {
                                btn = btn.icon(ic::LINK);
                            }
                            if btn.show(&mut row).clicked() {
                                *pending_action = Some(act.clone());
                            }
                        }
                        let h = row.min_rect().height();
                        ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    }
                });
                ui.painter().rect_stroke(card.response.rect, 14.0, Stroke::new(1.0, ring), StrokeKind::Inside);
            }

            // `.doc-pass`: what is fine, one short line each.
            let compact: Vec<_> = rep
                .items
                .iter()
                .filter(|it| it.level == Level::Ok || (it.level == Level::Info && it.guidance.is_empty() && it.actions.is_empty()))
                .collect();
            if !compact.is_empty() {
                ui.add_space(8.0);
                Frame::new().fill(w_row_hover()).corner_radius(14).inner_margin(Margin::symmetric(13, 7)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let w = ui.available_width();
                    for item in compact {
                        let (icon, col) = if item.level == Level::Ok { (ic::OK, c.green) } else { (ic::INFO, w_accent_text()) };
                        let line = if item.detail.is_empty() { item.title.clone() } else { format!("{}  ·  {}", item.title, item.detail) };
                        let g = set_text(ui, &line, font(12.5), c.text2, 24.4, w - 22.0);
                        let (rect, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
                        glyph(ui.painter(), pos2(rect.left() + 7.0, rect.top() + 12.2), icon, 13.0, col);
                        ui.painter().galley(pos2(rect.left() + 22.0, rect.top()), g, c.text2);
                    }
                });
            }

            // `.doc-foot`: the technical details toggle, and how long it took.
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = if self.net_check.show_raw {
                    tr("收起技术详情", "Hide Technical Details")
                } else {
                    tr("查看技术详情", "Show Technical Details")
                };
                if Btn::new(label).look(Look::Ghost).height(28.0).show(ui).clicked() {
                    self.net_check.show_raw = !self.net_check.show_raw;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ms = rep.elapsed_ms;
                    let note = if is_en() { format!("Completed in {ms} ms") } else { format!("耗时 {ms} ms") };
                    ui.label(RichText::new(note).size(11.5).color(c.text3));
                });
            });
            if self.net_check.show_raw && !rep.raw_lines.is_empty() {
                ui.add_space(4.0);
                Frame::new().fill(c.field).corner_radius(10).inner_margin(Margin::symmetric(11, 9)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let g = set_text(ui, &rep.raw_lines.join("\n"), FontId::monospace(11.5), c.text2, 18.4, ui.available_width());
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
                    ui.painter().galley(rect.min, g, c.text2);
                });
            }
        });
    }

    /// 设置 → 自建中转: the relays this computer owns, tried top to bottom.
    /// A relay code pasted under them adds one; each can go (with 撤回).
    fn relays(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        let job = self.b.job().filter(|j| j.what.starts_with("relay-"));
        let running = job.as_ref().is_some_and(|j| j.answer.is_none());
        if let Some(j) = &job
            && let Some(answer) = &j.answer
        {
            match (j.what.as_str(), answer) {
                ("relay-claim", Ok(url)) => {
                    let host = host_of(url);
                    self.toast(Tone::Ok, if is_en() { format!("Added relay {host}") } else { format!("已添加中转 {host}") });
                    self.adding_relay = false;
                    self.relay_paste.clear();
                }
                (_, Err(e)) => {
                    self.toast(Tone::Err, e.clone());
                }
                _ => {}
            }
            self.b.clear_job();
        }
        let relays: Vec<_> = snap.relays.iter().filter(|r| !self.hidden_relay(&r.url)).cloned().collect();
        // The node probes the relays every few seconds; 重新测速 asks it to now.
        let probing = self.relay_probe_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1));

        let mut manual_refresh = false;
        set_head_with(
            ui,
            tr("自建中转", "Private Relays"),
            Some(tr(
                "直连受阻时走中转；未设首选时每次连接自动选最快的",
                "Used when direct P2P fails; without a primary, each connection takes the fastest",
            )),
            if relays.is_empty() { 0.0 } else { 26.0 },
            |ui| {
                if relays.is_empty() {
                    return;
                }
                if probing {
                    // `.sh-act.spinning`: turned off while its icon turns, once in .75s.
                    let tip = tr("测速中…", "Probing…");
                    let (rect, r) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, false, tip));
                    let mut p = ui.painter().clone();
                    p.multiply_opacity(0.42);
                    let turn = (ui.input(|i| i.time) / 0.75).fract() as f32 * std::f32::consts::TAU;
                    w_glyph(&p, rect.center(), ic::REFRESH, 13.0, pal().text2, turn);
                    ui.ctx().request_repaint();
                    r.on_hover_text(tip);
                } else if icon_button(ui, ic::REFRESH, 26.0, 13.0, tr("重新测速", "Re-test latency"), false).clicked() {
                    manual_refresh = true;
                }
            },
        );
        if manual_refresh && !relays.is_empty() && !probing {
            self.relay_probe_at = Some(Instant::now());
            self.b.act("relay-probe");
        }
        let relay_hi = self.settings_highlight(ui.ctx(), SettingsTarget::Relays);
        let relay_resp = group_highlighted(ui, relay_hi, |ui| {
            for (i, r) in relays.iter().enumerate() {
                let primary = matches!(r.state.as_str(), "home" | "pdown");
                let via = host_of(&r.via);
                let (state, color): (String, _) = match r.state.as_str() {
                    "home" => (tr("首选 · 已连接", "Primary · Connected").into(), pal().green),
                    "on" => (tr("已连接", "Connected").into(), pal().green),
                    "pdown" if !r.via.is_empty() => (
                        if is_en() { format!("Primary unavailable, using {via} for now") } else { format!("首选不可用，临时走 {via}") },
                        pal().amber,
                    ),
                    "pdown" => (tr("首选不可用", "Primary unavailable").into(), pal().amber),
                    "down" => (tr("未连接", "Not connected").into(), pal().amber),
                    "fail" => (tr("连接失败", "Connection failed").into(), pal().amber),
                    _ => (tr("正在连接…", "Connecting…").into(), pal().gone),
                };
                let desc_suffix = match r.rtt_ms {
                    Some(ms) => {
                        let ms = ms.max(1);
                        let sc = if ms >= 200 { pal().amber_text } else { pal().text2 };
                        Some((format!(" · {ms} ms"), sc))
                    }
                    None if r.state == "wait" => Some((tr(" · 测速中…", " · Testing…").to_string(), pal().text2)),
                    None if matches!(r.state.as_str(), "down" | "pdown") => Some((tr(" · 超时", " · Timed out").to_string(), pal().amber_text)),
                    None => None,
                };
                let host = host_of(&r.url);
                let (mut remove, mut pick, mut unpick) = (false, false, false);
                let line = Item {
                    title_font: FontId::monospace(13.0),
                    desc: Some((&state, if color == pal().amber { pal().amber_text } else { pal().text2 })),
                    desc_suffix,
                    ..Item::new(Lead::Dot(color), &host).first(i == 0)
                };
                line.show(ui, |ui| {
                    let rem_acc = if is_en() { format!("Remove {host}") } else { format!("移除 {host}") };
                    remove = icon_button(ui, ic::DEL, 32.0, 14.0, &rem_acc, true).clicked();
                    if primary {
                        let acc = if is_en() { format!("Clear {host} as primary") } else { format!("取消首选 {host}") };
                        unpick = Btn::new(tr("取消首选", "Clear Primary"))
                            .look(Look::Ghost)
                            .name(acc)
                            .show(ui)
                            .on_hover_text(tr("不设首选：每次连接自动选最快的中转", "No primary: each connection takes the fastest relay"))
                            .clicked();
                    } else {
                        let pick_acc = if is_en() { format!("Set {host} as primary") } else { format!("设为首选 {host}") };
                        pick = Btn::new(tr("设为首选", "Set as Primary"))
                            .look(Look::Ghost)
                            .name(pick_acc)
                            .show(ui)
                            .on_hover_text(tr(
                                "走中转时固定走它；它不可用时自动换到别的中转",
                                "Relayed traffic goes through it; another relay takes over while it is down",
                            ))
                            .clicked();
                    }
                });
                if pick {
                    self.b.act(&format!("relay-use\t{}", r.url));
                    let msg = if is_en() { format!("Set {host} as primary") } else { format!("已将 {host} 设为首选") };
                    self.toast(Tone::Ok, msg);
                }
                if unpick {
                    self.b.act("relay-no-primary");
                    self.toast(Tone::Ok, tr("已取消首选：每次连接自动选最快的中转", "Primary cleared: each connection takes the fastest relay"));
                }
                if remove {
                    let msg = if is_en() { format!("Removed relay {host}") } else { format!("已移除中转 {host}") };
                    self.undoable(Undoable::Relay(r.url.clone()), msg);
                }
            }
            let first = relays.is_empty();
            let adding = self.adding_relay;
            // `.item.add-form`: slides down into place (.3s) when opened.
            reveal(ui, Id::new("relay-add-form"), adding, 0.0, |ui| {
                let c = pal();
                let w = ui.available_width();
                // padding 12, a 32px field, 5px, the 17.4px hint, 12.
                let (rect, _) = ui.allocate_exact_size(vec2(w, 78.4), Sense::hover());
                if !first {
                    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.sep));
                }
                let top = rect.top() + 12.0;
                glyph(ui.painter(), pos2(rect.left() + 25.0, top + 9.0), ic::SERVER, 17.0, w_accent_text());
                let inner = Rect::from_min_max(pos2(rect.left() + 48.0, top), pos2(rect.right() - 14.0, top + 32.0));
                ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let ready = !running && !self.relay_paste.trim().is_empty();
                    let add = if running {
                        Btn::new(tr("添加中…", "Adding…")).busy().enabled(false).show(ui)
                    } else {
                        Btn::new(tr("添加", "Add")).look(Look::Primary).enabled(ready).show(ui)
                    };
                    let cancel = Btn::new(tr("取消", "Cancel")).look(Look::Ghost).show(ui).clicked();
                    ui.add_space(6.0);
                    let hint = RichText::new(tr("粘贴中转码", "Paste relay code")).color(c.text3);
                    let edit = TextEdit::singleline(&mut self.relay_paste).hint_text(hint);
                    let e = set_field(ui, edit, vec2(ui.available_width(), 32.0), 12, font(14.0), !running);
                    if ui.ctx().memory(|m| m.focused().is_none()) && !running && self.relay_paste.is_empty() {
                        e.request_focus();
                    }
                    let enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let esc = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if cancel || esc {
                        self.adding_relay = false;
                        self.relay_paste.clear();
                    }
                    if (add.clicked() || enter) && ready {
                        self.b.start_job(format!("relay-claim\t{}", self.relay_paste.replace(['\t', '\r', '\n'], " ")));
                    }
                });
                // The hint, with the command in the code font.
                let (before, after) = if is_en() { ("Run ", " on your relay server to get a relay code") } else { ("在自建中转服务器上运行 ", " 获取中转码") };
                let fmt = |f: FontId| TextFormat { font_id: f, color: c.text2, line_height: Some(17.4), ..Default::default() };
                let mut job = LayoutJob::default();
                job.append(before, 0.0, fmt(font(12.0)));
                job.append("rc-relay ui", 0.0, fmt(FontId::monospace(12.0)));
                job.append(after, 0.0, fmt(font(12.0)));
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.left() + 48.0, top + 32.0 + 5.0), g, c.text2);
            });
            if !adding && set_add_row(ui, tr("添加中转服务器", "Add Private Relay"), 16.0, first, None).clicked() {
                self.adding_relay = true;
            }
        });
        if self.scroll_to_settings == Some(SettingsTarget::Relays) {
            self.scroll_to_settings = None;
            ui.scroll_to_rect(relay_resp.rect, Some(Align::Center));
        }
    }

    /// 设置 → 虚拟屏: SudoVDA driver state, active virtual displays, and local persistent display form.
    fn vdisplays(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        set_head(ui, tr("虚拟屏", "Virtual Displays"), None);
        let vd_hi = self.settings_highlight(ui.ctx(), SettingsTarget::Vdisplay);
        let vd = snap.vdriver.as_ref();
        let status = vd.map_or("not_installed", |v| v.status.as_str());
        let busy = self.b.vdisplay_busy() || status == "installing";
        let installed = status == "installed";
        let failed = status == "failed";
        let fail_err = vd.map(|v| v.error.as_str()).unwrap_or("");
        if !installed {
            self.vdisp_add_open = false;
            self.vdisp_form_init = false;
        }

        let vd_resp = group_highlighted(ui, vd_hi, |ui| {
            let c = pal();
            // The driver line: its title with a "?" that opens what it is for.
            let drv_title = tr("虚拟屏驱动", "Virtual Display Driver");
            let help_open = self.vdisp_info_open && !failed;
            let mut line = Item::new(Lead::Icon(ic::DESKTOP), drv_title).first(true).right_width(300.0);
            if !failed {
                line = line.title_info(help_open, tr("虚拟屏说明", "About virtual displays"));
            }
            let info = line.show(ui, |ui| {
                if busy {
                    Btn::new(tr("处理中…", "Working…")).busy().enabled(false).show(ui);
                } else if installed {
                    if Btn::new(tr("卸载", "Uninstall")).look(Look::Ghost).show(ui).clicked() {
                        self.b.vdisplay_driver(false, snap.service);
                    }
                    ui.label(RichText::new(tr("已安装", "Installed")).font(font(13.0)).color(c.green));
                } else if failed {
                    let mut btn = Btn::new(tr("重试", "Retry")).look(Look::Primary);
                    if !snap.service {
                        btn = btn.icon(ic::SHIELD);
                    }
                    if btn.show(ui).clicked() {
                        self.b.vdisplay_driver(true, snap.service);
                    }
                    if icon_button(ui, ic::INFO, 28.0, 14.0, tr("查看失败原因", "Show failure details"), false).clicked() {
                        self.vdisp_err_open = !self.vdisp_err_open;
                    }
                    ui.label(RichText::new(tr("安装失败", "Failed")).font(font(13.0)).color(c.danger));
                } else {
                    let mut btn = Btn::new(tr("安装", "Install")).look(Look::Primary);
                    if !snap.service {
                        btn = btn.icon(ic::SHIELD);
                    }
                    if btn.show(ui).clicked() {
                        self.b.vdisplay_driver(true, snap.service);
                    }
                }
            });
            if info.is_some_and(|r| r.clicked()) {
                self.vdisp_info_open = !self.vdisp_info_open;
            }

            // `.vd-help`: what the driver is for, on a faint band (slides down).
            reveal(ui, Id::new("vd-help"), help_open, 0.0, |ui| {
                let info_text = tr(
                    "安装后支持：\n· 未连接显示器或笔记本合盖时，仍可远程查看桌面\n· 为电脑添加虚拟屏，将其他设备用作副屏\n如无需要，可不安装",
                    "Enables:\n· Remote desktop even with no monitor or laptop lid closed\n· Extra virtual displays for phones or other PCs as side screens\nOptional if you don't need it",
                );
                let lines: Vec<&str> = info_text.lines().collect();
                let (body, last) = lines.split_at(lines.len().saturating_sub(1));
                let hide = set_band(ui, &body.join("\n"), c.text2, last.first().copied().unwrap_or(""), tr("收起", "Hide"));
                if hide {
                    self.vdisp_info_open = false;
                }
            });
            reveal(ui, Id::new("vd-err"), failed && self.vdisp_err_open, 0.0, |ui| {
                let msg = if fail_err.is_empty() {
                    tr("安装未完成，可尝试以管理员身份运行 remote-control vdisplay install", "Install did not complete; try running remote-control vdisplay install as administrator").to_string()
                } else {
                    fail_err.to_string()
                };
                if set_band(ui, &msg, c.danger, "", tr("收起", "Hide")) {
                    self.vdisp_err_open = false;
                }
            });

            if snap.vdisplay_recovery
                && Btn::new(tr("恢复显示布局", "Restore display layout")).enabled(!busy).show(ui).clicked()
            {
                self.b.vdisplay_recover();
            }
            if !installed {
                return;
            }

            for d in &snap.vdisplays {
                // `.vd-tag.host / .auto / .temp`.
                let (kind_tag, tag_bg, tag_fg) = match d.kind.as_str() {
                    "persistent" => (tr("常驻", "Pinned"), w_accent_tint(), c.text),
                    "auto" => (tr("自动", "Auto"), c.green_tint, c.green),
                    _ => (tr("临时", "Temp"), rgba(0xaf82ff, 0.18), hex(0xb99bff)),
                };
                let title = if is_en() {
                    format!("Virtual {}", d.slot)
                } else {
                    format!("虚拟屏 {}", d.slot)
                };
                let src_desc = if d.kind == "persistent" {
                    tr("本机新建，手动关闭前一直保留", "Created locally; kept until closed").to_string()
                } else {
                    let who = if d.source_name.is_empty() {
                        tr("控制端", "Controller").to_string()
                    } else {
                        d.source_name.clone()
                    };
                    match (d.kind.as_str(), d.expires_in_secs) {
                        ("auto", Some(s)) => {
                            if is_en() {
                                format!("Auto-created by {who}, removing in {s}s")
                            } else {
                                format!("{who}自动创建，{s} 秒后删除")
                            }
                        }
                        ("auto", None) => {
                            if is_en() {
                                format!("Auto-created by {who}, removed on physical display or 2 min after disconnect")
                            } else {
                                format!("{who}自动创建，接上物理屏或断开 2 分钟后删除")
                            }
                        }
                        (_, Some(s)) => {
                            if is_en() {
                                format!("Created by {who}, removing in {s}s")
                            } else {
                                format!("{who}新建，{s} 秒后删除")
                            }
                        }
                        (_, None) => {
                            if is_en() {
                                format!("Created by {who}, removed 2 min after disconnect")
                            } else {
                                format!("{who}新建，断开 2 分钟后删除")
                            }
                        }
                    }
                };
                let desc = format!("{}×{} · {}Hz · {src_desc}", d.width, d.height, d.hz);
                Item::new(Lead::Icon(ic::DESKTOP), &title)
                    .sub()
                    .title_badge(kind_tag, tag_bg, tag_fg)
                    .desc(&desc)
                    .right_width(120.0)
                    .show(ui, |ui| {
                        if Btn::new(tr("关闭", "Close")).enabled(!busy).show(ui).clicked() {
                            self.b.vdisplay_close(d.id.clone());
                        }
                    });
            }

            let at_limit = snap.vdisplays.len() >= crate::vdisplay::MAX_VIRTUAL_DISPLAYS;
            let form_open = self.vdisp_add_open && !at_limit;
            if form_open && !self.vdisp_form_init {
                let (lw, lh, lhz) = vd
                    .map(|v| (v.last_width, v.last_height, v.last_hz))
                    .unwrap_or((crate::vdisplay::DEFAULT_WIDTH, crate::vdisplay::DEFAULT_HEIGHT, crate::vdisplay::DEFAULT_HZ));
                self.vdisp_w = lw.to_string();
                self.vdisp_h = lh.to_string();
                self.vdisp_hz = lhz.to_string();
                self.vdisp_form_init = true;
            }
            // `.item.vd-form` (padding 8 14 10 42), its rows `.vd-row` (padding 4 6).
            reveal(ui, Id::new("vd-form"), form_open, 0.0, |ui| {
                let top = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, c.sep));
                Frame::NONE.inner_margin(Margin { left: 48, right: 20, top: 8, bottom: 10 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                    let parsed_w = self.vdisp_w.trim().parse::<u16>().ok();
                    let parsed_h = self.vdisp_h.trim().parse::<u16>().ok();
                    let parsed_hz = self.vdisp_hz.trim().parse::<u16>().ok();

                    set_vd_row(ui, tr("分辨率", "Size"), |ui| {
                        for &(pw, ph, label) in &[
                            (1280u16, 720u16, "1280×720"),
                            (1920, 1080, "1920×1080"),
                            (2560, 1440, "2560×1440"),
                            (2560, 1600, "2560×1600"),
                            (3840, 2160, "3840×2160"),
                        ] {
                            if set_chip(ui, label, parsed_w == Some(pw) && parsed_h == Some(ph)).clicked() {
                                self.vdisp_w = pw.to_string();
                                self.vdisp_h = ph.to_string();
                            }
                        }
                    });
                    set_vd_row(ui, "", |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        set_num(ui, &mut self.vdisp_w);
                        ui.label(RichText::new("×").size(12.0).color(c.text2));
                        set_num(ui, &mut self.vdisp_h);
                    });
                    set_vd_row(ui, tr("刷新率", "Refresh"), |ui| {
                        for &phz in &[60u16, 120, 144, 165, 240] {
                            if set_chip(ui, &phz.to_string(), parsed_hz == Some(phz)).clicked() {
                                self.vdisp_hz = phz.to_string();
                            }
                        }
                    });
                    set_vd_row(ui, "", |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        set_num(ui, &mut self.vdisp_hz);
                        ui.label(RichText::new("Hz").size(12.0).color(c.text2));
                    });

                    let spec_ok = match (parsed_w, parsed_h, parsed_hz) {
                        (Some(w), Some(h), Some(hz)) => crate::vdisplay::validate_spec(w, h, hz),
                        (Some(_), Some(_), None) => Err(anyhow::anyhow!("{}", tr("刷新率范围：60 到 240 Hz", "Refresh rate: 60 to 240 Hz"))),
                        _ => Err(anyhow::anyhow!("{}", tr("分辨率范围：1280×720 到 3840×2160（横竖都可以）", "Resolution: 1280×720 to 3840×2160 (landscape or portrait)"))),
                    };
                    // `.vd-err`: always 16px, so the form keeps its height.
                    let (err_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                    if let Err(err) = &spec_ok {
                        ui.painter().text(err_rect.left_center() + vec2(58.0, 0.0), Align2::LEFT_CENTER, format!("{err}"), font(11.5), c.danger);
                    }

                    // `.vd-btns` (padding 10 6 2): the note on the left, 取消 and 创建.
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add_space(-6.0);
                        ui.label(RichText::new(tr("手动关闭前一直保留，重启后自动恢复", "Kept until closed; auto-restored on reboot")).size(11.5).color(c.text2));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if Btn::new(tr("创建", "Create")).look(Look::Primary).height(30.0).enabled(!busy && spec_ok.is_ok()).show(ui).clicked()
                                && let Ok((w, h, hz)) = spec_ok
                            {
                                self.b.vdisplay_add(w, h, hz);
                                self.vdisp_add_open = false;
                                self.vdisp_form_init = false;
                            }
                            if Btn::new(tr("取消", "Cancel")).look(Look::Ghost).height(30.0).show(ui).clicked() {
                                self.vdisp_add_open = false;
                                self.vdisp_form_init = false;
                            }
                        });
                    });
                    ui.add_space(2.0);
                });
            });
            if !form_open {
                let note = at_limit.then(|| tr("最多 4 块虚拟屏", "Max 4 virtual displays"));
                if set_add_row(ui, tr("新建虚拟屏", "New virtual display"), 48.0, false, note).clicked() {
                    self.vdisp_add_open = true;
                    self.vdisp_form_init = false;
                }
            }
        });
        if self.scroll_to_settings == Some(SettingsTarget::Vdisplay) {
            self.scroll_to_settings = None;
            ui.scroll_to_rect(vd_resp.rect, Some(Align::Center));
        }
    }

    /// The toasts (`.toast`): dark islands stacked under the title bar, in
    /// the middle of the window, the newest at the bottom. One opens out of
    /// its top like the demo's `island` and shrinks away upwards (`.out`).
    fn toasts(&mut self, ctx: &egui::Context, _area: Rect) {
        if self.toasts.is_empty() {
            return;
        }
        let now = Instant::now();
        let screen = ctx.content_rect();
        // Repaint at full rate only while moving; a still toast wakes when its time is up.
        let mut animating = false;
        let mut next_due: Option<Duration> = None;
        let mut y = screen.top() + host::CAPTION_H + 8.0;
        let mut undone = Vec::new();
        for t in &mut self.toasts {
            // Frames come at least once a second while shown; a longer gap was minimized.
            let dt = now.saturating_duration_since(t.last_tick).as_secs_f32().min(1.0);
            t.last_tick = now;
            let age = t.born.elapsed().as_secs_f32();
            animating |= age < TOAST_IN || t.closing.is_some();
            // In: the transform eases over the whole .6 s; the opacity is
            // full by 45 % of it (`@keyframes island`).
            let p = chrome_spring_soft((age / TOAST_IN).min(1.0));
            let (mut sx, mut sy, mut ty) = (0.35 + 0.65 * p, 0.5 + 0.5 * p, -14.0 * (1.0 - p));
            let mut alpha = chrome_spring_soft((age / (0.45 * TOAST_IN)).min(1.0)).clamp(0.0, 1.0);
            if let Some(c) = t.closing {
                // Out: `opacity .25s`, `transform .3s var(--ease)`, cut off
                // when the toast is taken away.
                let s = c.elapsed().as_secs_f32();
                let k = chrome_ease_demo((s / 0.3).min(1.0));
                (sx, sy, ty) = (sx * (1.0 - 0.15 * k), sy * (1.0 - 0.4 * k), ty - 10.0 * k);
                alpha *= 1.0 - chrome_ease((s / 0.25).min(1.0));
            }
            let origin = pos2(screen.center().x, y);
            let content_k = 0.5 * (sx + sy);
            let lift = egui::emath::TSTransform::new(origin.to_vec2() * (1.0 - content_k) + vec2(0.0, sy * ty), content_k);
            let (mut close, mut undo) = (false, false);
            let r = egui::Area::new(Id::new(("toast", t.id)))
                .order(Order::Foreground)
                .pivot(Align2::CENTER_TOP)
                .fixed_pos(origin)
                .constrain(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    ui.set_opacity(alpha);
                    let bg = ui.painter().add(egui::Shape::Noop);
                    let light = theme::light();
                    let text_col = if light { hex(0x1d1d1f) } else { hex(0xf5f5f7) };
                    let undo_col = if light { hex(0x0066d6) } else { hex(0x6cb6ff) };
                    let inner = ui.with_visual_transform(lift, |ui| {
                        let v = if t.undo.is_some() { 3 } else { 4 };
                        Frame::new().inner_margin(Margin { left: 12, right: 6, top: v, bottom: v }).show(ui, |ui| {
                            ui.spacing_mut().interact_size.y = 26.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (c, color) = chrome_toast_tone(t.tone);
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                glyph(ui.painter(), r.center(), c, 16.0, color);
                                // `max-width: 480px` for the whole capsule.
                                let room = 480.0 - 18.0 - 16.0 - 8.0 - 8.0 - 24.0 - if t.undo.is_some() { 64.0 } else { 0.0 };
                                let g = ui.painter().layout(t.text.clone(), font(13.0), text_col, room);
                                let (r, _) = ui.allocate_exact_size(vec2(g.size().x, g.size().y.max(26.0)), Sense::hover());
                                ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, text_col);
                                if t.undo.is_some() {
                                    undo = Btn::new(tr("撤回", "Undo")).look(Look::Link).height(26.0).color(undo_col).show(ui).clicked();
                                }
                                close = chrome_toast_close(ui).clicked();
                            });
                        })
                    });
                    // Light frosted capsule with an outside-only soft drop shadow.
                    let rect = inner.inner.response.rect;
                    let rect = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height().max(34.0)));
                    let q = |p: Pos2| pos2(origin.x + sx * (p.x - origin.x), origin.y + sy * (p.y - origin.y + ty));
                    let island = Rect::from_min_max(q(rect.min), q(rect.max));
                    let rad = (island.height() / 2.0).min(17.0 * sx.min(sy));
                    let (bg_col, border_col, rim_col, sh_col) = if light {
                        (rgba(0xffffff, 0.86), rgba(0x000000, 0.08), rgba(0xffffff, 0.90), rgba(0x282c36, 0.12))
                    } else {
                        (rgba(0x2c303c, 0.72), rgba(0xffffff, 0.16), rgba(0xffffff, 0.14), rgba(0x000000, 0.24))
                    };
                    let shadow = w_shadow(island, rad, WShadow::outer(0.0, 6.0, 18.0, -2.0, sh_col));
                    let fill = egui::Shape::Rect(egui::epaint::RectShape::new(
                        island,
                        rad,
                        bg_col,
                        Stroke::new(1.0, border_col),
                        StrokeKind::Inside,
                    ));
                    ui.painter().set(bg, egui::Shape::Vec(vec![shadow, fill, chrome_top_light(island, rad, rim_col)]));
                });
            let hovered = r.response.contains_pointer();
            if t.closing.is_none() {
                // Frames come with pointer moves: the pointer on it at the last
                // frame stayed until this one.
                if !t.hovered {
                    t.shown += dt;
                }
                t.hovered = hovered;
                if undo {
                    t.acted = true;
                    if let Some(id) = t.undo.take() {
                        undone.push(id);
                    }
                }
                if close || undo || t.shown >= t.life {
                    t.closing = Some(now);
                    animating = true;
                } else if !hovered {
                    let rem = Duration::from_secs_f32(t.life - t.shown);
                    next_due = Some(next_due.map_or(rem, |m| m.min(rem)));
                }
            }
            y += r.response.rect.height().max(40.0) + 8.0;
        }
        for id in undone {
            self.b.cancel_undoable(id);
        }
        // Gone: a deletion without 撤回 is carried out now.
        let mut gone = Vec::new();
        self.toasts.retain_mut(|t| {
            let done = t.closing.is_some_and(|c| c.elapsed().as_secs_f32() >= TOAST_OUT);
            if done
                && !t.acted
                && let Some(id) = t.undo.take()
            {
                gone.push(id);
            }
            !done
        });
        for id in gone {
            self.b.commit_undoable(id);
        }
        if animating {
            ctx.request_repaint();
        } else if let Some(d) = next_due {
            ctx.request_repaint_after(d);
        }
    }
}

/// `relay.example.com:7843` of `https://relay.example.com:7843/`.
/// The hosts of a relay's addresses (comma-separated URLs), for showing.
fn host_of(urls: &str) -> String {
    let host = |url: &str| {
        let s = url.split_once("://").map_or(url, |(_, r)| r);
        s.split(['/', '?']).next().unwrap_or(s).to_string()
    };
    urls.split(',').filter(|u| !u.trim().is_empty()).map(|u| host(u.trim())).collect::<Vec<_>>().join(" · ")
}

fn self_form_icon(form: u8) -> char {
    self_form_icon_with(form, crate::discovery::local_device_form)
}

fn self_form_icon_with(form: u8, fallback: impl FnOnce() -> u8) -> char {
    let effective = if form == rc_proto::proto::FORM_UNKNOWN {
        fallback()
    } else {
        form
    };
    match effective {
        rc_proto::proto::FORM_LAPTOP => ic::LAPTOP,
        _ => ic::DESKTOP,
    }
}

fn mobile_uncontrollable_msg(form: u8) -> &'static str {
    if form == rc_proto::proto::FORM_TABLET {
        tr("平板只能控制电脑，不能被控制", "Tablets can control PCs but can't be controlled")
    } else {
        tr("手机只能控制电脑，不能被控制", "Phones can control PCs but can't be controlled")
    }
}

// ---- 5-Axis OKLCH Ambient Theme UI Controls ----

enum ThemeDiyAction {
    Drag(theme::ThemeAxes),
    Save(theme::ThemeAxes, Option<String>),
    CopyCode(String),
}

fn theme_swatch_strip(ui: &mut egui::Ui, cur: theme::ThemeAxes) -> Option<theme::ThemeAxes> {
    let n = theme::PRESETS.len();
    let total_w = n as f32 * 22.0 + n.saturating_sub(1) as f32 * 7.0 + 6.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, 28.0), Sense::hover());
    let light = theme::light();
    let c = pal();
    let mut picked = None;
    for (i, preset) in theme::PRESETS.iter().enumerate() {
        let center = pos2(rect.left() + 3.0 + 11.0 + i as f32 * 29.0, rect.center().y);
        let hit = Rect::from_center_size(center, Vec2::splat(24.0));
        let r = ui.interact(hit, resp.id.with(("swatch", preset.id)), Sense::click());
        let label = if is_en() { preset.en } else { preset.zh };
        let active = cur.matches_preset(preset);
        r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, active, label));
        let ht = w_anim(ui.ctx(), r.id.with("h"), r.hovered() as u8 as f32, 0.16, W_EASE);
        let rad = 9.5 * (1.0 + 0.10 * ht);
        let p = ui.painter();
        let circle_r = Rect::from_center_size(center, Vec2::splat(rad * 2.0));
        if preset.axes.vivid == 0 {
            let stops = if light {
                [(0.0, hex(0xf6f7fa)), (1.0, hex(0xd7dbe3))]
            } else {
                [(0.0, hex(0x4b505d)), (1.0, hex(0x23262f))]
            };
            dev_fill(p, circle_r, rad, |q| dev_linear(circle_r, 135.0, &stops, q));
            let d = rad * 0.52;
            p.line_segment([center + vec2(-d, d), center + vec2(d, -d)], Stroke::new(1.4, c.text3));
        } else {
            let h1 = preset.axes.hue as f32;
            let hs = preset.axes.harmony as f32 / 100.0;
            let h2 = (h1 + 22.0 + hs * 108.0) % 360.0;
            let s1 = rgb3(theme::oklch_rgb(if light { 0.67 } else { 0.64 }, 0.145, h1));
            let s2 = rgb3(theme::oklch_rgb(if light { 0.74 } else { 0.56 }, 0.13, h2));
            let stops = [(0.0, s1), (1.0, s2)];
            dev_fill(p, circle_r, rad, |q| dev_linear(circle_r, 135.0, &stops, q));
        }
        let inner_rim = if light { rgba(0x000000, 0.12) } else { rgba(0xffffff, 0.22) };
        p.circle_stroke(center, rad - 0.5, Stroke::new(1.0, inner_rim));
        if active {
            let ring = if preset.axes.vivid == 0 { c.text2 } else { c.accent };
            p.circle_stroke(center, rad + 2.5, Stroke::new(1.8, ring));
        }
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label).clicked() {
            picked = Some(preset.axes);
        }
    }
    picked
}

fn theme_gradient_slider(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    readout: &str,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    stops: &[(f32, Color32)],
    progress: Option<(Color32, Color32)>,
) -> Option<f32> {
    let c = pal();
    let light = theme::light();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
    let p = ui.painter();
    p.text(pos2(rect.left(), rect.top() + 8.0), Align2::LEFT_CENTER, label, font(12.0), c.text2);
    p.text(pos2(rect.right(), rect.top() + 8.0), Align2::RIGHT_CENTER, readout, font(11.5), c.text);

    let hit = Rect::from_min_max(pos2(rect.left(), rect.top() + 16.0), rect.max);
    let r = ui.interact(hit, ui.id().with(id_salt), Sense::click_and_drag());
    r.widget_info(|| WidgetInfo::slider(true, value as f64, label));

    let min = *range.start();
    let max = *range.end();
    let t = ((value - min) / (max - min).max(1e-5)).clamp(0.0, 1.0);
    let track = Rect::from_min_max(
        pos2(hit.left() + 7.0, hit.center().y - 3.5),
        pos2(hit.right() - 7.0, hit.center().y + 3.5),
    );
    let thumb_x = track.left() + t * track.width();

    if let Some((lo, hi)) = progress {
        p.rect_filled(track, 3.5, c.field);
        if t > 0.005 {
            let fill_r = Rect::from_min_max(track.min, pos2(thumb_x.max(track.left() + 7.0), track.max.y));
            let p_stops = [(0.0, lo), (1.0, hi)];
            dev_fill(p, fill_r, 3.5, |q| dev_linear(track, 90.0, &p_stops, q));
        }
        p.rect_stroke(track, 3.5, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
    } else {
        dev_fill(p, track, 3.5, |q| dev_linear(track, 90.0, stops, q));
        let rim = if light { rgba(0x000000, 0.10) } else { rgba(0xffffff, 0.16) };
        p.rect_stroke(track, 3.5, Stroke::new(1.0, rim), StrokeKind::Inside);
    }

    let active = r.hovered() || r.dragged();
    let kt = w_anim(ui.ctx(), r.id.with("k"), active as u8 as f32, 0.14, W_EASE);
    let center = pos2(thumb_x, track.center().y);
    let rad = 6.2 + 1.1 * kt;
    p.circle_filled(center + vec2(0.0, 1.0), rad + 0.8, rgba(0x000000, if light { 0.18 } else { 0.38 }));
    p.circle_filled(center, rad, Color32::WHITE);
    let ring = if c.tinted { c.accent } else { c.text2 };
    p.circle_stroke(center, rad - 0.8, Stroke::new(1.8, ring));

    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if (r.dragged() || r.clicked())
        && let Some(pos) = ui.ctx().pointer_interact_pos()
    {
        let nt = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
        let nv = min + nt * (max - min);
        if (nv - value).abs() > 1e-3 {
            return Some(nv);
        }
    }
    None
}

fn theme_angle_dial(ui: &mut egui::Ui, axes: theme::ThemeAxes, d: &theme::DerivedTheme) -> Option<u16> {
    let c = pal();
    let light = theme::light();
    let (rect, _) = ui.allocate_exact_size(vec2(92.0, 90.0), Sense::hover());
    let p = ui.painter();
    p.text(pos2(rect.left(), rect.top() + 8.0), Align2::LEFT_CENTER, tr("光源方位", "Angle"), font(12.0), c.text2);
    p.text(
        pos2(rect.right(), rect.top() + 8.0),
        Align2::RIGHT_CENTER,
        format!("{}°", axes.angle),
        font(11.5),
        c.text,
    );

    let dial_r = 34.0;
    let center = pos2(rect.center().x, rect.top() + 18.0 + dial_r);
    let dial_box = Rect::from_center_size(center, Vec2::splat(dial_r * 2.0));
    let r = ui.interact(dial_box.expand(4.0), ui.id().with("theme-angle-dial"), Sense::click_and_drag());
    r.widget_info(|| WidgetInfo::slider(true, axes.angle as f64, tr("光源方位", "Angle")));

    let rad = (axes.angle as f32 - 90.0).to_radians();
    let dir = vec2(rad.cos(), rad.sin());
    let c1 = rgba3(d.c1, if d.tinted { if light { 0.48 } else { 0.44 } } else { 0.14 });
    let c2 = rgba3(d.c2, if d.tinted { if light { 0.24 } else { 0.22 } } else { 0.04 });
    let stops = [(0.0, c1), (0.55, c.field), (1.0, c2)];
    dev_fill(p, dial_box, dial_r, |q| dev_linear(dial_box, (axes.angle as f32 + 180.0) % 360.0, &stops, q));
    p.circle_stroke(center, dial_r - 0.5, Stroke::new(1.0, c.stroke));
    p.circle_stroke(center, dial_r - 9.0, Stroke::new(0.8, c.sep));

    let handle = center + dir * (dial_r - 8.5);
    let ray_col = (if c.tinted { c.accent } else { c.text2 }).gamma_multiply(0.55);
    p.line_segment([center, handle], Stroke::new(1.5, ray_col));
    p.circle_filled(center, 2.0, c.text3);

    let kt = w_anim(ui.ctx(), r.id.with("k"), (r.hovered() || r.dragged()) as u8 as f32, 0.14, W_EASE);
    let hr = 5.2 + 1.0 * kt;
    p.circle_filled(handle + vec2(0.0, 1.0), hr + 0.8, rgba(0x000000, if light { 0.20 } else { 0.42 }));
    p.circle_filled(handle, hr, if c.tinted { c.accent } else { c.text });
    p.circle_stroke(handle, hr, Stroke::new(1.8, Color32::WHITE));

    let r = r
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr("拖动旋转光源方向，双击恢复 315°", "Drag to rotate light direction, double-click for 315°"));
    if r.double_clicked() && axes.angle != theme::ThemeAxes::DEFAULT.angle {
        return Some(theme::ThemeAxes::DEFAULT.angle);
    }
    if (r.dragged() || r.clicked())
        && let Some(pos) = ui.ctx().pointer_interact_pos()
    {
        let v = pos - center;
        if v.length_sq() > 4.0 {
            let deg = ((v.y.atan2(v.x).to_degrees() + 90.0).rem_euclid(360.0).round() as u16) % 360;
            if deg != axes.angle {
                return Some(deg);
            }
        }
    }
    None
}

fn random_theme_axes(prev: theme::ThemeAxes) -> theme::ThemeAxes {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9e37_79b9_7f4a_7c15, |d| d.as_nanos() as u64);
    let mut s = nanos ^ COUNTER.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut next = || {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let mut hue = (next() % 360) as u16;
    let dist = ((hue as i32 - prev.hue as i32).abs()).min(360 - (hue as i32 - prev.hue as i32).abs());
    if dist < 45 {
        hue = (prev.hue + 95 + (next() % 170) as u16) % 360;
    }
    let harmony = 20 + (next() % 66) as u8;
    let vivid = 48 + (next() % 29) as u8;
    let angle = ((next() % 72) as u16) * 5;
    let motion = 15 + (next() % 36) as u8;
    let style = theme::ThemeStyle::from_u8((next() % 3) as u8);
    theme::ThemeAxes { hue, harmony, vivid, angle, motion, style }
}

fn theme_diy_drawer(ui: &mut egui::Ui, axes: theme::ThemeAxes, is_last: bool) -> Option<ThemeDiyAction> {
    let c = pal();
    let light = theme::light();
    let d = theme::derive_theme(axes, light);
    let under = ui.painter().add(egui::Shape::Noop);
    let mut action: Option<ThemeDiyAction> = None;

    let frame_resp = Frame::new()
        .inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 14 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Row 1: Style segmented selector + Quick actions (Random / Copy / Reset)
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(tr("光影形态", "Style")).font(font(12.5)).color(c.text2));
                let styles = [theme::ThemeStyle::Glow, theme::ThemeStyle::Aurora, theme::ThemeStyle::Beam];
                let labels = [tr("柔雾", "Glow"), tr("极光", "Aurora"), tr("天光", "Beam")];
                let on = styles.iter().position(|s| *s == axes.style).unwrap_or(0);
                if let Some(i) = set_seg(ui, &labels, on) {
                    let mut next = axes;
                    next.style = styles[i];
                    action = Some(ThemeDiyAction::Save(next, None));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if Btn::new(tr("重置", "Reset")).look(Look::Ghost).height(26.0).show(ui).clicked() {
                        action = Some(ThemeDiyAction::Save(
                            theme::ThemeAxes::DEFAULT,
                            Some(tr("已恢复默认冰川蓝主题", "Reset to default Glacier theme").into()),
                        ));
                    }
                    if Btn::new(tr("复制码", "Copy")).height(26.0).show(ui).clicked() {
                        action = Some(ThemeDiyAction::CopyCode(axes.code_str()));
                    }
                    if Btn::new(tr("随机灵感", "Random")).height(26.0).show(ui).clicked() {
                        action = Some(ThemeDiyAction::Save(random_theme_axes(axes), None));
                    }
                });
            });

            ui.add_space(12.0);

            // Row 2: 2x2 sliders on left + circular Angle compass dial on right
            let avail = ui.available_width();
            let dial_col_w = 92.0;
            let gap_main = 16.0;
            let sliders_w = (avail - dial_col_w - gap_main).max(200.0);
            let col_gap = 14.0;
            let col_w = ((sliders_w - col_gap) * 0.5).max(90.0);

            // Build gradient stops once per frame
            let hue_l = if light { 0.68 } else { 0.64 };
            let hue_stops: Vec<(f32, Color32)> = (0..=12)
                .map(|k| {
                    let t = k as f32 / 12.0;
                    (t, rgb3(theme::oklch_rgb(hue_l, 0.145, t * 360.0)))
                })
                .collect();
            let harm_stops = [
                (0.0, rgb3(theme::oklch_rgb(hue_l, 0.14, axes.hue as f32))),
                (0.5, rgb3(theme::oklch_rgb(hue_l, 0.14, (axes.hue as f32 + 22.0 + axes.harmony as f32 * 1.08) % 360.0))),
                (1.0, rgb3(theme::oklch_rgb(hue_l, 0.14, (axes.hue as f32 - 18.0 - axes.harmony as f32 * 0.62).rem_euclid(360.0)))),
            ];
            let vivid_stops = [
                (0.0, if light { hex(0xd5d8e0) } else { hex(0x3a3d48) }),
                (1.0, rgb3(theme::oklch_rgb(hue_l, 0.155, axes.hue as f32))),
            ];

            let mut dragged_axes = axes;
            let mut dragged = false;

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap_main;
                ui.vertical(|ui| {
                    ui.set_width(sliders_w);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;
                        ui.allocate_ui(vec2(col_w, 38.0), |ui| {
                            let readout = format!("{}°", axes.hue);
                            if let Some(v) = theme_gradient_slider(
                                ui,
                                "theme-hue",
                                tr("主色相", "Hue"),
                                &readout,
                                axes.hue as f32,
                                0.0..=359.0,
                                &hue_stops,
                                None,
                            ) {
                                dragged_axes.hue = v.round() as u16 % 360;
                                dragged = true;
                            }
                        });
                        ui.allocate_ui(vec2(col_w, 38.0), |ui| {
                            let tag = if axes.harmony <= 30 {
                                tr("单色", "Mono")
                            } else if axes.harmony <= 65 {
                                tr("邻近", "Analog")
                            } else {
                                tr("撞色", "Split")
                            };
                            let readout = format!("{tag} {}", axes.harmony);
                            if let Some(v) = theme_gradient_slider(
                                ui,
                                "theme-harmony",
                                tr("色彩跨度", "Harmony"),
                                &readout,
                                axes.harmony as f32,
                                0.0..=100.0,
                                &harm_stops,
                                None,
                            ) {
                                dragged_axes.harmony = v.round() as u8;
                                dragged = true;
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;
                        ui.allocate_ui(vec2(col_w, 38.0), |ui| {
                            let readout = if axes.vivid <= 3 {
                                tr("无色", "Off").to_string()
                            } else {
                                format!("{}%", axes.vivid)
                            };
                            if let Some(v) = theme_gradient_slider(
                                ui,
                                "theme-vivid",
                                tr("显色浓度", "Vividness"),
                                &readout,
                                axes.vivid as f32,
                                0.0..=100.0,
                                &vivid_stops,
                                None,
                            ) {
                                dragged_axes.vivid = v.round() as u8;
                                dragged = true;
                            }
                        });
                        ui.allocate_ui(vec2(col_w, 38.0), |ui| {
                            let readout = if axes.motion == 0 {
                                tr("静态", "Static").to_string()
                            } else {
                                format!("{}%", axes.motion)
                            };
                            let prog = if c.tinted {
                                (rgb3(d.accent_lo), rgb3(d.accent_hi))
                            } else {
                                (c.text3, c.text2)
                            };
                            if let Some(v) = theme_gradient_slider(
                                ui,
                                "theme-motion",
                                tr("流光动效", "Motion"),
                                &readout,
                                axes.motion as f32,
                                0.0..=100.0,
                                &[],
                                Some(prog),
                            ) {
                                dragged_axes.motion = v.round() as u8;
                                dragged = true;
                            }
                        });
                    });
                });

                if let Some(deg) = theme_angle_dial(ui, axes, &d) {
                    dragged_axes.angle = deg;
                    dragged = true;
                }
            });

            if dragged && action.is_none() {
                action = Some(ThemeDiyAction::Drag(dragged_axes));
            }

            ui.add_space(10.0);

            // Row 3: 4 derived OKLCH swatches + perf hint + share code pill
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dots_rect, _) = ui.allocate_exact_size(vec2(46.0, 16.0), Sense::hover());
                let p = ui.painter();
                let colors = if d.tinted {
                    [rgb3(d.c1), rgb3(d.c2), rgb3(d.c3), rgb3(d.accent)]
                } else {
                    [c.card, c.fill, c.fill_hover, c.text3]
                };
                for (i, col) in colors.into_iter().enumerate() {
                    let ctr = pos2(dots_rect.left() + 5.0 + i as f32 * 12.0, dots_rect.center().y);
                    p.circle_filled(ctr, 4.5, col);
                    p.circle_stroke(ctr, 4.5, Stroke::new(0.8, c.stroke));
                }
                let perf_hint = if !d.tinted {
                    tr("纯净中性 · 零额外绘制", "Neutral · zero ambient overhead")
                } else if axes.motion == 0 {
                    tr("静态柔光 · 仅界面变动时绘制", "Static wash · zero idle ticks")
                } else {
                    tr("24 fps GPU 流光 · 失焦/远控自动休眠", "24 fps GPU drift · pauses when idle")
                };
                ui.label(RichText::new(perf_hint).font(font(11.5)).color(c.text3));

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let code = axes.code_str();
                    let g = ui.painter().layout_no_wrap(code.clone(), FontId::monospace(11.0), c.text2);
                    let pill_w = g.size().x + 14.0;
                    let (pr, r) = ui.allocate_exact_size(vec2(pill_w, 22.0), Sense::click());
                    let hot = r.hovered();
                    ui.painter().rect_filled(pr, 6.0, if hot { c.fill_hover } else { c.field });
                    ui.painter().rect_stroke(pr, 6.0, Stroke::new(1.0, c.stroke), StrokeKind::Inside);
                    ui.painter().galley(pr.center() - g.size() / 2.0, g, if hot { c.text } else { c.text2 });
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(tr("点击复制主题分享码", "Click to copy theme share code"))
                        .clicked()
                    {
                        action = Some(ThemeDiyAction::CopyCode(code));
                    }
                });
            });
        })
        .response;

    let rect = frame_resp.rect;
    let bg = if light { rgba(0x000000, 0.025) } else { rgba(0x000000, 0.16) };
    let btm = if is_last { SET_RADIUS as u8 } else { 0 };
    let corners = CornerRadius { nw: 0, ne: 0, sw: btm, se: btm };
    let mut shapes = vec![egui::Shape::rect_filled(rect, corners, bg)];
    shapes.push(egui::Shape::hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.sep)));
    ui.painter().set(under, egui::Shape::Vec(shapes));
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopened_remote_config_ignores_both_kinds_of_stale_reply() {
        let id = test_device(false, Status::Offline).id;
        for result in [Ok(String::new()), Err("late failure".into())] {
            for event in [
                RemoteAdminEvent::ConfigLoaded { id, generation: 1, result: result.clone() },
                RemoteAdminEvent::ConfigSaved { id, generation: 1, result: result.clone() },
            ] {
                assert!(!event.is_current(2));
                assert!(event.is_current(1));
            }
        }
    }

    #[test]
    fn failed_update_worker_spawn_leaves_both_busy_phases() {
        let update = SelfUpdate::default();
        let ctx = egui::Context::default();
        for phase in [
            UpdatePhase::Checking,
            UpdatePhase::Downloading { version: "test".into(), done: 0, total: None },
        ] {
            *update.state.lock().unwrap() = phase;
            update.handle_spawn(&ctx, Err(std::io::Error::other("spawn failed")));
            assert!(matches!(update.snapshot(), UpdatePhase::Error(msg) if msg == "spawn failed"));
        }
    }

    #[test]
    fn short_hosts() {
        assert_eq!(short_host("https://relay-a.example.com:7843/,https://203.0.113.7:7843/"), "relay-a");
        assert_eq!(short_host("https://203.0.113.7:7843/"), "203.0.113.7");
        assert_eq!(short_host("https://[2001:db8::7]:7843/"), "2001:db8::7");
    }

    #[test]
    fn self_form_icon_tracks_laptop_and_falls_back_when_unknown() {
        assert_eq!(self_form_icon_with(rc_proto::proto::FORM_LAPTOP, || rc_proto::proto::FORM_DESKTOP), ic::LAPTOP);
        assert_eq!(self_form_icon_with(rc_proto::proto::FORM_DESKTOP, || rc_proto::proto::FORM_LAPTOP), ic::DESKTOP);
        assert_eq!(self_form_icon_with(rc_proto::proto::FORM_UNKNOWN, || rc_proto::proto::FORM_LAPTOP), ic::LAPTOP);
        assert_eq!(self_form_icon_with(rc_proto::proto::FORM_UNKNOWN, || rc_proto::proto::FORM_DESKTOP), ic::DESKTOP);
    }

    #[test]
    fn mobile_uncontrollable_msg_distinguishes_tablet_from_phone() {
        let tablet = mobile_uncontrollable_msg(rc_proto::proto::FORM_TABLET);
        let phone = mobile_uncontrollable_msg(rc_proto::proto::FORM_PHONE);
        let unknown = mobile_uncontrollable_msg(rc_proto::proto::FORM_UNKNOWN);
        assert!(tablet.contains("平板") || tablet.contains("Tablet"));
        assert!(!tablet.contains("手机") && !tablet.contains("Phone"));
        assert!(phone.contains("手机") || phone.contains("Phone"));
        assert_eq!(unknown, phone);
    }

    fn test_device(phone: bool, status: Status) -> Dev {
        Dev {
            id: iroh::SecretKey::from_bytes(&[7u8; 32]).public(),
            listed: true,
            auto: true,
            met: "-".into(),
            status,
            on_lan: false,
            name: "Device".into(),
            ask: Ask::None,
            phone,
            form: 0,
            version: String::new(),
        }
    }

    #[test]
    fn sub_line_reports_device_link_rtt_only_for_a_selected_measured_path() {
        let label = |path, rtt_ms| sub_line(&test_device(false, Status::Online { path, rtt_ms }), None).0;
        for (path, ms) in [(PathKind::None, 0.0), (PathKind::None, 255.0), (PathKind::Relay, 0.0), (PathKind::Direct, f64::NAN)] {
            let text = label(path, ms);
            assert!(!text.contains(" ms"), "{text}");
            assert!(text.contains("在线") || text.contains("Online"), "{text}");
        }
        let measured = label(PathKind::Direct, 0.4);
        assert!(measured.contains("<1 ms"), "{measured}");
        assert!(measured.contains("设备连接") || measured.contains("Device link"), "{measured}");
        assert!(label(PathKind::Relay, 124.6).contains("125 ms"));
    }

    #[test]
    fn sub_line_matches_between_phone_and_desktop() {
        for status in [
            Status::Online { rtt_ms: 12.0, path: PathKind::Direct },
            Status::Offline,
            Status::Checking,
            Status::Unreachable,
        ] {
            let desktop = sub_line(&test_device(false, status), None);
            let phone = sub_line(&test_device(true, status), None);
            assert_eq!(phone, desktop);
            assert!(!phone.0.contains("移动端") && !phone.0.contains("Mobile"));
        }
    }
}
