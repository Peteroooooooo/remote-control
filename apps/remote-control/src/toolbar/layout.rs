//! Toolbar layout, window positioning/sync, and GDI/glass painting.

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    rc::Rc,
    time::Instant,
};

use windows::Win32::{
    Foundation::{COLORREF, HWND, POINT, RECT},
    Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, HFONT, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        MonitorFromWindow,
    },
    UI::{Input::KeyboardAndMouse::{GetCapture, ReleaseCapture}, WindowsAndMessaging::*},
};

use super::{mac_host, *};
use crate::{
    gdi::{self, Canvas, coverage, rect, rgb},
    i18n::{is_en, tr},
    quality, theme, window,
};

pub(super) fn tip(part: Part, look: &Look) -> Option<String> {
    if look.host_mac && let Some(t) = mac_host::tip(part, look) {
        return Some(t);
    }
    Some(match part {
        Part::Badge => return None,
        Part::Monitor => {
            let (current, count) = window::monitors();
            if count == 0 {
                tr("屏幕：无可用屏幕", "Displays: none available").into()
            } else if window::owned_display_window() {
                format!("{} {}/{count}", tr("屏幕", "Display"), current + 1)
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
        Part::Files => tr("文件传输", "File transfer").into(),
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
        Part::Pin if look.pinned => tr("取消置顶", "Stop keeping window on top").into(),
        Part::Pin => tr("置顶窗口", "Keep window on top").into(),
        Part::Full if look.full => tr("退出全屏", "Exit full screen").into(),
        Part::Full => tr("全屏", "Full screen").into(),
    })
}

/// Compact badge text in full-screen when healthy (e.g. "3 ms" instead of "局域网直连 · 3 ms").
pub(super) fn badge_text(look: &Look) -> &str {
    if look.full && look.tone == Tone::Good && !look.hold {
        look.badge.rsplit_once(" · ").map_or(look.badge.as_str(), |(_, tail)| tail)
    } else {
        &look.badge
    }
}

/// Reserves at least 3-digit latency width ("888 ms") so the top bar does not
/// jump horizontally when RTT fluctuates across "<1 ms" and 1/2/3 digits.
pub(super) fn stable_badge_width(c: &Canvas, text: &str, font: HFONT) -> i32 {
    let w = c.text_width(text, font);
    match crate::viewer_menu::badge_width_sample(text) {
        Some(sample) => w.max(c.text_width(&sample, font)),
        None => w,
    }
}

pub(super) fn has_tip(part: Part) -> bool {
    part != Part::Badge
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
pub(super) struct Layout {
    pub(super) parts: Vec<(Part, RECT)>,
    seps: Vec<i32>,
    note: Option<RECT>,
    right: i32,
}

pub(super) fn layout(px: &dyn Fn(i32) -> i32, m: &Metrics, h: i32, x0: i32, badge_w: i32, note_w: i32, look: &Look) -> Layout {
    let span = |size: i32| ((h - px(size)) / 2, (h + px(size)) / 2);
    let (mut parts, mut seps) = (Vec::new(), Vec::new());
    let mut x = x0;
    let (t, b) = span(m.badge_h);
    let bw = px(22) + badge_w + px(10);
    parts.push((Part::Badge, rect(x, t, x + bw, b)));
    x += bw + px(6);
    seps.push(x);
    x += px(7);
    // A new window can freely switch displays on its own, while session-wide
    // audio stays on the main window so audio is never duplicated.
    let detached = window::detached();
    let (t, b) = span(m.icon_h);
    for p in [Part::Monitor, Part::Quality, Part::Audio, Part::Files, Part::More, Part::Full] {
        if p == Part::Audio && detached {
            continue;
        }
        let w = px(m.icon_w);
        parts.push((p, rect(x, t, x + w, b)));
        x += w + px(2);
    }
    x -= px(2);
    let note = look.released.then(|| {
        let r = rect(x + px(10), 0, x + px(10) + note_w + 2, h);
        x = r.right;
        r
    });
    Layout { parts, seps, note, right: x }
}

fn caption_pin_rect(px: &dyn Fn(i32) -> i32, x: i32, h: i32) -> RECT {
    let t = (h - px(IN_CAPTION.icon_h)) / 2;
    rect(x, t, x + px(IN_CAPTION.icon_w), t + px(IN_CAPTION.icon_h))
}

#[test]
fn more_menu_ends_with_minimize_and_disconnect() {
    let look = super::tests::test_look();
    for full in [false, true] {
        let mut l = super::tests::test_look();
        l.full = full;
        let parts: Vec<_> = layout(&|x| x, &IN_CAPTION, CAPTION, 0, 30, 0, &l)
            .parts
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(parts.last(), Some(&Part::Full));
    }
    for detached in [false, true] {
        let items = super::cascade::more_menu_items(&look, detached);
        let n = items.len();
        assert!(n >= 3);
        assert!(matches!(items[n - 3], super::cascade::CascadeItem::Separator));
        assert!(matches!(
            &items[n - 2],
            super::cascade::CascadeItem::Row { action: super::cascade::CascadeAction::Mon(MonAction::MoreMinimize), .. }
        ));
        assert!(matches!(
            &items[n - 1],
            super::cascade::CascadeItem::Row { label, action: super::cascade::CascadeAction::Mon(MonAction::MoreDisconnect), .. }
                if label == disconnect_label(detached)
        ));
    }
}

#[test]
fn pin_sits_outside_the_center_strip() {
    let mut look = super::tests::test_look();
    for full in [false, true] {
        look.full = full;
        let controls = layout(&|x| x, &IN_CAPTION, CAPTION, 0, 30, 0, &look).parts;
        assert!(!controls.iter().any(|(p, _)| *p == Part::Pin));
    }
    let pin = caption_pin_rect(&|x| x, 100, CAPTION);
    assert_eq!((pin.left, pin.top, pin.right, pin.bottom), (100, 5, 130, 31));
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

pub(super) fn moved(r: &RECT, dx: i32, dy: i32) -> RECT {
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
    files_menu: bool,
    monitor_menu: bool,
    more_menu: bool,
    /// The controls react (the bar is down).
    live: bool,
    pal: &'a Pal,
}

// The badge reserves the longest RTT, but centers only the content it paints.
fn badge_content(r: &RECT, dot_d: i32, gap: i32, text_w: i32) -> (f32, f32, RECT) {
    let content_w = dot_d + gap + text_w;
    let left = r.left + (r.right - r.left - content_w) / 2;
    let text_l = left + dot_d + gap;
    (left as f32 + dot_d as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0,
        rect(text_l, r.top, text_l + text_w, r.bottom))
}

/// The controls, `dy` pixels down from where `lay` has them.
fn paint_parts(c: &Canvas, lay: &Layout, dy: i32, h: i32, m: &Metrics, look: &Look, p: &Paint) {
    let px = p.px;
    let pal = p.pal;
    let glass = c.is_glass();
    let btext = badge_text(look);
    for (part, r) in &lay.parts {
        let r = moved(r, 0, dy);
        let pill_r = (r.right - r.left).min(r.bottom - r.top) / 2;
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
                        } else if theme::viewer_light() {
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
                        let (col, a) = if down { pal.glass_down } else if hot { pal.glass_hover }
                            else if p.stats { pal.glass_open } else { pal.glass_chip_bg };
                        c.round_alpha(&r, pill_r, Some((rgb(col), a)), None);
                    } else {
                        let fill = if down { pal.down } else if hot { pal.hover }
                            else if p.stats { pal.open } else { mix(pal.bar_bg, pal.chip_bg, 0.5) };
                        c.round(&r, pill_r, Some(rgb(fill)), None);
                    }
                    pal.text
                };
                let dot_r = px(4).min(px(3) + 1);
                let (cx, cy, text_r) = badge_content(&r, dot_r * 2, px(6), c.text_width(btext, p.font));
                let dot = tone_color(look.tone, pal);
                if look.full && !alert {
                    let (halo, a) = if glass { (dot, 0.22) } else { (mix(pal.bar_bg, dot, 0.26), 1.0) };
                    c.circle_alpha_at(cx, cy, px(6) as f32, Some((rgb(halo), a)), None);
                }
                c.circle_alpha_at(cx, cy, dot_r as f32, Some((rgb(dot), 1.0)), None);
                c.text(&text_r, btext, p.font, rgb(fg), false);
            }
            _ => {
                let pin_on = *part == Part::Pin && look.pinned;
                let open = (*part == Part::Quality && p.menu)
                    || (*part == Part::Audio && p.audio_menu)
                    || (*part == Part::Files && p.files_menu)
                    || (*part == Part::Monitor && p.monitor_menu)
                    || (*part == Part::More && p.more_menu);
                let light = pal.bar_bg > 0x808080;
                if pin_on {
                    let a = if down {
                        if light { 0.24 } else { 0.34 }
                    } else if hot {
                        if light { 0.19 } else { 0.28 }
                    } else if light {
                        0.14
                    } else {
                        0.22
                    };
                    c.round_alpha(&r, pill_r, Some((rgb(pal.primary), a)), None);
                } else if glass {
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
                let color = if pin_on {
                    if light { pal.primary } else { mix(pal.primary_hover, 0xffffff, 0.20) }
                } else if *part == Part::More && look.privacy_screen {
                    pal.green
                } else if hot || open {
                    pal.text
                } else {
                    pal.text2
                };
                icon(c, *part, &r, p.pf, rgb(color), look, pal);
                if (*part == Part::More && look.privacy_screen)
                    || (*part == Part::Files && look.file_active)
                {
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
        let note = if n.right - n.left < c.text_width(released_note(), p.font) {
            tr("键鼠已释放", "Input released")
        } else { released_note() };
        c.text(&moved(&n, 0, dy), note, p.font, rgb(pal.amber), false);
    }
}

/// The title bar of the session window `hwnd` (its WM_PAINT).
pub fn paint_caption(hwnd: HWND) {
    let h = gdi::scale(hwnd)(CAPTION);
    let mut c = Canvas::begin_top(hwnd, rgb(pal_window().bar_bg), h);
    let (hits, slots) = draw_caption(hwnd, &mut c);
    commit_caption_hits(hits, slots);
}

pub(crate) fn publish_caption(hwnd: HWND) -> bool {
    use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
    static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);
    let mut r = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut r); }
    let h = gdi::scale(hwnd)(CAPTION);
    let snap = if !window::fullscreen() && r.right > 0 && r.bottom >= h {
        let mut c = Canvas::offscreen(r.right, h, rgb(pal_window().bar_bg));
        let (hits, slots) = draw_caption(hwnd, &mut c);
        let mut bgra = Vec::new();
        if !c.copy_bgrx_opaque(&mut bgra) { return false; }
        commit_caption_hits(hits, slots);
        Some(Arc::new(window::CaptionPixels {
            version: NEXT_VERSION.fetch_add(1, Ordering::Relaxed), w: r.right as u32, h: h as u32, bgra,
        }))
    } else {
        commit_caption_hits(Vec::new(), Vec::new());
        None
    };
    let win = window::current_instance();
    *win.caption_snapshot.lock().unwrap() = snap;
    win.caption_dirty.store(true, Ordering::Release);
    window::wake_present();
    true
}

fn draw_caption(hwnd: HWND, c: &mut Canvas) -> (Vec<(Hot, RECT)>, Vec<TabSlot>) {
    let px = gdi::scale(hwnd);
    let pf = |v: f32| v * px(96) as f32 / 96.0;
    let look = look_bar();
    if look.full {
        return (Vec::new(), Vec::new());
    }
    let strip = window::current_tab_strip();
    draw_tabbed_caption(hwnd, c, &px, &pf, pal_window(), &look, strip.as_ref())
}

type TabSlot = (usize, crate::tabs::SessionId, RECT);

impl Layout {
    // Fold the least important tools into More before taking space from the
    // screen selectors. Keep the same rectangles for painting and hit testing.
    fn fit(&mut self, px: &dyn Fn(i32) -> i32, available: i32) {
        for part in [Part::Files, Part::Audio, Part::Quality, Part::Badge, Part::Full, Part::Monitor] {
            if self.right <= available {
                return;
            }
            let Some(i) = self.parts.iter().position(|(p, _)| *p == part) else { continue };
            let (_, r) = self.parts.remove(i);
            let removed = if part == Part::Badge {
                self.seps.clear();
                self.parts[0].1.left - r.left
            } else {
                r.right - r.left + px(2)
            };
            for (_, next) in &mut self.parts[i..] {
                *next = moved(next, -removed, 0);
            }
            if let Some(note) = &mut self.note {
                *note = moved(note, -removed, 0);
            }
            self.right -= removed;
        }
    }
}

#[derive(Default)]
struct TabRow {
    hits: Vec<(Hot, RECT)>,
    slots: Vec<TabSlot>,
    keys: Vec<(Hot, String)>,
}

fn group_title(tab: &TabItem) -> &str {
    if tab.title.is_empty() { tr("远程设备", "Remote") } else { &tab.title }
}

fn window_caption(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 128];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    (len > 0).then(|| String::from_utf16_lossy(&buf[..len]))
}

pub(super) fn screen_chip_width(
    c: &Canvas,
    px: &dyn Fn(i32) -> i32,
    f: HFONT,
    short_number: &str,
) -> i32 {
    px(14) + px(13) + px(3) + c.text_width(short_number, f) + px(2)
}

fn capsule_width(px: &dyn Fn(i32) -> i32, hosted: bool, name: i32, screens: i32) -> i32 {
    px(if hosted { 36 } else { 20 }) + name.clamp(px(16), px(144)) + screens
}

pub(super) fn group_width(c: &Canvas, px: &dyn Fn(i32) -> i32, f: HFONT, tab: &TabItem, hosted: bool) -> i32 {
    let screens = tab.screens.iter().map(|s| screen_chip_width(c, px, f, &s.short_number)).sum();
    capsule_width(px, hosted, c.text_width(group_title(tab), f), screens)
}

pub(super) fn ghost_group_width(
    c: &Canvas, px: &dyn Fn(i32) -> i32, f: HFONT, title: &str, screen_numbers: &[String], hosted: bool,
) -> i32 {
    let display = if title.is_empty() { tr("远程设备", "Remote") } else { title };
    let screens = screen_numbers.iter().map(|s| screen_chip_width(c, px, f, s)).sum();
    capsule_width(px, hosted, c.text_width(display, f), screens)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MergeGhostLayout {
    pub(super) insert_idx: usize,
    pub(super) shift_px: i32,
    pub(super) ghost_rect: RECT,
    pub(super) alpha: f32,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compute_merge_ghost_layout(
    slots: &[(usize, crate::tabs::SessionId, RECT)],
    end_x: i32,
    top: i32,
    bottom: i32,
    gap: i32,
    right_limit: i32,
    insert_idx: usize,
    ghost_full_w: i32,
    eased_progress: f32,
) -> MergeGhostLayout {
    let progress = eased_progress.clamp(0.0, 1.0);
    let anchor_x = slots.iter().find(|(i, _, _)| *i == insert_idx).map_or(end_x, |(_, _, r)| r.left);
    let full_w = ghost_full_w.min((right_limit - anchor_x).max(0));
    let shift_px = ((full_w + gap) as f32 * progress).round() as i32;
    let vis_w = (full_w as f32 * progress).round() as i32;
    MergeGhostLayout {
        insert_idx,
        shift_px,
        ghost_rect: rect(anchor_x, top, anchor_x + vis_w, bottom),
        alpha: progress,
    }
}

fn draw_ghost_pill(c: &Canvas, p: &Paint, ghost: &MergeGhostLayout, title: &str, light: bool) {
    let px = p.px;
    let r = ghost.ghost_rect;
    if r.right - r.left < px(8) || ghost.alpha <= 0.02 {
        return;
    }
    let pill_r = (r.right - r.left).min(r.bottom - r.top) / 2;
    let (fill, border) = if light {
        ((rgb(0x000000), 0.055 * ghost.alpha), (rgb(0x000000), 0.16 * ghost.alpha, 1))
    } else {
        ((rgb(0xffffff), 0.065 * ghost.alpha), (rgb(0xffffff), 0.17 * ghost.alpha, 1))
    };
    c.round_alpha(&r, pill_r, Some(fill), Some(border));
    let title_l = r.left + px(10);
    let title_r = r.right - px(10);
    if title_r - title_l >= px(12) {
        let label = if title.is_empty() { tr("远程设备", "Remote") } else { title };
        c.text_alpha(&rect(title_l, r.top, title_r, r.bottom), label, p.font, rgb(p.pal.text2), 0.80 * ghost.alpha, false);
    }
}

fn draw_screen_chip_content(
    c: &Canvas,
    p: &Paint,
    r: &RECT,
    is_virtual: bool,
    short_number: &str,
    fg: COLORREF,
    alpha: f32,
) {
    let px = p.px;
    let icon_w = px(13);
    let icon_gap = px(3);
    let num_w = c.text_width(short_number, p.font);
    let content_w = icon_w + icon_gap + num_w;
    if r.right - r.left >= content_w + px(4) {
        let start_x = (r.left + r.right - content_w) / 2;
        let num_r = rect(start_x + icon_w + icon_gap, r.top, r.right, r.bottom);
        if alpha >= 0.999 {
            c.text(&num_r, short_number, p.font, fg, false);
        } else {
            c.text_alpha(&num_r, short_number, p.font, fg, alpha, false);
        }
        paint_display_icon(
            c,
            start_x as f32 + icon_w as f32 / 2.0,
            (r.top + r.bottom) as f32 / 2.0,
            (p.pf)(13.0),
            is_virtual,
            fg,
            alpha,
        );
    } else if alpha >= 0.999 {
        c.text(r, short_number, p.font, fg, true);
    } else {
        c.text_alpha(r, short_number, p.font, fg, alpha, true);
    }
}

fn draw_dashed_pill_border(c: &Canvas, r: &RECT, sw: f32, col: COLORREF, alpha: f32, dash: f32, gap: f32) {
    use std::f32::consts::PI;
    c.flush();
    let l = r.left as f32 + 0.5;
    let t = r.top as f32 + 0.5;
    let rr = r.right as f32 - 0.5;
    let b = r.bottom as f32 - 0.5;
    let rad = ((rr - l).min(b - t) * 0.5).max(1.0);
    let cy = (t + b) * 0.5;
    // Left and right rounded endcaps in two symmetric dashed arcs each.
    c.aa_arc(l + rad, cy, rad, PI * 0.62, PI * 0.34, sw, col, alpha);
    c.aa_arc(l + rad, cy, rad, PI * 1.04, PI * 0.34, sw, col, alpha);
    c.aa_arc(rr - rad, cy, rad, -PI * 0.38, PI * 0.34, sw, col, alpha);
    c.aa_arc(rr - rad, cy, rad, PI * 0.04, PI * 0.34, sw, col, alpha);
    // Top and bottom dashed horizontal spans.
    let mut x = l + rad + gap * 0.5;
    let end = rr - rad - gap * 0.5;
    while x < end {
        let x2 = (x + dash).min(end);
        c.aa_segment((x, t), (x2, t), sw, col, alpha);
        c.aa_segment((x, b), (x2, b), sw, col, alpha);
        x += dash + gap;
    }
}

fn draw_ghost_screen_chip(
    c: &Canvas,
    p: &Paint,
    r: &RECT,
    is_virtual: bool,
    short_number: &str,
    alpha: f32,
    light: bool,
) {
    let px = p.px;
    if r.right - r.left < px(10) || alpha <= 0.02 {
        return;
    }
    let chip_r = (r.right - r.left).min(r.bottom - r.top) / 2;
    let (fill_rgb, fill_a, rim_a) = if light {
        (rgb(0x000000), 0.055 * alpha, 0.28 * alpha)
    } else {
        (rgb(0xffffff), 0.08 * alpha, 0.34 * alpha)
    };
    c.round_alpha(r, chip_r, Some((fill_rgb, fill_a)), None);
    draw_dashed_pill_border(c, r, (p.pf)(1.1).max(1.0), fill_rgb, rim_a, (p.pf)(3.5), (p.pf)(2.5));
    draw_screen_chip_content(c, p, r, is_virtual, short_number, rgb(p.pal.text2), 0.85 * alpha);
}

const TAB_Y_INSET: i32 = 4;
const TAB_ADD: i32 = 28;

fn strip_width(c: &Canvas, px: &dyn Fn(i32) -> i32, f: HFONT, strip: &TabStrip, floating: bool) -> i32 {
    // The floating reservation includes the gap between the add button and the controls.
    let hosted = strip.active.0 != 0;
    let ends = if floating { px(TAB_Y_INSET) + px(6) } else { px(6) };
    ends + if hosted { px(TAB_ADD) } else { 0 }
        + strip.tabs.iter().map(|tab| group_width(c, px, f, tab, hosted) + px(4)).sum::<i32>()
}

// Both the caption and floating bar use the same device groups. Only the
// device owns close/drag actions. Screens are targets inside the group.
fn draw_groups(
    c: &Canvas, p: &Paint, strip: &TabStrip, x0: i32, right: i32, h: i32,
    viewport: &mut TabViewport, drag: Option<&TabDragState>, merge_anim: Option<&MergePreviewAnim>,
) -> TabRow {
    let px = p.px;
    let pal = p.pal;
    let gap = px(4);
    let mut row = TabRow::default();
    let space = right - x0;
    if space < px(24) || strip.tabs.is_empty() { return row; }
    let hosted = strip.active.0 != 0;
    // Budget for numbered screens before resorting to a device viewport.
    let padding = px(if hosted { 36 } else { 20 });
    let sizes: Vec<_> = strip.tabs.iter().map(|tab| {
        let full = group_width(c, px, p.font, tab, hosted);
        (full.min(padding + px(38) + px(22) * tab.screens.len() as i32), full)
    }).collect();
    let minimum = sizes.iter().map(|&(min, _)| min).max().unwrap_or(0);
    let required: i32 = sizes.iter().map(|&(min, _)| min + gap).sum();
    let add_w = px(TAB_ADD) + gap;
    let add = hosted && space >= minimum + add_w && (required > space + gap || required + add_w <= space + gap);
    let mut available = space - if add { add_w } else { 0 };
    let overflow = strip.tabs.len() > 1 && required > available + gap;
    let count = if overflow {
        if available >= minimum + px(32) { available -= px(32); }
        ((available + gap) / (minimum + gap)).max(1) as usize
    } else { strip.tabs.len() };
    let start = viewport.start(strip, count);
    let tabs = &strip.tabs[start..start + count];
    let sizes = &sizes[start..start + count];
    let mut widths: Vec<_> = sizes.iter().map(|&(_, full)| full).collect();
    let budget = available - (count as i32 - 1) * gap;
    let desired = widths.iter().sum::<i32>();
    if desired > budget {
        // Give each device a readable name, then share spare width in
        // proportion to the space needed by its displays.
        let base = sizes.iter().map(|&(min, _)| min).sum::<i32>().min(budget);
        let ratio = (budget - base) as f64 / (desired - base) as f64;
        for (&(min, _), width) in sizes.iter().zip(&mut widths) {
            let min = min.min(budget);
            *width = min + (f64::from(*width - min) * ratio) as i32;
        }
    }
    let cy = h / 2;
    let top = px(TAB_Y_INSET);
    let bottom = h - top;
    let glass = c.is_glass();
    let light = theme::viewer_light();
    let hover = p.hover.filter(|_| p.live && !drag.is_some_and(|d| d.active && d.display_id.is_some()));
    let sw = (p.pf)(1.15);

    // Record unshifted base slot rects first so drop_index_in_ui never oscillates.
    let mut base_positions = Vec::with_capacity(tabs.len());
    let mut bx = x0;
    for (offset, (tab, &width)) in tabs.iter().zip(&widths).enumerate() {
        let base_group = rect(bx, top, bx + width, bottom);
        if hosted { row.slots.push((start + offset, tab.id, base_group)); }
        base_positions.push((bx, width));
        bx += width + gap;
    }

    let tab_ghost = merge_anim
        .filter(|anim| anim.progress > 0.001)
        .and_then(|anim| match &anim.kind {
            MergePreviewKind::Tab { insert_idx, title, screen_numbers } => {
                let anchor_x = row.slots.iter().find(|(i, _, _)| *i == *insert_idx).map_or(bx, |(_, _, r)| r.left);
                if right - anchor_x < px(8) {
                    return None;
                }
                let full_w = ghost_group_width(c, px, p.font, title, screen_numbers, hosted);
                Some((
                    compute_merge_ghost_layout(
                        &row.slots, bx, top, bottom, gap, right, *insert_idx, full_w, anim.progress,
                    ),
                    title.as_str(),
                ))
            }
            MergePreviewKind::Screen { .. } => None,
        });

    let screen_ghost = merge_anim
        .filter(|anim| anim.progress > 0.001)
        .and_then(|anim| match &anim.kind {
            MergePreviewKind::Screen { session_id, is_virtual, short_number, .. } => {
                let target_offset = tabs.iter().position(|t| t.id == *session_id)?;
                let (base_x, width) = base_positions[target_offset];
                let full_extra = screen_chip_width(c, px, p.font, short_number)
                    .min((right - (base_x + width)).max(0));
                let extra_w = (full_extra as f32 * anim.progress).round() as i32;
                (extra_w > 0).then_some((target_offset, extra_w, *is_virtual, short_number.as_str(), anim.progress))
            }
            MergePreviewKind::Tab { .. } => None,
        });

    for (offset, (tab, &(base_x, width))) in tabs.iter().zip(&base_positions).enumerate() {
        let shift = tab_ghost.as_ref().map_or(0, |(g, _)| if start + offset >= g.insert_idx { g.shift_px } else { 0 })
            + screen_ghost.map_or(0, |(target_off, extra_w, ..)| if offset > target_off { extra_w } else { 0 });
        let self_extra = screen_ghost.map_or(0, |(target_off, extra_w, ..)| if offset == target_off { extra_w } else { 0 });
        let tx = base_x + shift;
        if tx + px(24) > right {
            continue;
        }
        let group = rect(tx, top, (tx + width + self_extra).min(right), bottom);
        let active = tab.id == strip.active;
        let close = Hot::TabClose(tab.id);
        let hot = hover == Some(Hot::Tab(tab.id)) || hover == Some(close)
            || matches!(hover, Some(Hot::Screen(id, _)) if id == tab.id);
        let dragged = drag.filter(|d| d.active && d.session_id == tab.id);
        let drag_outline = dragged.is_some_and(|d| d.display_id.is_none()).then(|| (rgb(pal.primary), 1.0, 1));
        let (fill, rim) = if active {
            if glass {
                if light {
                    (Some((rgb(0xffffff), 0.88)), Some((rgb(0x000000), 0.10, 1)))
                } else {
                    (Some((rgb(0xffffff), 0.20)), Some((rgb(0xffffff), 0.20, 1)))
                }
            } else if light {
                (Some((rgb(0xffffff), 1.0)), Some((rgb(0x000000), 0.10, 1)))
            } else {
                (Some((rgb(0x343846), 1.0)), Some((rgb(0xffffff), 0.14, 1)))
            }
        } else if hot {
            let f = if glass {
                (rgb(pal.glass_hover.0), pal.glass_hover.1 * 0.75)
            } else {
                (rgb(pal.text), if light { 0.06 } else { 0.07 })
            };
            (Some(f), None)
        } else {
            (None, None)
        };
        let outline = drag_outline.or(rim);
        let group_r = (group.right - group.left).min(group.bottom - group.top) / 2;
        if fill.is_some() || outline.is_some() {
            c.round_alpha(&group, group_r, fill, outline);
        }
        let cr = rect(group.right - px(22), cy - px(9), group.right - px(4), cy + px(9));
        if hosted {
            if hover == Some(close) {
                let cr_r = (cr.right - cr.left).min(cr.bottom - cr.top) / 2;
                if glass {
                    let (col, a) = if p.pressed == Some(close) { pal.glass_down } else { pal.glass_hover };
                    c.round_alpha(&cr, cr_r, Some((rgb(col), a)), None);
                } else {
                    let bg = if p.pressed == Some(close) { pal.down } else { pal.chip_hover };
                    c.round(&cr, cr_r, Some(rgb(bg)), None);
                }
            }
            let fg = rgb(if hover == Some(close) { pal.text } else if active { pal.text2 } else if hot { pal.text3 }
                else { mix(pal.text3, pal.bar_bg, 0.38) });
            let cx = (cr.left + cr.right) as f32 / 2.0;
            let y = cy as f32;
            let s = (p.pf)(3.0);
            c.lines(&[(cx - s, y - s), (cx + s, y + s)], sw, fg);
            c.lines(&[(cx + s, y - s), (cx - s, y + s)], sw, fg);
            row.hits.push((close, cr));
        }

        let text_l = tx + px(10);
        // Of the fixed capsule padding, 6dp separates the title from the chips.
        let end = group.right - (padding - px(10) - px(6));
        let screens_end = (end - self_extra).max(text_l);
        let room = screens_end - text_l;
        let screens = &tab.screens;
        let n = screens.len() as i32;
        let label_width: i32 = screens.iter().map(|s| screen_chip_width(c, px, p.font, &s.short_number)).sum();
        let name = group_title(tab);
        let text_w = c.text_width(name, p.font);
        let compact = label_width + text_w.clamp(px(16), px(38)) + px(6) > room;
        let screen_width = if compact { (room - px(6) - text_w.clamp(px(16), px(34))).max(0).min(n * px(30)) } else { label_width };
        let visible = n.min(screen_width / px(22));
        let mut sx = if visible > 0 { screens_end - screen_width } else { screens_end };
        let title = rect(text_l, top, sx - px(6), bottom);
        let title_fg = if active { pal.text } else if hot { pal.text2 } else { pal.text3 };
        c.text(&title, name, p.font, rgb(title_fg), false);

        let selected = screens.iter().position(|s| s.active).unwrap_or(0);
        let first = (selected + 1).saturating_sub(visible as usize);
        for screen in screens.iter().skip(first).take(visible as usize) {
            let w = if compact { screen_width / visible } else { screen_chip_width(c, px, p.font, &screen.short_number) };
            let r = rect(sx, top + px(2), sx + w - px(2), bottom - px(2));
            let key = Hot::Screen(tab.id, screen.index);
            let selected = screen.active && active;
            let enabled = !screen.locked_by_privacy || screen.active;
            let chip_r = (r.right - r.left).min(r.bottom - r.top) / 2;
            if let Some(drag) = dragged.filter(|d| d.display_id.as_deref() == Some(screen.display_id.as_str())
                && screens.iter().filter(|s| s.display_id == screen.display_id).count() == 1) {
                let tint = rgb(pal.primary);
                let alpha = if drag.detached_zone { 0.38 } else { 0.18 };
                c.round_alpha(&r, chip_r, Some((tint, alpha)), Some((tint, 1.0, 1)));
            } else if selected {
                let fill = if hover != Some(key) { pal.chip_on } else if p.pressed == Some(key) {
                    pal.chip_on_down
                } else { pal.chip_on_hover };
                c.round(&r, chip_r, Some(rgb(fill)), None);
            } else if enabled && hover == Some(key) {
                let (col, alpha) = if glass {
                    if p.pressed == Some(key) { pal.glass_down } else { pal.glass_chip_hover }
                } else {
                    (pal.text, if p.pressed == Some(key) { 0.18 } else { 0.10 })
                };
                c.round_alpha(&r, chip_r, Some((rgb(col), alpha)), None);
            }
            let fg = if selected { pal.chip_on_fg }
                else if !enabled { pal.text3 }
                else if hover == Some(key) { pal.text }
                else if active { pal.text2 }
                else { pal.text3 };
            draw_screen_chip_content(c, p, &r, screen.is_virtual, &screen.short_number, rgb(fg), 1.0);
            // A private screen may allow a separate window while in-place selection is locked.
            row.hits.push((key, r));
            row.keys.push((key, screen.display_id.clone()));
            sx += w;
        }
        if let Some((target_off, _, is_virtual, short_number, alpha)) = screen_ghost
            && offset == target_off
        {
            let gr = rect(screens_end, top + px(2), (end - px(2)).max(screens_end), bottom - px(2));
            draw_ghost_screen_chip(c, p, &gr, is_virtual, short_number, alpha, light);
        }
        if hosted { row.hits.push((Hot::Tab(tab.id), group)); }
    }
    let x = bx
        + tab_ghost.as_ref().map_or(0, |(g, _)| g.shift_px)
        + screen_ghost.map_or(0, |(_, extra_w, ..)| extra_w);
    if let Some((g, title)) = &tab_ghost {
        draw_ghost_pill(c, p, g, title, light);
    } else if let Some(index) = merge_anim
        .filter(|anim| anim.progress > 0.001)
        .and_then(|anim| match anim.kind {
            MergePreviewKind::Tab { insert_idx, .. } => Some(insert_idx),
            MergePreviewKind::Screen { .. } => None,
        })
        .or_else(|| {
            drag.filter(|d| d.active && d.display_id.is_none() && !d.detached_zone)
                .map(|d| d.drop_index)
        })
    {
        let insertion = row.slots.iter().find(|(i, _, _)| *i == index).map_or(x, |(_, _, r)| r.left);
        let bar_x = (insertion - gap / 2).min(right - 1);
        c.fill(&rect(bar_x - 1, top, bar_x + 1, bottom), rgb(pal.primary));
    }
    if add && x + px(TAB_ADD) <= right {
        let d = px(TAB_ADD);
        let top = (h - d) / 2;
        let r = rect(x, top, x + d, top + d);
        let hot = hover == Some(Hot::TabAdd);
        if hot {
            let add_r = d / 2;
            if glass {
                let (col, a) = if p.pressed == hover { pal.glass_down } else { pal.glass_hover };
                c.round_alpha(&r, add_r, Some((rgb(col), a)), None);
            } else {
                c.round(&r, add_r, Some(rgb(if p.pressed == hover { pal.down } else { pal.hover })), None);
            }
        }
        let cx = (r.left + r.right) as f32 / 2.0;
        let y = (r.top + r.bottom) as f32 / 2.0;
        let s = (p.pf)(5.0);
        let fg = rgb(if hot { pal.text } else { pal.text2 });
        c.lines(&[(cx - s, y), (cx + s, y)], sw, fg);
        c.lines(&[(cx, y - s), (cx, y + s)], sw, fg);
        row.hits.push((Hot::TabAdd, r));
    }
    if overflow && x + px(TAB_ADD) + px(26) <= right {
        let r = rect(x + px(TAB_ADD), top, right, bottom);
        c.text(&r, &format!("+{}", strip.tabs.len() - count), p.font, rgb(pal.text3), true);
    }
    row
}

#[test]
fn short_cjk_capsule_keeps_its_measured_name_and_full_screen_chips() {
    let look = super::tests::test_look();
    let mut c = Canvas::offscreen(1600, CAPTION * 2, rgb(PAL_DARK.bar_bg));
    for dpi in [96, 120, 144, 192] {
        let px = |v: i32| (v * dpi + 48) / 96;
        let pf = |v: f32| v * dpi as f32 / 96.0;
        let font = c.font(px(IN_CAPTION.font), false);
        let name_w = c.text_width("客厅", font);
        assert!((px(16)..px(40)).contains(&name_w));
        let paint = Paint { px: &px, pf: &pf, font, hover: None, pressed: None, stats: false,
            menu: false, audio_menu: false, files_menu: false, monitor_menu: false, more_menu: false,
            live: true, pal: &PAL_DARK };
        for hosted in [false, true] {
            let id = crate::tabs::SessionId(if hosted { 1 } else { 0 });
            let screens = crate::viewer_menu::monitor_tab_labels(&look.monitor_list, 0, false, &Default::default(), |_, _| false);
            let tab = TabItem { id, title: "客厅".into(), screens };
            let numbers: Vec<_> = tab.screens.iter().map(|s| s.short_number.clone()).collect();
            let chips: Vec<_> = numbers.iter().map(|n| screen_chip_width(&c, &px, font, n)).collect();
            assert!(chips.len() >= 2);
            let expected = px(if hosted { 36 } else { 20 }) + name_w + chips.iter().sum::<i32>();
            assert_eq!(group_width(&c, &px, font, &tab, hosted), expected);
            assert_eq!(ghost_group_width(&c, &px, font, &tab.title, &numbers, hosted), expected);
            let strip = TabStrip { active: id, tabs: vec![tab] };
            let right = strip_width(&c, &px, font, &strip, true) - px(6);
            let h = px(BAR_H);
            let row = draw_groups(&c, &paint, &strip, px(TAB_Y_INSET), right, h, &mut TabViewport::default(), None, None);
            let screen_hits: Vec<_> = row.hits.iter().filter_map(|(key, r)| matches!(key, Hot::Screen(..)).then_some(r)).collect();
            assert_eq!(screen_hits.len(), chips.len());
            assert!(screen_hits[0].left >= px(TAB_Y_INSET) + px(10) + name_w + px(6));
            for (r, w) in screen_hits.iter().zip(chips) { assert_eq!(r.right - r.left, w - px(2)); }
            let add = row.hits.iter().find(|(key, _)| *key == Hot::TabAdd);
            assert_eq!(add.is_some(), hosted);
            if let Some((_, r)) = add {
                assert_eq!((r.right - r.left, r.bottom - r.top, r.right), (px(28), px(28), right));
            }
        }
    }
}

#[test]
fn badge_centers_measured_content_inside_stable_latency_width() {
    let mut c = Canvas::offscreen(300, CAPTION, rgb(PAL_DARK.bar_bg));
    let font = c.font(IN_BAR.font, false);
    for h in [26, 33] {
        let r = rect(11, 3, 11 + 32 + stable_badge_width(&c, "888 ms", font), 3 + h);
        for s in ["1 ms", "64 ms", "888 ms"] {
            let text_w = c.text_width(s, font);
            let (cx, cy, text) = badge_content(&r, 8, 6, text_w);
            assert_eq!(cy, (r.top + r.bottom) as f32 / 2.0);
            assert_eq!(text.left as f32 - (cx + 4.0), 6.0);
            assert_eq!(text.right - text.left, text_w);
            let left_space = cx - 4.0 - r.left as f32;
            let right_space = (r.right - text.right) as f32;
            assert!((left_space - right_space).abs() <= 1.0);
        }
    }
}

#[cfg(test)]
#[test]
fn sparse_caption_hits_use_the_original_roster_index() {
    let id = crate::tabs::SessionId(1);
    let look = super::tests::test_look();
    let detached = [look.monitor_list[1].id.clone()].into();
    let screens = crate::viewer_menu::monitor_tab_labels(&look.monitor_list, 0, false, &detached, |_, _| false);
    let strip = TabStrip { active: id, tabs: vec![TabItem { id, title: "Host".into(), screens }] };
    let mut canvas = Canvas::offscreen(2560, CAPTION, rgb(PAL_DARK.bar_bg));
    let (hits, _) = draw_tabbed_caption(HWND::default(), &mut canvas, &|x| x, &|x| x, &PAL_DARK, &look, Some(&strip));
    let indices: Vec<_> = hits.iter().filter_map(|(hot, _)| match hot {
        Hot::Screen(sid, index) if *sid == id => Some(*index), _ => None,
    }).collect();
    assert_eq!(indices, [0, 2]);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_tabbed_caption(
    hwnd: HWND,
    c: &mut Canvas,
    px: &dyn Fn(i32) -> i32,
    pf: &dyn Fn(f32) -> f32,
    pal: &Pal,
    look: &Look,
    strip: Option<&TabStrip>,
) -> (Vec<(Hot, RECT)>, Vec<TabSlot>) {
    let w = c.size.right;
    let h = px(CAPTION);
    let cw = px(CAP_W);
    let f = c.font(px(IN_CAPTION.font), false);
    let active = unsafe { GetForegroundWindow() } == hwnd;
    let (hover, pressed, stats, menu, audio_menu, files_menu, monitor_menu, more_menu, drag, merge_anim) = with(|s| {
        (s.hover.map(|h| h.0), s.pressed, s.stats, s.menu, s.audio_menu, s.files_menu, s.monitor_menu, s.more_menu, s.tab_drag.clone(), s.merge_anim.clone())
    }).unwrap_or((None, None, false, false, false, false, false, false, None, None));
    let paint = Paint { px, pf, font: f, hover, pressed, stats, menu, audio_menu, files_menu, monitor_menu, more_menu, live: true, pal };

    let badge_w = stable_badge_width(c, &look.badge, f);
    let note_w = c.text_width(if w < px(850) { tr("键鼠已释放", "Input released") } else { released_note() }, f);
    let mut lay = layout(px, &IN_CAPTION, h, 0, badge_w, note_w, look);
    let detached_badge = strip.is_none().then(window::detached_caption_badge).flatten();
    let name = (strip.is_none() && detached_badge.is_none()).then(window::name).unwrap_or_default();
    let wanted = if let Some(s) = strip {
        strip_width(c, px, f, s, false)
    } else if let Some((base, _, num)) = &detached_badge {
        let prefix = if base.is_empty() { String::new() } else { format!("{base} · ") };
        c.text_width(&prefix, f) + px(13) + px(3) + c.text_width(num, f) + px(24)
    } else {
        c.text_width(&name, f) + px(20)
    };
    let right = (w - cw * 3 - px(5)).max(0);
    // The toolbar is centred on the window (not the space left over after
    // the tabs). Move it just enough to clear the groups and a drag gap.
    let gap = px(28);
    let pin_w = px(IN_CAPTION.icon_w + 5);
    let pin = right >= wanted.min(px(240)) + gap + lay.right + pin_w;
    let limit = right - if pin { pin_w } else { 0 };
    let reserve = (wanted + gap).min(limit * 3 / 5);
    lay.fit(px, limit - reserve);
    let tools_w = lay.parts.last().map_or(0, |(_, r)| r.right);
    let center = (w - tools_w) / 2;
    let shift = (wanted + gap - center).clamp(0, w / 12);
    let dx = (center + shift).max(reserve).min(limit - lay.right).max(0);
    lay.shift(dx);
    if pin {
        lay.parts.push((Part::Pin, caption_pin_rect(px, limit + px(4), h)));
    }
    let tabs_right = (dx - gap).max((dx - px(5)).min(px(200)));
    let mut row = if let Some(strip) = strip {
        let mut viewport = with(|st| std::mem::take(&mut st.tab_viewport)).unwrap_or_default();
        let mut row = draw_groups(c, &paint, strip, px(6), tabs_right, h, &mut viewport, drag.as_ref(), merge_anim.as_ref());
        with(|st| {
            st.tab_viewport = viewport;
            st.screen_keys = std::mem::take(&mut row.keys);
        });
        row
    } else {
        if tabs_right > px(14) {
            let fg = rgb(if active { pal.text } else { pal.text2 });
            if let Some((base, is_virtual, num)) = &detached_badge {
                let mut x = px(14);
                let icon_w = px(13);
                let icon_gap = px(3);
                let num_w = c.text_width(num, f);
                let badge_w = icon_w + icon_gap + num_w;
                if !base.is_empty() {
                    let prefix = format!("{base} · ");
                    let prefix_r = rect(x, 0, (tabs_right - badge_w).max(x), h);
                    c.text(&prefix_r, &prefix, f, fg, false);
                    x = (x + c.text_width(&prefix, f)).min(prefix_r.right);
                }
                if x + badge_w <= tabs_right {
                    let num_r = rect(x + icon_w + icon_gap, 0, tabs_right, h);
                    c.text(&num_r, num, f, rgb(pal.text2), false);
                    paint_display_icon(
                        c,
                        x as f32 + icon_w as f32 / 2.0,
                        h as f32 / 2.0,
                        pf(13.0),
                        *is_virtual,
                        rgb(pal.text2),
                        1.0,
                    );
                }
            } else {
                c.text(&rect(px(14), 0, tabs_right, h), &name, f, fg, false);
            }
        }
        TabRow::default()
    };
    if let Some(note) = &mut lay.note {
        note.right = note.right.min(limit);
    }
    paint_parts(c, &lay, 0, h, &IN_CAPTION, look, &paint);
    row.hits.extend(lay.parts.iter().map(|(p, r)| (Hot::Part(*p), *r)));
    let caps = [
        (Hot::Min, rect(w - cw * 3, 0, w - cw * 2, h)),
        (Hot::Max, rect(w - cw * 2, 0, w - cw, h)),
        (Hot::Close, rect(w - cw, 0, w, h)),
    ];
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    for (k, r) in caps {
        c.fill(&r, rgb(pal.bar_bg));
        let hot = hover == Some(k);
        paint_cap(c, k, &r, hot, hot && pressed == Some(k), zoomed, active, pf, pal);
        row.hits.insert(0, (k, r));
    }
    (row.hits, row.slots)
}

fn commit_caption_hits(hits: Vec<(Hot, RECT)>, tab_slots: Vec<(usize, crate::tabs::SessionId, RECT)>) {
    let need_follow = with(|s| {
        let changed = s.caption != hits;
        s.caption = hits;
        if !window::fullscreen() { s.tab_slots = tab_slots; }
        changed
            && (s.stats
                || s.menu
                || s.audio_menu
                || s.files_menu
                || s.monitor_menu
                || s.more_menu
                || s.tip_shown
                || window::no_display())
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
        Hot::Part(_) | Hot::Tab(_) | Hot::Screen(..) | Hot::TabClose(_) | Hot::TabAdd => {}
    }
}

struct Measured {
    badge_w: i32,
    note_w: i32,
    tip_w: i32,
    key_w: i32,
    value_w: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MonPopupKind {
    Monitor,
    More,
    NoDisplay,
}

struct PopupCache {
    key: u64,
    layout: Rc<MonLayout>,
}

/// The offscreen DC owns its cached GDI fonts and popup layout cache,
/// dropping all GDI handles together when recreated on DPI change or exit.
pub(super) struct MeasureDc {
    pub(super) canvas: Canvas,
    dpi_px: i32,
    bar_font_px: i32,
    bar: HFONT,
    regular: HFONT,
    bold: HFONT,
    small: HFONT,
    tiny: HFONT,
    popup_cache: Option<PopupCache>,
}

impl MeasureDc {
    pub(super) fn ensure<'a>(st: &'a mut State, px: &dyn Fn(i32) -> i32, bar_font_dp: i32) -> &'a mut Self {
        let dpi_px = px(96);
        let bar_font_px = px(bar_font_dp);
        if st.measure_dc.as_ref().is_none_or(|dc| dc.dpi_px != dpi_px || dc.bar_font_px != bar_font_px) {
            let mut canvas = Canvas::offscreen(1, 1, rgb(PAL_DARK.bar_bg));
            let bar = canvas.font(bar_font_px, false);
            let regular = canvas.font(px(13), false);
            let bold = canvas.font_weight(px(14), FONT_WEIGHT_SEMIBOLD);
            let small = canvas.font(px(12), false);
            let tiny = canvas.font(px(11), false);
            st.measure_dc = Some(MeasureDc {
                canvas,
                dpi_px,
                bar_font_px,
                bar,
                regular,
                bold,
                small,
                tiny,
                popup_cache: None,
            });
        }
        st.measure_dc.as_mut().expect("created above")
    }

    pub(super) fn fonts(&self) -> PopupFonts {
        PopupFonts { regular: self.regular, bold: self.bold, small: self.small, tiny: self.tiny }
    }
}


fn mon_cache_key(dpi_px: i32, st: &State, look: &Look, kind: MonPopupKind) -> u64 {
    let mut h = DefaultHasher::new();
    let tag = match kind {
        MonPopupKind::Monitor => 3u8,
        MonPopupKind::More => 4u8,
        MonPopupKind::NoDisplay => 5u8,
    };
    (tag, dpi_px, look.full, theme::viewer_light(), is_en(), look.host_mac).hash(&mut h);
    match kind {
        MonPopupKind::Monitor => {
            (
                look.input,
                look.vdriver_status,
                look.vdriver_error.as_str(),
                look.vdisplay_error.as_deref(),
                std::mem::discriminant(&st.mon_preset),
                st.mon_w_buf.as_str(),
                st.mon_h_buf.as_str(),
                st.mon_hz_buf.as_str(),
            )
                .hash(&mut h);
            let f = quality::follow_vdisplay_spec();
            (f.width, f.height, f.hz, f.dpi_percent).hash(&mut h);
        }
        MonPopupKind::More => {
            look.swap_ctrl_cmd.hash(&mut h);
            look.keymap_count.hash(&mut h);
            let keys = window::viewer_hotkeys();
            use crate::hotkeys::Action;
            for action in [
                Action::Boss,
                Action::Fullscreen,
                Action::Release,
                Action::GameMouse,
                Action::PrevTab,
                Action::NextTab,
                Action::Quit,
                Action::Sas,
            ] {
                keys.get(action).map(|k| k.to_string()).hash(&mut h);
            }
        }
        MonPopupKind::NoDisplay => {
            (
                look.input,
                look.vdriver_status,
                look.vdriver_error.as_str(),
                look.vdisplay_error.as_deref(),
                st.no_disp_create_open,
                std::mem::discriminant(&st.mon_preset),
                st.mon_w_buf.as_str(),
                st.mon_h_buf.as_str(),
                st.mon_hz_buf.as_str(),
            )
                .hash(&mut h);
            if st.no_disp_create_open {
                let f = quality::follow_vdisplay_spec();
                (f.width, f.height, f.hz, f.dpi_percent).hash(&mut h);
            }
        }
    }
    h.finish()
}

fn cached_mon(
    st: &mut State,
    px: &dyn Fn(i32) -> i32,
    look: &Look,
    pal: &Pal,
    kind: MonPopupKind,
) -> Rc<MonLayout> {
    let key = mon_cache_key(px(96), st, look, kind);
    let dc = MeasureDc::ensure(st, px, IN_BAR.font);
    if let Some(cache) = &dc.popup_cache
        && cache.key == key
    {
        return Rc::clone(&cache.layout);
    }
    let mut dc = st.measure_dc.take().expect("created above");
    let fonts = dc.fonts();
    let built = Rc::new(match kind {
        MonPopupKind::Monitor => monitor_create_layout_with_dc(&dc.canvas, fonts, px, st, look, pal),
        MonPopupKind::More => more_guide_layout_with_dc(&dc.canvas, fonts, px, look, pal),
        MonPopupKind::NoDisplay => no_display_card_layout_with_dc(&dc.canvas, fonts, px, st, look, pal),
    });
    dc.popup_cache = Some(PopupCache { key, layout: Rc::clone(&built) });
    st.measure_dc = Some(dc);
    built
}

/// Measures with the controls' font: the badge, the disconnect button, the
/// released note, the tip (if one is due) and the numbers' widest key and value.
fn measure(st: &mut State, px: &dyn Fn(i32) -> i32, m: &Metrics, look: &Look, tip_text: Option<&str>) -> Measured {
    let dc = MeasureDc::ensure(st, px, m.font);
    let (c, f, tf) = (&dc.canvas, dc.bar, dc.regular);
    let key_w = look.rows.iter().map(|r| c.text_width(&r.0, tf)).max().unwrap_or(0);
    let value_w = look.rows.iter().map(|r| c.text_width(&r.1, tf)).max().unwrap_or(0);
    Measured {
        badge_w: stable_badge_width(c, badge_text(look), f),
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
                && !st.more_menu
                && !st.files_menu =>
        {
            tip(p, look).map(|t| (p, t))
        }
        _ => None,
    }
}

fn panel_size(px: &dyn Fn(i32) -> i32, look: &Look, key_w: i32, value_w: i32) -> (i32, i32) {
    (px(STATS_W).max(key_w + value_w + px(32 + 24)), px(14) * 2 + px(ROW_H) * look.rows.len() as i32)
}

fn paint_panel(c: &Canvas, r: &RECT, px: &dyn Fn(i32) -> i32, f: HFONT, look: &Look, value_w: i32, pal: &Pal) {
    for (i, (k, v)) in look.rows.iter().enumerate() {
        let y = r.top + px(14) + px(ROW_H) * i as i32;
        let row = rect(r.left + px(16), y, r.right - px(16), y + px(ROW_H));
        c.text(&row, k, f, rgb(pal.text2), false);
        c.text(&rect(row.right - value_w - 2, y, row.right, y + px(ROW_H)), v, f, rgb(pal.text), false);
    }
}

const FILES_VISIBLE_ROWS: usize = 6;

pub(super) fn scroll_files(st: &mut State, count: usize, delta: i16) -> bool {
    let max = count.saturating_sub(FILES_VISIBLE_ROWS);
    st.files_wheel_remainder += i32::from(delta);
    let steps = st.files_wheel_remainder / WHEEL_DELTA as i32;
    st.files_wheel_remainder %= WHEEL_DELTA as i32;
    let next = st.files_scroll.min(max).saturating_add_signed(-(steps as isize)).min(max);
    if st.files_scroll == next {
        return false;
    }
    st.files_scroll = next;
    st.mon_hover = None;
    st.mon_pressed = None;
    true
}

fn file_page(look: &Look, scroll: usize) -> &[crate::files::TransferJobSnapshot] {
    let jobs = &look.file_jobs;
    let start = scroll.min(jobs.len().saturating_sub(FILES_VISIBLE_ROWS));
    &jobs[start..start + jobs.len().min(FILES_VISIBLE_ROWS)]
}

pub(super) fn files_panel_size(px: &dyn Fn(i32) -> i32, look: &Look, scroll: usize) -> (i32, i32) {
    let w = if look.file_jobs.is_empty() { px(244) } else { px(304) };
    // Top pad + muted section header + 2 menu rows + hairline divider.
    let top_part = px(8) + px(20) + px(30) * 2 + px(11);
    let body: i32 = if look.file_jobs.is_empty() {
        px(24)
    } else {
        let jobs = file_page(look, scroll);
        let count = jobs.len() as i32;
        let rows: i32 = jobs.iter()
            .map(|j| {
                if j.phase == crate::files::Phase::Completed {
                    px(40)
                } else {
                    px(56)
                }
            })
            .sum();
        px(20) + rows + (count - 1).max(0) * px(2)
    };
    (w, top_part + body + px(8))
}

fn paint_files_upload_icon(c: &Canvas, px: &dyn Fn(i32) -> i32, cx: i32, cy: i32, color: u32) {
    let u = (px(16) as f32 / 16.0).max(1.0);
    let sw = 1.5 * u;
    let (x, y) = (cx as f32, cy as f32);
    // Upward arrow
    c.lines(&[(x, y + 2.0 * u), (x, y - 5.0 * u)], sw, rgb(color));
    c.lines(&[(x - 3.0 * u, y - 2.2 * u), (x, y - 5.2 * u), (x + 3.0 * u, y - 2.2 * u)], sw, rgb(color));
    // Open tray
    c.lines(
        &[
            (x - 5.2 * u, y + 1.5 * u),
            (x - 5.2 * u, y + 5.0 * u),
            (x + 5.2 * u, y + 5.0 * u),
            (x + 5.2 * u, y + 1.5 * u),
        ],
        sw,
        rgb(color),
    );
}

fn paint_files_folder_icon(c: &Canvas, px: &dyn Fn(i32) -> i32, cx: i32, cy: i32, color: u32) {
    let u = (px(16) as f32 / 16.0).max(1.0);
    let sw = 1.5 * u;
    let (x, y) = (cx as f32, cy as f32);
    c.lines(
        &[
            (x - 5.5 * u, y - 4.2 * u),
            (x - 1.2 * u, y - 4.2 * u),
            (x + 0.4 * u, y - 2.4 * u),
            (x + 5.5 * u, y - 2.4 * u),
            (x + 5.5 * u, y + 4.4 * u),
            (x - 5.5 * u, y + 4.4 * u),
            (x - 5.5 * u, y - 4.2 * u),
        ],
        sw,
        rgb(color),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_files_panel(
    c: &Canvas,
    r: &RECT,
    px: &dyn Fn(i32) -> i32,
    fonts: PopupFonts,
    st: &State,
    look: &Look,
    pal: &Pal,
    hits: &mut Vec<(MonAction, RECT)>,
) {
    let glass = st.pop_gpu_glass;
    let light = theme::viewer_light();
    let text2 = if glass {
        if light { 0x3b3f4a } else { 0xcad0dc }
    } else {
        pal.text2
    };
    let text3 = if glass {
        if light { 0x5c606c } else { 0x9ea5b4 }
    } else {
        pal.text3
    };

    let pad_x = px(6);
    let inset_x = px(12);
    let row_h = px(30);
    let blue_pill = if light { 0x007AFF } else { 0x0A84FF };
    let mut y = r.top + px(8);

    // Muted macOS-style section header.
    c.text(
        &rect(r.left + inset_x, y, r.right - inset_x, y + px(20)),
        tr("文件传输", "File transfer"),
        fonts.small,
        rgb(text3),
        false,
    );
    y += px(20);

    let caps = crate::viewer_menu::files_caps(look.input, look.has_file_peer);

    // Standard macOS menu rows: "发送文件…" and "打开文件目录".
    let menu_rows = [
        (0u8, tr("发送文件…", "Send files…"), MonAction::FilesPick, caps.can_send),
        (1u8, tr("打开文件目录", "Open file folder"), MonAction::FilesOpenDefaultDir, caps.can_open_remote_dir),
    ];
    for (icon_kind, label, action, enabled) in menu_rows {
        let rr = rect(r.left + pad_x, y, r.right - pad_x, y + row_h);
        let hot = if enabled {
            let idx = hits.len();
            let hot = st.mon_hover == Some(idx);
            let down = hot && st.mon_pressed == Some(idx);
            if hot {
                let a = if down { 0.78 } else { 0.90 };
                let rr_r = (rr.right - rr.left).min(rr.bottom - rr.top) / 2;
                c.round_alpha(&rr, rr_r, Some((rgb(blue_pill), a)), None);
            }
            hot
        } else {
            false
        };
        let fg = if !enabled {
            text3
        } else if hot {
            0xffffff
        } else {
            pal.text
        };
        let icon_cx = rr.left + px(16);
        let icon_cy = y + row_h / 2;
        if icon_kind == 0 {
            paint_files_upload_icon(c, px, icon_cx, icon_cy, fg);
        } else {
            paint_files_folder_icon(c, px, icon_cx, icon_cy, fg);
        }
        c.text(
            &rect(rr.left + px(32), y, rr.right - px(10), y + row_h),
            label,
            fonts.regular,
            rgb(fg),
            false,
        );
        if enabled {
            hits.push((action, rr));
        }
        y += row_h;
    }

    // Subtle 1px hairline divider (matches Monitor / Quality / More menus).
    let sep_y = y + px(5);
    let sep_r = rect(r.left + inset_x, sep_y, r.right - inset_x, sep_y + 1);
    if glass {
        c.fill_alpha(&sep_r, rgb(pal.glass_sep.0), pal.glass_sep.1);
    } else {
        c.fill(&sep_r, rgb(pal.sep));
    }
    y += px(11);

    if look.file_jobs.is_empty() {
        let empty_hint = if !look.input {
            tr("只读会话不能发送文件", "Read-only session cannot send files")
        } else if !caps.can_drop {
            tr("文件传输通道连接中…", "Connecting file transfer…")
        } else {
            tr("拖入本机文件到窗口即可发送", "Drop local files onto this window to send")
        };
        c.text(
            &rect(r.left + inset_x, y, r.right - inset_x, y + px(24)),
            empty_hint,
            fonts.small,
            rgb(text3),
            false,
        );
        return;
    }

    // Muted section header for transfer list.
    c.text(
        &rect(r.left + inset_x, y, r.right - inset_x, y + px(20)),
        tr("传输记录", "Transfers"),
        fonts.small,
        rgb(text3),
        false,
    );
    y += px(20);

    let list_top = y;
    for job in file_page(look, st.files_scroll) {
        let is_done = job.phase == crate::files::Phase::Completed;
        let item_h = if is_done { px(40) } else { px(56) };
        let item_r = rect(r.left + pad_x, y, r.right - pad_x, y + item_h);

        if is_done {
            let open_path = job.primary_saved_path.as_ref().or(job.saved_dir.as_ref());
            let row_hot = if open_path.is_some() {
                let idx = hits.len();
                let hot = st.mon_hover == Some(idx);
                let down = hot && st.mon_pressed == Some(idx);
                if hot {
                    let a = if down { 0.78 } else { 0.90 };
                    let item_r_rad = (item_r.right - item_r.left).min(item_r.bottom - item_r.top) / 2;
                    c.round_alpha(&item_r, item_r_rad, Some((rgb(blue_pill), a)), None);
                }
                hot
            } else {
                false
            };

            let dot_r = px(3).max(3);
            let dot_cx = item_r.left + px(14);
            let dot_cy = y + item_h / 2;
            let dot_fg = if row_hot { 0xffffff } else { pal.green };
            if glass && !row_hot {
                c.circle_alpha(dot_cx, dot_cy, dot_r + px(2), Some((rgb(pal.green), 0.24)), None);
            }
            c.circle(dot_cx, dot_cy, dot_r, Some(rgb(dot_fg)), None);

            let mut right_x = item_r.right - px(10);
            if let Some(path) = open_path {
                let label = tr("打开", "Open");
                let bw = c.text_width(label, fonts.small) + px(6);
                let act_col = if row_hot { 0xffffff } else { text3 };
                c.text(
                    &rect(right_x - bw, y, right_x, y + item_h),
                    label,
                    fonts.small,
                    rgb(act_col),
                    true,
                );
                hits.push((MonAction::FilesOpenFolder(path.clone()), item_r));
                right_x -= bw + px(6);
            }

            let text_left = item_r.left + px(26);
            let text_right = right_x.max(text_left + px(40));
            c.text(
                &rect(text_left, y + px(4), text_right, y + px(21)),
                &job.title,
                fonts.regular,
                rgb(if row_hot { 0xffffff } else { pal.text }),
                false,
            );
            let dir_verb = match job.direction {
                crate::files::Direction::Send => tr("已发送", "Sent"),
                crate::files::Direction::Receive => tr("已接收", "Received"),
            };
            let meta = format!(
                "{dir_verb} · {}",
                crate::files::format_bytes(job.bytes_total.max(job.bytes_done))
            );
            c.text(
                &rect(text_left, y + px(21), text_right, y + px(36)),
                &meta,
                fonts.small,
                rgb(if row_hot { 0xe8f2ff } else { text2 }),
                false,
            );
            y += item_h + px(2);
            continue;
        }

        let row_top = y + px(4);
        let act_h = px(20);
        let dot_r = px(3).max(3);
        let dot_cx = item_r.left + px(14);
        let dot_cy = row_top + act_h / 2;
        let dot_col = match job.phase {
            crate::files::Phase::Reconnecting => pal.amber,
            crate::files::Phase::Failed => pal.red,
            crate::files::Phase::Cancelled => text3,
            _ => pal.slider_fill,
        };
        if glass && job.phase != crate::files::Phase::Cancelled {
            c.circle_alpha(dot_cx, dot_cy, dot_r + px(2), Some((rgb(dot_col), 0.24)), None);
        }
        c.circle(dot_cx, dot_cy, dot_r, Some(rgb(dot_col)), None);

        let mut act_right = item_r.right - px(8);
        let mut push_btn = |label: &str, action: MonAction| {
            let bw = (c.text_width(label, fonts.small) + px(12)).max(px(38));
            let br = rect(act_right - bw, row_top, act_right, row_top + act_h);
            let idx = hits.len();
            let hot = st.mon_hover == Some(idx);
            let down = hot && st.mon_pressed == Some(idx);
            if hot {
                let a = if down { 0.78 } else { 0.90 };
                let br_r = (br.right - br.left).min(br.bottom - br.top) / 2;
                c.round_alpha(&br, br_r, Some((rgb(blue_pill), a)), None);
            }
            c.text(&br, label, fonts.small, rgb(if hot { 0xffffff } else { text2 }), true);
            hits.push((action, br));
            act_right = br.left - px(4);
        };

        if job.can_cancel {
            push_btn(tr("取消", "Cancel"), MonAction::FilesCancel(job.job_id.clone()));
        } else if job.can_retry {
            push_btn(tr("重试", "Retry"), MonAction::FilesRetry(job.job_id.clone()));
        }

        let text_left = item_r.left + px(26);
        c.text(
            &rect(
                text_left,
                row_top,
                (act_right - px(4)).max(text_left + px(40)),
                row_top + act_h,
            ),
            &job.title,
            fonts.regular,
            rgb(pal.text),
            false,
        );

        let bar_y = row_top + px(24);
        let bar_h = px(3).max(2);
        let bar_r = rect(text_left, bar_y, item_r.right - px(10), bar_y + bar_h);
        if glass {
            let (col, a) = pal.glass_slider_track;
            c.round_alpha(&bar_r, bar_h / 2, Some((rgb(col), a)), None);
        } else {
            c.round(&bar_r, bar_h / 2, Some(rgb(pal.slider_track)), None);
        }
        let frac = if job.bytes_total > 0 {
            (job.bytes_done as f64 / job.bytes_total as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_w = ((bar_r.right - bar_r.left) as f64 * frac).round() as i32;
        if fill_w > 0 {
            let fill_col = match job.phase {
                crate::files::Phase::Reconnecting => pal.amber,
                crate::files::Phase::Failed => pal.red,
                _ => pal.slider_fill,
            };
            let fill_r = rect(bar_r.left, bar_r.top, (bar_r.left + fill_w).min(bar_r.right), bar_r.bottom);
            if glass {
                c.round_alpha(&fill_r, bar_h / 2, Some((rgb(fill_col), 0.92)), None);
            } else {
                c.round(&fill_r, bar_h / 2, Some(rgb(fill_col)), None);
            }
        }

        let dir_tag = match job.direction {
            crate::files::Direction::Send => tr("发送中", "Sending"),
            crate::files::Direction::Receive => tr("接收中", "Receiving"),
        };
        let detail = match job.phase {
            crate::files::Phase::Preparing => tr("准备中…", "Preparing…").into(),
            crate::files::Phase::Transferring => {
                let mut line = format!("{dir_tag} · {}", job.progress_line());
                if let Some(eta) = job.eta_secs {
                    if is_en() {
                        line.push_str(&format!(" · {eta}s left"));
                    } else {
                        line.push_str(&format!(" · 剩 {eta} 秒"));
                    }
                }
                line
            }
            crate::files::Phase::Reconnecting => crate::view::reconnecting_file_line(job),
            crate::files::Phase::Cancelled => tr("已取消", "Cancelled").into(),
            crate::files::Phase::Failed => job
                .error_message
                .clone()
                .unwrap_or_else(|| tr("传输失败", "Transfer failed").into()),
            crate::files::Phase::Completed => unreachable!(),
        };
        let detail_col = match job.phase {
            crate::files::Phase::Reconnecting => pal.amber,
            crate::files::Phase::Failed => pal.red,
            _ => text2,
        };
        c.text(
            &rect(text_left, row_top + px(31), item_r.right - px(10), row_top + px(48)),
            &detail,
            fonts.small,
            rgb(detail_col),
            false,
        );
        y += item_h + px(2);
    }
    let count = look.file_jobs.len();
    if count > FILES_VISIBLE_ROWS {
        let track = y - px(2) - list_top;
        let h = ((track as f32 * FILES_VISIBLE_ROWS as f32 / count as f32).round() as i32).max(px(12));
        let max = count - FILES_VISIBLE_ROWS;
        let top = list_top + ((track - h) as f32 * st.files_scroll.min(max) as f32 / max as f32).round() as i32;
        c.round(&rect(r.right - px(5), top, r.right - px(2), top + h), px(2), Some(rgb(text3)), None);
    }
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
    drag_card: bool,
    drag_label: String,
    drag_badge: String,
}

struct SyncPlan {
    pop_hwnd: HWND,
    tip_hwnd: HWND,
    tab_hwnd: HWND,
    theme_changed: bool,
    tip_changed: bool,
    cards_changed: bool,
    start_anim: bool,
    bar: Option<RECT>,
    pop: Option<RECT>,
    tip: Option<RECT>,
    tab: Option<TabPlan>,
}

/// Computes the left X coordinate for a top-edge element of width `w` anchored
/// at `ratio` (`0.0..=1.0`) within `[origin_x, origin_x + client_w]`, clamped
/// with `margin` padding from both edges.
pub(super) fn anchored_left(origin_x: i32, client_w: i32, w: i32, ratio: f32, margin: i32) -> i32 {
    let min_l = origin_x + margin;
    let max_l = (origin_x + client_w - margin - w).max(min_l);
    let center = origin_x as f32 + client_w as f32 * ratio.clamp(0.0, 1.0);
    let ideal = (center - w as f32 / 2.0).round() as i32;
    ideal.clamp(min_l, max_l)
}

/// Updates the normalized horizontal center ratio after dragging by `dx` pixels.
pub(super) fn dragged_tab_ratio(start_ratio: f32, dx: i32, client_w: i32, tab_w: i32, margin: i32) -> f32 {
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
pub(super) struct WindowOp {
    /// Show the hidden window and bring it to the top of owned popups once.
    pub(super) show_top: bool,
    /// Move an already-visible window without repainting or touching Z-order.
    pub(super) move_only: bool,
    /// Repaint the window synchronously.
    pub(super) paint: bool,
}

pub(super) fn plan_window_op(was_visible: bool, cur: Option<RECT>, target: RECT, repaint: bool) -> WindowOp {
    let (w, h) = ((target.right - target.left).max(1), (target.bottom - target.top).max(1));
    let (moved, resized) = match cur {
        Some(c) => (c.left != target.left || c.top != target.top, (c.right - c.left) != w || (c.bottom - c.top) != h),
        None => (true, true),
    };
    let paint = !was_visible || repaint || resized;
    WindowOp {
        show_top: !was_visible,
        move_only: moved && !paint,
        paint,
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

fn plan_sync(st: &mut State, release_capture: &mut Option<HWND>) -> Option<SyncPlan> {
    sync_mon_pref(st);
    let need_full = st.stats
        || st.files_menu
        || st.monitor_menu
        || st.more_menu
        || !st.mon_closing.is_empty()
        || window::no_display();
    let look = if need_full { look() } else { look_bar() };
    if st.files_menu && st.files_scroll > look.file_jobs.len().saturating_sub(FILES_VISIBLE_ROWS) {
        scroll_files(st, look.file_jobs.len(), 0);
    }
    prune_mon_closing(st, &look);
    if st.stats && look.rows.is_empty() {
        st.stats = false;
    }
    let cur_light = theme::viewer_light();
    let cur_trans = theme::transparency_enabled();
    let theme_changed = cur_light != st.last_light || cur_trans != st.last_trans;
    if theme_changed {
        st.last_light = cur_light;
        st.last_trans = cur_trans;
        st.collapsed_drawn = false;
    }
    if look.full != st.full {
        if let Some(drag) = st.tab_drag.take() {
            super::actions::clear_merge_preview(&drag, true);
            *release_capture = Some(if st.full { toolbar() } else { st.owner });
        }
        st.full = look.full;
        st.collapsed_drawn = false;
        st.hover = None;
        st.press_hot(None);
        st.m_pressed = None;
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
    let pal_pop = pal_window();
    let prev_cards = st.cascade.local_cards.clone();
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
            && !st.files_menu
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
        let tip_str = tip_due.as_ref().map(|t| t.1.as_str());
        let m = measure(st, &px, &IN_BAR, &look, tip_str);
        let ctrl_h = px(BAR_H);
        let fy = px(BAR_FLOAT_Y);
        let (origin, client_w) = owner_top(st.owner);
        let strip = floating_strip();
        let tabs_w = strip.as_ref().map_or(0, |strip| {
            let dc = MeasureDc::ensure(st, &px, IN_BAR.font);
            strip_width(&dc.canvas, &px, dc.bar, strip, true)
        });
        let controls = layout(&px, &IN_BAR, ctrl_h, 0, m.badge_w, m.note_w, &look);
        let desired = tabs_w.max(px(5)) + controls.right + px(if controls.note.is_some() { 12 } else { 5 });
        let bar_w = desired.min((client_w - px(24)).max(px(64)));
        let h = ctrl_h;
        let lay = floating_controls(&px, &m, &look, bar_w, tabs_w);
        let bar_l = anchored_left(origin.x, client_w, bar_w, st.tab_x_ratio, px(12));
        let e = eased(st.t);
        let off = ((1.0 - e) * (fy + h + px(14)) as f32).round() as i32;
        let bar_t = origin.y + fy - off;
        let bar_rect = rect(bar_l, bar_t, bar_l + bar_w, bar_t + h);
        st.bar_screen = bar_rect;
        st.parts = lay.parts;

        let show_bar = e > 0.02;
        let bar = show_bar.then_some(bar_rect);

        let pop = if show_bar && is_cascade_active(st) {
            let work = work_area(st.owner);
            let bounds = pic_screen_rect(window::picture()).unwrap_or(work);
            let active_part = if st.menu {
                Part::Quality
            } else if st.audio_menu {
                Part::Audio
            } else if st.monitor_menu {
                Part::Monitor
            } else {
                Part::More
            };
            let anchor_l = st
                .parts
                .iter()
                .find(|(p, _)| *p == active_part)
                .or_else(|| st.parts.iter().find(|(p, _)| *p == Part::More))
                .map(|(_, br)| bar_rect.left + br.left - px(6))
                .unwrap_or_else(|| anchored_left(origin.x, client_w, px(220), st.tab_x_ratio, px(6)));
            let anchor_t = bar_rect.bottom + px(3);
            plan_cascade_layout(st, &px, &look, anchor_l, anchor_t, bounds).map(|p| p.union_screen)
        } else {
            st.cascade.screen_cards.clear();
            st.cascade.local_cards.clear();
            st.cascade.local_bridges.clear();
            let (pop_size, has_pop) = popup_size(&px, st, &look, m.key_w, m.value_w, pal_pop);
            if has_pop && show_bar {
                let (pw, ph) = pop_size;
                let active_part = if st.files_menu {
                    Some(Part::Files)
                } else if st.monitor_menu {
                    Some(Part::Monitor)
                } else if st.more_menu {
                    Some(Part::More)
                } else if st.stats && !look.rows.is_empty() {
                    Some(Part::Badge)
                } else {
                    None
                };
                let pl = active_part
                    .and_then(|ap| st.parts.iter().find(|(p, _)| *p == ap))
                    .or_else(|| st.parts.iter().find(|(p, _)| *p == Part::More))
                    .map(|(_, br)| bar_rect.left + br.left - px(6))
                    .unwrap_or_else(|| anchored_left(origin.x, client_w, pw, st.tab_x_ratio, px(6)));
                let pt = bar_rect.bottom + px(4);
                let work = work_area(st.owner);
                let pr = clamp_rect(rect(pl, pt, pl + pw, pt + ph), &work, px(6));
                Some(pr)
            } else {
                None
            }
        };
        st.panel_screen = pop;
        if pop.is_none() {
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
                drag_card: false,
                drag_label: String::new(),
                drag_badge: String::new(),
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
            cards_changed: prev_cards != st.cascade.local_cards,
            start_anim,
            bar,
            pop,
            tip,
            tab,
        })
    } else {
        st.collapsed_drawn = false;
        st.parts.clear();
        st.bar_hits.clear();
        st.bar_screen = RECT::default();

        let tip_due = due_tip(st, &look);
        let tip_str = tip_due.as_ref().map(|t| t.1.as_str());
        let m = measure(st, &px, &IN_CAPTION, &look, tip_str);
        let owner = st.owner;
        let work = work_area(owner);
        let screen = |r: &RECT| {
            let mut p = POINT { x: r.left, y: r.top };
            unsafe {
                let _ = ClientToScreen(owner, &mut p);
            }
            rect(p.x, p.y, p.x + r.right - r.left, p.y + r.bottom - r.top)
        };
        let find_in = |caption: &[(Hot, RECT)], k: Hot| {
            caption.iter().find(|(h, _)| *h == k)
                .or_else(|| caption.iter().find(|(h, _)| *h == Hot::Part(Part::More)))
                .map(|(_, r)| screen(r))
        };
        let (origin, client_w) = owner_top(owner);

        // Overlap the top of floating glass menus slightly onto the titlebar bottom edge,
        // matching macOS Tahoe where menus tuck right up against the toolbar button.
        let cap_h = px(CAPTION);
        let tuck_top = origin.y + cap_h - px(6);
        let cascade_bounds = pic_screen_rect(window::picture())
            .map(|p| {
                rect(
                    p.left.max(work.left),
                    p.top.min(tuck_top).max(work.top),
                    p.right.min(work.right),
                    p.bottom.min(work.bottom),
                )
            })
            .unwrap_or(work);

        let pop = if is_cascade_active(st) {
            let active_part = if st.menu {
                Part::Quality
            } else if st.audio_menu {
                Part::Audio
            } else if st.monitor_menu {
                Part::Monitor
            } else {
                Part::More
            };
            find_in(&st.caption, Hot::Part(active_part)).and_then(|b| {
                plan_cascade_layout(st, &px, &look, b.left - px(6), tuck_top, cascade_bounds)
                    .map(|p| p.union_screen)
            })
        } else {
            st.cascade.screen_cards.clear();
            st.cascade.local_cards.clear();
            st.cascade.local_bridges.clear();
            if st.stats && !look.rows.is_empty() {
                find_in(&st.caption, Hot::Part(Part::Badge)).map(|b| {
                    let (w, h) = panel_size(&px, &look, m.key_w, m.value_w);
                    clamp_rect(rect(b.left - px(6), tuck_top, b.left - px(6) + w, tuck_top + h), &work, px(6))
                })
            } else if st.files_menu {
                find_in(&st.caption, Hot::Part(Part::Files)).map(|b| {
                    let (w, h) = files_panel_size(&px, &look, st.files_scroll);
                    let l = (b.left - px(6))
                        .min(origin.x + client_w - w - px(6))
                        .max(origin.x + px(6));
                    clamp_rect(rect(l, tuck_top, l + w, tuck_top + h), &work, px(6))
                })
            } else if st.monitor_menu {
                find_in(&st.caption, Hot::Part(Part::Monitor)).map(|b| {
                    let (w, h) = cached_mon(st, &px, &look, pal_pop, MonPopupKind::Monitor).size;
                    let l = (b.left - px(6)).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
                    clamp_rect(rect(l, tuck_top, l + w, tuck_top + h), &work, px(6))
                })
            } else if st.more_menu {
                find_in(&st.caption, Hot::Part(Part::More)).map(|b| {
                    let (w, h) = cached_mon(st, &px, &look, pal_pop, MonPopupKind::More).size;
                    let l = (b.left - px(6)).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
                    clamp_rect(rect(l, tuck_top, l + w, tuck_top + h), &work, px(6))
                })
            } else if look.no_display {
                let mut p = POINT::default();
                let mut cr = RECT::default();
                unsafe {
                    let _ = ClientToScreen(owner, &mut p);
                    let _ = GetClientRect(owner, &mut cr);
                }
                let (cw, ch) = cached_mon(st, &px, &look, pal_pop, MonPopupKind::NoDisplay).size;
                let cx = p.x + ((cr.right - cw) / 2).max(0);
                let cy = p.y + cap_h + (((cr.bottom - cap_h) - ch) / 2).max(px(24));
                Some(clamp_rect(rect(cx, cy, cx + cw, cy + ch), &work, px(6)))
            } else {
                None
            }
        };
        st.panel_screen = pop;
        if pop.is_none() {
            st.sliders.clear();
            st.mon_hits.clear();
        }

        let mut tip_changed = false;
        let tip = if let Some((p, text)) = tip_due
            && let Some(r) = find_in(&st.caption, Hot::Part(p))
        {
            let tw = m.tip_w + px(18);
            let tl = (r.left + r.right) / 2 - tw / 2;
            tip_changed = st.tip_text != text;
            st.tip_text = text;
            st.tip_shown = true;
            Some(clamp_rect(rect(tl, r.bottom + px(8), tl + tw, r.bottom + px(8) + px(26)), &work, px(6)))
        } else {
            st.tip_shown = false;
            st.tip_text.clear();
            None
        };

        let tab = st
            .tab_drag
            .as_ref()
            .filter(|drag| drag.active && (drag.detached_zone || drag.merge_target.is_some()))
            .map(|drag| {
                let w = px(244);
                let h = px(42);
                let work = unsafe {
                    let mon = MonitorFromPoint(drag.last_screen, MONITOR_DEFAULTTONEAREST);
                    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    if GetMonitorInfoW(mon, &mut mi).as_bool() {
                        mi.rcWork
                    } else {
                        work_area(owner)
                    }
                };
                let r = clamp_rect(
                    rect(drag.last_screen.x - w / 2, drag.last_screen.y - h / 2,
                        drag.last_screen.x - w / 2 + w, drag.last_screen.y - h / 2 + h),
                    &work,
                    px(4),
                );
                let label = window::current_tab_strip()
                    .and_then(|strip| strip.tabs.into_iter()
                        .find(|tab| tab.id == drag.session_id)
                        .map(|tab| group_title(&tab).to_string()))
                    .unwrap_or_else(|| tr("远程设备", "Remote").to_string());
                let badge = if let Some(target) = drag.merge_target.and_then(window_caption) {
                    format!("{} · {target}", tr("合并至", "Merge to"))
                } else if drag.merge_target.is_some() {
                    tr("合并至 · 窗口", "Merge to window").to_string()
                } else {
                    tr("新窗口", "New window").to_string()
                };
                TabPlan {
                    pos: POINT { x: r.left, y: r.top },
                    w,
                    h,
                    pill_w: 0,
                    pill_h: 0,
                    pill_y: 0,
                    alpha: 1.0,
                    active: true,
                    drag_card: true,
                    drag_label: label,
                    drag_badge: badge,
                }
            });
        Some(SyncPlan {
            pop_hwnd: st.pop_hwnd,
            tip_hwnd: st.tip_hwnd,
            tab_hwnd: st.tab_hwnd,
            theme_changed,
            tip_changed,
            cards_changed: prev_cards != st.cascade.local_cards,
            start_anim: false,
            bar: None,
            pop,
            tip,
            tab,
        })
    }
}

fn popup_size(
    px: &dyn Fn(i32) -> i32,
    st: &mut State,
    look: &Look,
    key_w: i32,
    value_w: i32,
    pal: &Pal,
) -> ((i32, i32), bool) {
    if st.files_menu {
        (files_panel_size(px, look, st.files_scroll), true)
    } else if st.monitor_menu {
        (cached_mon(st, px, look, pal, MonPopupKind::Monitor).size, true)
    } else if st.more_menu {
        (cached_mon(st, px, look, pal, MonPopupKind::More).size, true)
    } else if st.stats && !look.rows.is_empty() {
        (panel_size(px, look, key_w, value_w), true)
    } else if look.no_display {
        (cached_mon(st, px, look, pal, MonPopupKind::NoDisplay).size, true)
    } else {
        ((0, 0), false)
    }
}

fn draw_drag_card(tab_hwnd: HWND, tab: &TabPlan) {
    let px = gdi::scale(tab_hwnd);
    let pal = pal_window();
    let radius = tab.h / 2;
    let mut c = Canvas::offscreen(tab.w, tab.h, rgb(pal.pop_bg));
    let card = rect(0, 0, tab.w, tab.h);
    c.round_alpha(&card, radius, None, Some((rgb(pal.glass_rim_top.0), pal.glass_rim_top.1, 1)));
    let font = c.font(px(13), false);
    let dot = rect(px(12), (tab.h - px(8)) / 2, px(12) + px(8), (tab.h - px(8)) / 2 + px(8));
    c.round(&dot, px(4), Some(rgb(pal.green)), None);
    c.text(&rect(px(28), px(5), tab.w - px(78), tab.h - px(20)),
        &tab.drag_label, font, rgb(pal.text), false);
    c.text(&rect(px(28), tab.h - px(18), tab.w - px(10), tab.h - px(4)),
        &tab.drag_badge, font, rgb(pal.text2), false);
    c.present_layered_with(tab_hwnd, tab.pos.x, tab.pos.y, |x, y, color| {
        let alpha = coverage([0.0, 0.0, tab.w as f32, tab.h as f32], radius as f32, x, y) * 0.94;
        (color, alpha)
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

fn draw_tab_window(tab_hwnd: HWND, tab: &TabPlan) {
    if tab_hwnd.0.is_null() {
        return;
    }
    unsafe {
        let ex = GetWindowLongW(tab_hwnd, GWL_EXSTYLE);
        let next = if tab.drag_card {
            ex | WS_EX_TRANSPARENT.0 as i32
        } else {
            ex & !(WS_EX_TRANSPARENT.0 as i32)
        };
        if next != ex {
            SetWindowLongW(tab_hwnd, GWL_EXSTYLE, next);
        }
    }
    if tab.drag_card {
        draw_drag_card(tab_hwnd, tab);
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

fn pic_screen_rect(pic: HWND) -> Option<RECT> {
    if pic.0.is_null() {
        return None;
    }
    let mut cr = RECT::default();
    let mut pt = POINT::default();
    unsafe {
        if GetClientRect(pic, &mut cr).is_err() || cr.right <= 0 || cr.bottom <= 0 {
            return None;
        }
        if !ClientToScreen(pic, &mut pt).as_bool() {
            return None;
        }
    }
    Some(RECT { left: pt.x, top: pt.y, right: pt.x + cr.right, bottom: pt.y + cr.bottom })
}

fn rect_inside(r: RECT, bounds: RECT) -> bool {
    r.left >= bounds.left && r.top >= bounds.top && r.right <= bounds.right && r.bottom <= bounds.bottom
}

fn bar_fits_pic(r: RECT, bounds: RECT) -> bool {
    let h = (r.bottom - r.top).max(1);
    r.left >= bounds.left
        && r.right <= bounds.right
        && r.bottom <= bounds.bottom
        && r.bottom > bounds.top
        && r.top >= bounds.top - h
}

fn place_and_paint_layered(hwnd: HWND, r: RECT, repaint: bool, paint_fn: impl FnOnce(HWND, RECT)) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let was_visible = IsWindowVisible(hwnd).as_bool();
        let mut cur = RECT::default();
        let cur = GetWindowRect(hwnd, &mut cur).is_ok().then_some(cur);
        let op = plan_window_op(was_visible, cur, r, repaint);
        if op.paint {
            paint_fn(hwnd, r);
        } else if op.move_only {
            let _ = SetWindowPos(hwnd, None, r.left, r.top, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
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
    }
}

pub(super) fn sync_ui(hwnd: HWND, dirty: SyncDirty) {
    let Some((owner, pop_hwnd, files_menu)) = with(|st| (st.owner, st.pop_hwnd, st.files_menu)) else { return; };
    sync_file_drop(owner, pop_hwnd, files_menu);
    if window::boss_hidden() || unsafe { IsIconic(owner).as_bool() } {
        let pic = window::picture();
        if crate::liquid_glass::clear_overlay(pic) {
            window::wake_present();
        }
        if let Some((pop, tip, tab, proxy)) = with(|s| {
            s.collapsed_drawn = false;
            (s.pop_hwnd, s.tip_hwnd, s.tab_hwnd, s.proxy_hwnd)
        }) {
            for w in [hwnd, pop, tip, tab, proxy] {
                show(w, false);
            }
        }
        return;
    }
    let mut release_capture = None;
    let mut clear_proxy = None;
    let plan = with(|st| {
        let plan = plan_sync(st, &mut release_capture);
        if st.full && st.merge_anim.take().is_some() {
            clear_proxy = Some(st.proxy_hwnd);
        }
        super::actions::sync_timers(hwnd, st);
        plan
    }).flatten();
    // ReleaseCapture synchronously dispatches WM_CAPTURECHANGED.
    if release_capture.is_some_and(|target| unsafe { GetCapture() == target }) {
        unsafe { let _ = ReleaseCapture(); }
    }
    if let Some(proxy) = clear_proxy {
        unsafe { let _ = KillTimer(Some(hwnd), TIMER_MERGE_ANIM); }
        hide_caption_proxy(proxy);
    }
    let Some(plan) = plan else { return; };
    let px = gdi::scale(owner);
    let pic = window::picture();
    let pic_rect = if !pic.0.is_null()
        && crate::liquid_glass::is_gpu_ready(pic)
        && theme::transparency_enabled()
    {
        pic_screen_rect(pic)
    } else {
        None
    };

    let pop_cards = with(|st| {
        if is_cascade_active(st) {
            st.cascade.screen_cards.clone()
        } else {
            Vec::new()
        }
    })
    .unwrap_or_default();

    let bar_use_gpu = plan.bar.is_some_and(|r| pic_rect.is_some_and(|p| bar_fits_pic(r, p)));
    let pop_use_gpu = plan.pop.is_some_and(|r| pic_rect.is_some_and(|p| rect_inside(r, p)));
    let tip_use_gpu = plan.tip.is_some_and(|r| pic_rect.is_some_and(|p| rect_inside(r, p)));

    let pop_radius = px(14) as f32;
    let tip_radius = px(8) as f32;

    if let Some(pr) = pic_rect {
        let ppp = px(96) as f32 / 96.0;
        let menu_refract = if !window::fullscreen() && super::has_popup() { -11.0 } else { 34.0 } * ppp;
        let mut rects = Vec::with_capacity(crate::liquid_glass::MAX_GLASS_RECTS);
        if bar_use_gpu && let Some(r) = plan.bar {
            let h = (r.bottom - r.top).max(1) as f32;
            rects.push(crate::liquid_glass::GlassRect {
                x: (r.left - pr.left) as f32,
                y: (r.top - pr.top) as f32,
                w: (r.right - r.left).max(1) as f32,
                h,
                radius: h * 0.5,
                alpha: 1.0,
                refract_px: menu_refract,
            });
        }
        if pop_use_gpu {
            if !pop_cards.is_empty() {
                for r in &pop_cards {
                    rects.push(crate::liquid_glass::GlassRect {
                        x: (r.left - pr.left) as f32,
                        y: (r.top - pr.top) as f32,
                        w: (r.right - r.left).max(1) as f32,
                        h: (r.bottom - r.top).max(1) as f32,
                        radius: pop_radius,
                        alpha: 1.0,
                        refract_px: menu_refract,
                    });
                }
            } else if let Some(r) = plan.pop {
                rects.push(crate::liquid_glass::GlassRect {
                    x: (r.left - pr.left) as f32,
                    y: (r.top - pr.top) as f32,
                    w: (r.right - r.left).max(1) as f32,
                    h: (r.bottom - r.top).max(1) as f32,
                    radius: pop_radius,
                    alpha: 1.0,
                    refract_px: menu_refract,
                });
            }
        }
        if tip_use_gpu && let Some(r) = plan.tip {
            rects.push(crate::liquid_glass::GlassRect {
                x: (r.left - pr.left) as f32,
                y: (r.top - pr.top) as f32,
                w: (r.right - r.left).max(1) as f32,
                h: (r.bottom - r.top).max(1) as f32,
                radius: tip_radius,
                alpha: 1.0,
                refract_px: 34.0 * ppp,
            });
        }
        let changed = if rects.is_empty() {
            crate::liquid_glass::clear_overlay(pic)
        } else {
            crate::liquid_glass::update_overlay(pic, rects, ppp, theme::viewer_light())
        };
        if changed {
            window::wake_present();
        }
    } else if !pic.0.is_null() && crate::liquid_glass::clear_overlay(pic) {
        window::wake_present();
    }

    let (bar_mode_changed, pop_mode_changed, tip_mode_changed) = with(|st| {
        let changed = (
            st.bar_gpu_glass != bar_use_gpu,
            st.pop_gpu_glass != pop_use_gpu,
            st.tip_gpu_glass != tip_use_gpu,
        );
        (st.bar_gpu_glass, st.pop_gpu_glass, st.tip_gpu_glass) = (bar_use_gpu, pop_use_gpu, tip_use_gpu);
        changed
    })
    .unwrap_or_default();

    if plan.start_anim {
        unsafe {
            SetTimer(Some(hwnd), TIMER_ANIMATE, 15, None);
        }
    }
    let bar_paint = dirty.bar || plan.theme_changed || bar_mode_changed;
    let pop_paint = dirty.pop || plan.theme_changed || plan.cards_changed || pop_mode_changed;
    let tip_paint = dirty.tip || plan.theme_changed || plan.tip_changed || tip_mode_changed;
    match plan.bar {
        Some(r) => {
            let rad = (r.bottom - r.top).max(1) as f32 * 0.5;
            place_and_paint_layered(hwnd, r, bar_paint, |h, rect| paint_bar_layered(h, rect, rad));
        }
        None => show(hwnd, false),
    }
    match plan.pop {
        Some(r) => {
            place_and_paint_layered(plan.pop_hwnd, r, pop_paint, |h, rect| paint_pop_layered(h, rect, pop_radius));
        }
        None => show(plan.pop_hwnd, false),
    }
    match plan.tip {
        Some(r) => {
            place_and_paint_layered(plan.tip_hwnd, r, tip_paint, |h, rect| paint_tip_layered(h, rect, tip_radius));
        }
        None => show(plan.tip_hwnd, false),
    }
    match plan.tab {
        Some(ref tab) => draw_tab_window(plan.tab_hwnd, tab),
        None => show(plan.tab_hwnd, false),
    }
}

fn floating_strip() -> Option<TabStrip> {
    // Keep the one-tab strip even before a display is available.  Its title is
    // still a valid drag target, allowing a connecting/screenless session to be
    // merged or popped out.
    window::current_tab_strip().filter(|s| !s.tabs.is_empty())
}

fn sync_file_drop(owner: HWND, pop_hwnd: HWND, files_menu: bool) {
    let win = window::current_instance();
    let has_peer = win.toolbar.file_peer.lock().unwrap().is_some();
    let can_drop = crate::viewer_menu::files_caps(window::input(), has_peer).can_drop;
    let pic = window::picture();
    unsafe {
        windows::Win32::UI::Shell::DragAcceptFiles(owner, can_drop);
        if !pic.0.is_null() {
            windows::Win32::UI::Shell::DragAcceptFiles(pic, can_drop);
        }
        if !pop_hwnd.0.is_null() {
            windows::Win32::UI::Shell::DragAcceptFiles(pop_hwnd, can_drop && files_menu);
        }
    }
}

fn floating_controls(px: &dyn Fn(i32) -> i32, m: &Measured, look: &Look, width: i32, tabs_w: i32) -> Layout {
    let mut lay = layout(px, &IN_BAR, px(BAR_H), 0, m.badge_w, m.note_w, look);
    let pad = px(if lay.note.is_some() { 12 } else { 5 });
    let reserve = tabs_w.min(width / 2).min(px(180));
    lay.fit(px, width - reserve.max(px(5)) - pad);
    lay.shift((width - lay.right - pad).max(px(5)));
    lay
}

#[test]
fn floating_controls_fold_in_priority_order_after_fitting_a_short_tab() {
    let px = |x| x;
    let id = crate::tabs::SessionId(1);
    let strip = TabStrip { active: id, tabs: vec![TabItem { id, title: "A".into(), screens: vec![] }] };
    let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.bar_bg));
    let font = c.font(px(IN_BAR.font), false);
    let tabs_w = strip_width(&c, &px, font, &strip, true);
    assert!(tabs_w < px(180));

    let mut look = super::tests::test_look();
    look.full = true;
    let m = Measured { badge_w: stable_badge_width(&c, &look.badge, font), note_w: 0, tip_w: 0, key_w: 0, value_w: 0 };
    let all = layout(&px, &IN_BAR, px(BAR_H), 0, m.badge_w, m.note_w, &look);
    let width = tabs_w + all.right + px(5);
    let exact = floating_controls(&px, &m, &look, width, tabs_w);
    assert_eq!(exact.parts[0].0, Part::Badge);
    assert_eq!(exact.parts[0].1.left, tabs_w);
    assert_eq!(exact.parts.len(), all.parts.len());
    assert_eq!(exact.seps, [exact.parts[0].1.right + px(6)]);

    let narrow = floating_controls(&px, &m, &look, width - 1, tabs_w);
    assert!(narrow.parts.iter().any(|&(p, _)| p == Part::Badge));
    assert!(!narrow.parts.iter().any(|&(p, _)| p == Part::Files));
    assert_eq!(narrow.parts.len(), all.parts.len() - 1);
    assert_eq!(narrow.right, width - 1 - px(5));

    let mut lay = all;
    for part in [Part::Files, Part::Audio, Part::Quality, Part::Badge, Part::Full, Part::Monitor] {
        let expected: Vec<_> = lay.parts.iter().map(|&(p, _)| p).filter(|&p| p != part).collect();
        lay.fit(&px, lay.right - 1);
        assert_eq!(lay.parts.iter().map(|&(p, _)| p).collect::<Vec<_>>(), expected);
        assert_eq!(!lay.seps.is_empty(), expected.contains(&Part::Badge));
    }
    assert_eq!(lay.parts[0].0, Part::More);
}

fn paint_bar_contents(c: &Canvas, st: &mut State, look: &Look, pal: &Pal) {
    let px = gdi::scale(st.owner);
    let pf = |v: f32| v * px(96) as f32 / 96.0;
    let m = measure(st, &px, &IN_BAR, look, None);
    let strip = floating_strip();
    let font = MeasureDc::ensure(st, &px, IN_BAR.font).bar;
    let tabs_w = strip.as_ref().map_or(0, |strip| strip_width(c, &px, font, strip, true));
    let lay = floating_controls(&px, &m, look, c.size.right, tabs_w);
    let paint = Paint {
        px: &px,
        pf: &pf,
        font,
        hover: st.hover.map(|h| h.0),
        pressed: st.pressed,
        stats: st.stats,
        menu: st.menu,
        audio_menu: st.audio_menu,
        files_menu: st.files_menu,
        monitor_menu: st.monitor_menu,
        more_menu: st.more_menu,
        live: st.t > 0.9,
        pal,
    };
    let h = px(BAR_H);
    let row = if let Some(strip) = strip {
        let right = lay.parts.first().map_or(0, |(_, r)| r.left) - px(6);
        draw_groups(c, &paint, &strip, px(TAB_Y_INSET), right, h, &mut st.tab_viewport, st.tab_drag.as_ref(), st.merge_anim.as_ref())
    } else { TabRow::default() };
    st.bar_hits = row.hits;
    st.tab_slots = row.slots;
    st.screen_keys = row.keys;
    paint_parts(c, &lay, 0, h, &IN_BAR, look, &paint);
    st.parts = lay.parts;
}

fn paint_solid_card(c: &Canvas, radius: f32, bg: u32, pal: &Pal) {
    c.round_alpha(
        &c.size,
        radius.round() as i32,
        Some((rgb(bg), 1.0)),
        Some((rgb(pal.glass_rim_top.0), pal.glass_rim_top.1, 1)),
    );
}

fn paint_bar_layered(hwnd: HWND, r: RECT, radius: f32) {
    let look = look_bar();
    with(|st| {
        let pal = pal_window();
        let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
        gdi::with_glass_canvas(w, h, |c| {
            if !st.bar_gpu_glass {
                paint_solid_card(c, radius, pal.bar_bg, pal);
            }
            paint_bar_contents(c, st, &look, pal);
            c.present_layered_glass(hwnd, r.left, r.top, radius, true);
        });
    });
}

/// A cached cascade hover redraw needs no new viewer snapshot.
pub(super) fn paint_pop_contents(c: &Canvas, st: &mut State, look: Option<&Look>, pal: &Pal, radius: f32) {
    let px = gdi::scale(st.owner);
    let fonts = MeasureDc::ensure(st, &px, IN_BAR.font).fonts();
    let Some(look) = look else {
        paint_cascade_cached(c, st, &px, fonts, pal);
        return;
    };
    prune_mon_closing(st, look);
    st.sliders.clear();
    st.mon_hits.clear();
    if is_cascade_active(st) {
        paint_cascade(c, st, &px, fonts, look, pal);
        return;
    }
    if !st.pop_gpu_glass {
        paint_solid_card(c, radius, pal.pop_bg, pal);
    }
    let at = POINT { x: 0, y: 0 };
    if st.files_menu {
        let r = c.size;
        let mut hits = Vec::new();
        paint_files_panel(c, &r, &px, fonts, st, look, pal, &mut hits);
        st.mon_hits = hits;
    } else if st.monitor_menu {
        let m = cached_mon(st, &px, look, pal, MonPopupKind::Monitor);
        let mut hits = Vec::new();
        paint_mon_layout_with_fonts(c, &m, at, &px, fonts, st, pal, &mut hits);
        st.mon_hits = hits;
    } else if st.more_menu {
        let m = cached_mon(st, &px, look, pal, MonPopupKind::More);
        let mut hits = Vec::new();
        paint_mon_layout_with_fonts(c, &m, at, &px, fonts, st, pal, &mut hits);
        st.mon_hits = hits;
    } else if st.stats && !look.rows.is_empty() {
        let m = measure(st, &px, &IN_CAPTION, look, None);
        let r = c.size;
        paint_panel(c, &r, &px, fonts.regular, look, m.value_w, pal);
    } else if look.no_display {
        let m = cached_mon(st, &px, look, pal, MonPopupKind::NoDisplay);
        let mut hits = Vec::new();
        paint_mon_layout_with_fonts(c, &m, at, &px, fonts, st, pal, &mut hits);
        st.mon_hits = hits;
    }
}

fn pop_look() -> Look {
    let need_full = with(|st| {
        st.files_menu
            || st.monitor_menu
            || st.more_menu
            || st.stats
            || !st.mon_closing.is_empty()
            || window::no_display()
    })
    .unwrap_or(true);
    if need_full { look() } else { look_bar() }
}

pub(super) fn present_pop(c: &Canvas, st: &State, hwnd: HWND, r: RECT, radius: f32) {
    if is_cascade_active(st) && !st.cascade.local_cards.is_empty() {
        let mut shapes = [(RECT::default(), radius); MAX_CASCADE_DEPTH];
        let n = st.cascade.local_cards.len().min(shapes.len());
        for (dst, &card) in shapes.iter_mut().zip(&st.cascade.local_cards) {
            dst.0 = card;
        }
        c.present_layered_glass_rects(hwnd, r.left, r.top, &shapes[..n], &st.cascade.local_bridges, true);
    } else {
        c.present_layered_glass(hwnd, r.left, r.top, radius, true);
    }
}

pub(super) fn paint_pop_layered(hwnd: HWND, r: RECT, radius: f32) {
    // Fast hover/animation path: when a cascading menu already has its cached item tree,
    // skip `pop_look()` and `pic_screen_rect` and reuse the cached offscreen glass surface.
    let use_cached_cascade = with(|st| {
        is_cascade_active(st) && !st.cascade.cached_items.is_empty() && !st.cascade.local_cards.is_empty()
    })
    .unwrap_or(false);
    let look = (!use_cached_cascade).then(pop_look);
    with(|st| {
        let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
        gdi::with_glass_canvas(w, h, |c| {
            paint_pop_contents(c, st, look.as_ref(), pal_window(), radius);
            present_pop(c, st, hwnd, r, radius);
        });
    });
}

fn paint_tip_layered(hwnd: HWND, r: RECT, radius: f32) {
    with(|st| {
        let px = gdi::scale(st.owner);
        let pal = pal_window();
        let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
        let f = MeasureDc::ensure(st, &px, IN_BAR.font).regular;
        gdi::with_glass_canvas(w, h, |c| {
            if !st.tip_gpu_glass {
                paint_solid_card(c, radius, pal.pop_bg, pal);
            }
            c.text(&c.size, &st.tip_text, f, rgb(pal.text), true);
            c.present_layered_glass(hwnd, r.left, r.top, radius, false);
        });
    });
}

pub(super) fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s & 0xff) as f32, (b >> s & 0xff) as f32);
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Paints the topmost click-through tab-bar proxy overlay strictly over the
/// target window's caption rect (`0..cap_h`) so merge feedback stays visible
/// even when a dragged detached window occludes the target's title bar.
pub(super) fn paint_caption_proxy(owner: HWND, proxy_hwnd: HWND) {
    if proxy_hwnd.0.is_null()
        || owner.0.is_null()
        || window::fullscreen()
        || window::boss_hidden()
        || unsafe { IsIconic(owner).as_bool() }
    {
        show(proxy_hwnd, false);
        return;
    }
    let (origin, client_w) = owner_top(owner);
    let cap_h = gdi::scale(owner)(CAPTION);
    if client_w <= 0 || cap_h <= 0 {
        show(proxy_hwnd, false);
        return;
    }
    let mut c = Canvas::offscreen(client_w, cap_h, rgb(pal_window().bar_bg));
    let _ = draw_caption(owner, &mut c);
    c.present_layered_with(proxy_hwnd, origin.x, origin.y, |_, _, color| (color, 1.0));
    unsafe {
        let _ = SetWindowPos(
            proxy_hwnd,
            Some(HWND_TOPMOST),
            origin.x,
            origin.y,
            client_w,
            cap_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub(super) fn hide_caption_proxy(proxy_hwnd: HWND) {
    show(proxy_hwnd, false);
}

/// The session window's client area: its top left on the screen, and width.
pub(super) fn owner_top(owner: HWND) -> (POINT, i32) {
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
        Part::Files => {
            line(&[(8.0, 2.5), (8.0, 10.2)]);
            line(&[(5.2, 5.3), (8.0, 2.5), (10.8, 5.3)]);
            line(&[(2.8, 10.5), (2.8, 13.2), (13.2, 13.2), (13.2, 10.5)]);
        }
        Part::More => {
            let dr = pf(1.0).round().max(1.0) as i32;
            for x in [3.0, 8.0, 13.0] {
                let (dx, dy) = p(x, 8.0);
                c.circle(dx.round() as i32, dy.round() as i32, dr, Some(color), None);
            }
        }
        Part::Pin => {
            // Geometric pushpin matching the sibling toolbar icons (`w = pf(1.5)`):
            // 45° outline when unpinned, upright 0° solid fill when pinned.
            let (cos_a, sin_a) = if look.pinned {
                (1.0_f32, 0.0_f32)
            } else {
                let f = std::f32::consts::FRAC_1_SQRT_2;
                (f, f)
            };
            let pt = |u: f32, v: f32| p(8.0 + u * cos_a - v * sin_a, 8.0 + u * sin_a + v * cos_a);
            let body = [
                pt(-2.9, -5.2),
                pt(2.9, -5.2),
                pt(2.3, -0.9),
                pt(4.6, 1.5),
                pt(-4.6, 1.5),
                pt(-2.3, -0.9),
            ];
            if look.pinned {
                c.aa_polygon_fill(&body, w * 0.45, color, 1.0);
            } else {
                let mut closed = [body[0]; 7];
                closed[..6].copy_from_slice(&body);
                c.lines(&closed, w, color);
            }
            c.lines(&[pt(0.0, 1.5), pt(0.0, 5.7)], w, color);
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
