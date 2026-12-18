//! The title bar's menus when the host is a Mac. They look like the Windows
//! ones but offer what a Mac has: its displays and windows, the privacy
//! screen, Mac shortcuts and Force Quit; no virtual displays, display scale
//! or Ctrl+Alt+Del. The Windows menus are left as they are.
//!
//! Text stays in words ("Command", not "⌘"): Microsoft YaHei UI has no Mac
//! key symbols.

use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW},
};

use super::*;
use crate::mac_keys::{self, SHORTCUTS};

fn display_name(n: usize) -> String {
    if n == 1 {
        tr("主屏 1", "Primary 1").into()
    } else if is_en() {
        format!("Display {n}")
    } else {
        format!("屏幕 {n}")
    }
}

/// Tooltips that differ from a Windows host's.
pub(super) fn tip(part: Part, look: &Look) -> Option<String> {
    match part {
        Part::Monitor if !window::detached() => {
            let (current, count) = window::monitors();
            (count > 0).then(|| {
                if is_en() {
                    format!("Display {}/{count} (switch, pull windows)", current + 1)
                } else {
                    format!("屏幕 {}/{count}（切屏、拉窗口）", current + 1)
                }
            })
        }
        Part::More if window::detached() => {
            Some(tr("更多：Mac 快捷键、终端、指南", "More: Mac shortcuts, terminal, guide").into())
        }
        Part::More => {
            let base = tr("更多：隐私屏、锁屏、Mac 快捷键、终端", "More: privacy screen, auto-lock, Mac shortcuts, terminal");
            Some(if !look.privacy_screen {
                base.into()
            } else if is_en() {
                format!("Privacy screen ON · {base}")
            } else {
                format!("隐私屏已开启 · {base}")
            })
        }
        _ => None,
    }
}

/// A red line with a ×, on top of a menu.
fn error_banner(elems: &mut Vec<MonElem>, px: &dyn Fn(i32) -> i32, pal: &Pal, pad: i32, w: i32, y: &mut i32, err: &str) {
    error_banner_sized(elems, px, pal, pad, w, y, err, px(26), px(6));
}

#[allow(clippy::too_many_arguments)]
fn error_banner_sized(
    elems: &mut Vec<MonElem>,
    px: &dyn Fn(i32) -> i32,
    pal: &Pal,
    pad: i32,
    w: i32,
    y: &mut i32,
    err: &str,
    bh: i32,
    gap: i32,
) {
    let dismiss_w = px(22);
    let inset = px(2).min((bh / 6).max(1));
    elems.push(MonElem::Fill {
        r: rect(pad + px(4), *y, w - pad - px(4), *y + bh),
        radius: px(8),
        fill: Some(pal.red_tint),
        outline: Some((pal.red, 1)),
    });
    elems.push(MonElem::Text {
        r: rect(pad + px(12), *y, w - pad - dismiss_w - px(6), *y + bh),
        text: err.into(),
        color: pal.red_fg,
        center: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Button {
        r: rect(w - pad - dismiss_w - px(4), *y + inset, w - pad - px(6), *y + bh - inset),
        radius: px(6),
        text: "×".into(),
        action: MonAction::DismissErr,
        style: BtnStyle::Danger,
        active: false,
        disabled: false,
        font: MonFont::Small,
    });
    *y += bh + gap;
}

fn work_area_max_height(owner: HWND, px: &dyn Fn(i32) -> i32) -> Option<i32> {
    if owner.0.is_null() {
        return None;
    }
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let ok = unsafe { GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool();
    let work = if ok {
        mi.rcWork
    } else {
        let mut r = RECT::default();
        let got = unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut RECT as *mut _), Default::default())
        };
        if got.is_err() {
            return None;
        }
        r
    };
    let avail = (work.bottom - work.top) - px(12);
    (avail > 0).then_some(avail)
}

/// `‹  title` at the top of a sub-view, then a line.
#[allow(clippy::too_many_arguments)]
fn sub_header(
    elems: &mut Vec<MonElem>,
    px: &dyn Fn(i32) -> i32,
    pal: &Pal,
    pad: i32,
    w: i32,
    y: &mut i32,
    title: &str,
    back: MonAction,
    mh_h: i32,
    gap_before: i32,
    gap_after: i32,
) {
    let back_w = px(24);
    let btn_inset = px(2).min((mh_h / 8).max(1));
    let glyph_top_inset = px(1).min(btn_inset);
    let glyph_bot_inset = px(3).min((mh_h - glyph_top_inset - 1).max(0));
    elems.push(MonElem::Button {
        r: rect(pad + px(4), *y + btn_inset, pad + px(4) + back_w, *y + mh_h - btn_inset),
        radius: px(6).min((mh_h - btn_inset * 2) / 2),
        text: String::new(),
        action: back,
        style: BtnStyle::Row,
        active: false,
        disabled: false,
        font: MonFont::Bold,
    });
    elems.push(MonElem::Text {
        r: rect(pad + px(4), *y + glyph_top_inset, pad + px(4) + back_w, *y + mh_h - glyph_bot_inset),
        text: "‹".into(),
        color: pal.text,
        center: true,
        font: MonFont::Bold,
    });
    elems.push(MonElem::Text {
        r: rect(pad + px(4) + back_w + px(4), *y, w - pad - px(8), *y + mh_h),
        text: title.into(),
        color: pal.text,
        center: false,
        font: MonFont::Bold,
    });
    *y += mh_h + gap_before;
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y: *y });
    *y += gap_after;
}

/// A small grey heading inside a sub-view.
#[allow(clippy::too_many_arguments)]
fn section(elems: &mut Vec<MonElem>, px: &dyn Fn(i32) -> i32, pal: &Pal, pad: i32, w: i32, y: &mut i32, title: &str, sec_h: i32) {
    let text_h = px(16).min((sec_h * 4 / 5).max(1)).min(sec_h);
    elems.push(MonElem::Text {
        r: rect(pad + px(10), *y, w - pad - px(10), *y + text_h),
        text: title.into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    *y += sec_h;
}

/// `label ……… [keys]`, the keys in a grey pill at the right.
#[allow(clippy::too_many_arguments)]
fn key_row(c: &Canvas, f_xs: HFONT, elems: &mut Vec<MonElem>, px: &dyn Fn(i32) -> i32, pal: &Pal, pad: i32, w: i32, y: i32, rh: i32, label: &str, keys: &str) {
    let pill_margin = px(2).min(rh / 6);
    let pill_h = px(20).min((rh - pill_margin).max(1));
    let kw = c.text_width(keys, f_xs) + px(12);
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
        radius: px(6).min(pill_h / 2),
        fill: Some(pal.hover),
        outline: None,
    });
    elems.push(MonElem::Text {
        r: rect(kl, kt, kl + kw, kt + pill_h),
        text: keys.into(),
        color: pal.text2,
        center: true,
        font: MonFont::Tiny,
    });
}

/// An on/off switch at the right of a row.
fn switch(elems: &mut Vec<MonElem>, px: &dyn Fn(i32) -> i32, pal: &Pal, right: i32, y: i32, rh: i32, on: bool) {
    let sw_w = px(28);
    let sw_h = px(16);
    let knob_d = px(12);
    let sw_l = right - sw_w;
    let sw_t = y + (rh - sw_h) / 2;
    elems.push(MonElem::Fill {
        r: rect(sw_l, sw_t, right, sw_t + sw_h),
        radius: sw_h / 2,
        fill: Some(if on { pal.green } else { pal.slider_track }),
        outline: None,
    });
    let knob_x = if on { right - px(2) - knob_d } else { sw_l + px(2) };
    elems.push(MonElem::Fill {
        r: rect(knob_x, sw_t + px(2), knob_x + knob_d, sw_t + px(2) + knob_d),
        radius: knob_d / 2,
        fill: Some(pal.slider_knob),
        outline: None,
    });
}

/// 显示器: the Mac's displays, and its windows on the others to pull over.
pub(super) fn monitor_menu_layout(px: &dyn Fn(i32) -> i32, _st: &State, look: &Look, pal: &Pal) -> MonLayout {
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f = c.font(px(13), false);
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);
    let pad = px(8);
    let is_detached = window::detached();
    let names: Vec<String> = (1..=look.monitor_list.len()).map(display_name).collect();
    let specs: Vec<String> = look.monitor_list.iter().map(|m| format!("{}×{} · {}Hz", m.width, m.height, m.hz)).collect();
    let mut need_w = if is_detached { px(320) } else { px(340) };
    for (name, spec) in names.iter().zip(&specs) {
        need_w = need_w.max(pad * 2 + px(33) + c.text_width(name, f) + px(16) + c.text_width(spec, f_sm) + px(8));
    }
    let w = need_w.min(px(450));
    let mut elems = Vec::new();
    let mut y = pad;

    if let Some(err) = &look.privacy_error {
        error_banner(&mut elems, px, pal, pad, w, &mut y, err);
    }
    let mh_h = px(26);
    elems.push(MonElem::Text {
        r: rect(pad + px(8), y, w - pad - px(8), y + mh_h),
        text: tr("显示器", "Displays").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Small,
    });
    y += mh_h;

    if names.is_empty() {
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, w - pad - px(10), y + px(28)),
            text: tr("当前没有可用屏幕", "No displays available").into(),
            color: pal.text2,
            center: false,
            font: MonFont::Regular,
        });
        y += px(30);
    }
    for (idx, (name, spec)) in names.iter().zip(specs).enumerate() {
        let rh = px(34);
        let active = idx == look.monitor_idx;
        // The privacy screen covers every display of a Mac, so switching
        // stays allowed while it is on.
        elems.push(MonElem::Button {
            r: rect(pad, y, w - pad, y + rh),
            radius: px(8),
            text: String::new(),
            action: MonAction::SelectMonitor(idx, look.monitor_list[idx].id.clone()),
            style: BtnStyle::Row,
            active: false,
            disabled: false,
            font: MonFont::Regular,
        });
        elems.push(MonElem::Radio { cx: pad + px(16), cy: y + rh / 2, r: px(6), active });
        let name_l = pad + px(33);
        let name_w = c.text_width(name, f);
        elems.push(MonElem::Text {
            r: rect(name_l, y, name_l + name_w + 2, y + rh),
            text: name.clone(),
            color: pal.text,
            center: false,
            font: MonFont::Regular,
        });
        let spec_l = name_l + name_w + px(8);
        elems.push(MonElem::Text {
            r: rect(spec_l, y, (w - pad - px(8)).max(spec_l), y + rh),
            text: spec,
            color: pal.text2,
            center: false,
            font: MonFont::Small,
        });
        y += rh;
    }

    // Windows on the other displays: click one to pull it onto this display.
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
        let text_l = pad + px(33);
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
            elems.push(MonElem::ActionIcon { cx: pad + px(16), cy: y + rh / 2, kind: ActionIconKind::PullWindow, color: pal.link });
            let src_name = names.get(win.monitor as usize).map(String::as_str).unwrap_or("");
            let pill_w = if src_name.is_empty() { 0 } else { c.text_width(src_name, f_xs) + px(14) };
            let text_r = if pill_w > 0 {
                let th = px(18);
                let pl = w - pad - px(8) - pill_w;
                let pt = y + (rh - th) / 2;
                elems.push(MonElem::Fill { r: rect(pl, pt, pl + pill_w, pt + th), radius: th / 2, fill: Some(pal.tag_host_bg), outline: None });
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
            let show_sub = win.title != app;
            let app_r = if show_sub { (text_l + app_w + 2).min(text_r) } else { text_r };
            elems.push(MonElem::Text { r: rect(text_l, y, app_r, y + rh), text: app.into(), color: pal.text, center: false, font: MonFont::Regular });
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

    y += px(4);
    elems.push(MonElem::Text {
        r: rect(pad + px(10), y, w - pad - px(10), y + px(18)),
        text: tr("Ctrl+Alt+Shift+→ 切到下一块", "Ctrl+Alt+Shift+→ Next display").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    y += px(20);
    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

/// ···: privacy screen, game mouse, Mac shortcuts, Force Quit, terminal, guide.
pub(super) fn more_menu_layout(px: &dyn Fn(i32) -> i32, st: &State, look: &Look, pal: &Pal) -> MonLayout {
    let max_h = work_area_max_height(st.owner, px);
    more_menu_layout_with_max_h(px, st, look, pal, max_h)
}

/// Inner layout for the Mac host ··· menu with an optional maximum height constraint
/// (used to keep the full menu inside short high-DPI work areas, e.g. 192 DPI / 672 px).
pub(super) fn more_menu_layout_with_max_h(
    px: &dyn Fn(i32) -> i32,
    st: &State,
    look: &Look,
    pal: &Pal,
    max_h: Option<i32>,
) -> MonLayout {
    if st.more_guide {
        return guide_layout(px, pal, max_h);
    }
    if st.more_mac_keys {
        return keys_layout(px, pal, max_h);
    }
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f = c.font(px(13), false);
    let f_xs = c.font(px(11), false);
    let game_mouse = window::viewer_hotkeys().get(crate::hotkeys::Action::GameMouse).map(|h| h.to_string());
    let mut items: Vec<(ActionIconKind, &str, Option<&str>, MonAction)> = Vec::new();
    if look.input {
        items.push((
            ActionIconKind::GameMouse,
            tr("游戏鼠标", "Game mouse"),
            game_mouse.as_deref(),
            MonAction::MoreGameMouse,
        ));
        items.push((ActionIconKind::SendSas, tr("Mac 快捷键", "Mac shortcuts"), Some(tr("切换应用等 ›", "App switcher… ›")), MonAction::MoreOpenMacKeys));
        items.push((ActionIconKind::ForceQuit, tr("强制退出应用", "Force Quit"), Some(mac_keys::FORCE_QUIT_PC), MonAction::MoreSendSas));
    }
    items.push((ActionIconKind::Terminal, tr("打开远程终端", "Open remote terminal"), Some("zsh"), MonAction::MoreTerminal));
    items.push((ActionIconKind::Guide, tr("使用指南", "User guide"), Some(tr("按键对应 ›", "Key map ›")), MonAction::MoreOpenGuide));

    let is_detached = window::detached();
    let show_unlock = look.host_mac && look.privacy_allowed && look.vault_supported;
    let show_err = !is_detached && look.privacy_error.is_some();
    let show_pv = look.input && !is_detached;
    let extra_rows = if show_pv && look.privacy_allowed {
        2 + if show_unlock {
            if look.has_unlock_password { 3 } else { 2 }
        } else {
            0
        }
    } else {
        0
    };

    // Natural vertical dimensions; tightened proportionally when exceeding `max_h`.
    let mut pad = px(6);
    let mut err_bh = px(26);
    let mut err_gap = px(6);
    let mut pv_top_h = px(44);
    let mut sw_row_h = px(28);
    let mut pv_gap_before = px(6);
    let mut pv_gap_after = px(4);
    let mut rh = px(34);

    let calc_total = |pad: i32,
                      err_bh: i32,
                      err_gap: i32,
                      pv_top_h: i32,
                      sw_row_h: i32,
                      pv_gap_before: i32,
                      pv_gap_after: i32,
                      rh: i32| {
        let mut total = pad * 2;
        if show_err {
            total += err_bh + err_gap;
        }
        if show_pv {
            total += pv_top_h + sw_row_h * extra_rows + pv_gap_before + pv_gap_after;
        }
        total += rh * (items.len() as i32);
        total
    };

    let natural_h = calc_total(pad, err_bh, err_gap, pv_top_h, sw_row_h, pv_gap_before, pv_gap_after, rh);
    if let Some(limit) = max_h
        && limit > 0
        && natural_h > limit
    {
        let scale = (limit as f32 / natural_h as f32).clamp(0.45, 1.0);
        let shrink = |v: i32, min_v: i32| ((v as f32) * scale).floor().max(min_v as f32) as i32;
        pad = shrink(pad, 2);
        err_bh = shrink(err_bh, 18);
        err_gap = shrink(err_gap, 2);
        pv_top_h = shrink(pv_top_h, 30);
        sw_row_h = shrink(sw_row_h, 18);
        pv_gap_before = shrink(pv_gap_before, 2);
        pv_gap_after = shrink(pv_gap_after, 2);
        rh = shrink(rh, 20);

        while calc_total(pad, err_bh, err_gap, pv_top_h, sw_row_h, pv_gap_before, pv_gap_after, rh) > limit {
            let mut shrunk = false;
            if rh > 16 {
                rh -= 1;
                shrunk = true;
            }
            if show_pv && extra_rows > 0 && sw_row_h > 16
                && calc_total(pad, err_bh, err_gap, pv_top_h, sw_row_h, pv_gap_before, pv_gap_after, rh) > limit
            {
                sw_row_h -= 1;
                shrunk = true;
            }
            if show_pv && pv_top_h > 26
                && calc_total(pad, err_bh, err_gap, pv_top_h, sw_row_h, pv_gap_before, pv_gap_after, rh) > limit
            {
                pv_top_h -= 1;
                shrunk = true;
            }
            if show_err && err_bh > 16
                && calc_total(pad, err_bh, err_gap, pv_top_h, sw_row_h, pv_gap_before, pv_gap_after, rh) > limit
            {
                err_bh -= 1;
                shrunk = true;
            }
            if pad > 1
                && calc_total(pad, err_bh, err_gap, pv_top_h, sw_row_h, pv_gap_before, pv_gap_after, rh) > limit
            {
                pad -= 1;
                shrunk = true;
            }
            if !shrunk {
                break;
            }
        }
    }

    let f_sm = c.font(px(12), false);
    let mut need_w = if look.input && !is_detached { px(286) } else { px(236) };
    for (_, title, hint, _) in &items {
        let hint_w = hint.map_or(0, |h| px(16) + c.text_width(h, f_xs));
        need_w = need_w.max(pad * 2 + px(36) + c.text_width(title, f) + hint_w + px(14));
    }
    let pw_label = if look.has_unlock_password {
        tr("修改已保存密码", "Change saved password")
    } else {
        tr("设置 Mac 锁屏密码", "Set Mac lock-screen password")
    };
    let pw_hint = if look.has_unlock_password {
        tr("已保存 ›", "Saved ›")
    } else {
        tr("未设置 ›", "Not set ›")
    };
    if look.input && !is_detached && show_unlock {
        need_w = need_w.max(
            pad * 2 + px(24) + c.text_width(pw_label, f_sm) + px(16) + c.text_width(pw_hint, f_xs) + px(12),
        );
    }
    let w = need_w.min(px(340));
    let mut elems = Vec::new();
    let mut y = pad;

    if !is_detached && let Some(err) = &look.privacy_error {
        error_banner_sized(&mut elems, px, pal, pad, w, &mut y, err, err_bh, err_gap);
    }

    // The privacy screen: as on Windows, but the Mac covers its own displays.
    if show_pv {
        let pv_h = pv_top_h + sw_row_h * extra_rows;
        let btn_txt = match look.privacy_pending {
            Some(true) => tr("正在开启…", "Turning on…"),
            Some(false) => tr("正在关闭…", "Turning off…"),
            None if look.privacy_screen => tr("关闭", "Turn off"),
            None => tr("开启", "Turn on"),
        };
        let btn_w = c.text_width(btn_txt, f_xs) + px(22);
        let btn_h = px(24).min((pv_top_h - px(6)).max(16));
        let btn_l = w - pad - px(8) - btn_w;
        let btn_t = y + (pv_top_h - btn_h) / 2;
        let title_top = y + (pv_top_h / 10).max(2);
        let title_bot = y + (pv_top_h * 52 / 100);
        let sub_bot = y + pv_top_h - (pv_top_h / 10).max(2);
        let sw_pad_y = px(4).min((sw_row_h / 8).max(1));
        elems.push(MonElem::Fill {
            r: rect(pad + px(4), y, w - pad - px(4), y + pv_h),
            radius: px(8),
            fill: Some(if look.privacy_screen { pal.green_tint } else { pal.hover }),
            outline: look.privacy_screen.then_some((pal.green, 1)),
        });
        elems.push(MonElem::Text {
            r: rect(pad + px(12), title_top, btn_l - px(8), title_bot),
            text: if look.privacy_screen { tr("隐私屏已开启", "Privacy screen on") } else { tr("隐私屏", "Privacy screen") }.into(),
            color: if look.privacy_screen { pal.green_fg } else if look.privacy_allowed { pal.text } else { pal.text2 },
            center: false,
            font: MonFont::Bold,
        });
        let pv_sub = if !look.privacy_allowed {
            tr("仅免确认设备（我的设备）可用", "Only auto-accept devices (My devices)")
        } else if look.privacy_screen {
            tr("断开后先锁屏再移除遮挡", "Locks the Mac before uncovering it")
        } else {
            tr("开启后，Mac 屏幕被遮挡且本机键鼠失效", "Covers the Mac's screens and blocks its input")
        };
        elems.push(MonElem::Text {
            r: rect(pad + px(12), title_bot, btn_l - px(8), sub_bot),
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
            let sw_r = w - pad - px(12);
            let sw_l = sw_r - px(28);
            let rows = [
                (MonAction::ToggleAutoPrivacy, tr("连接此 Mac 时自动开启", "Auto-enable on connect"), look.privacy_auto, false),
                (
                    MonAction::ToggleLockOnDisconnect,
                    if look.privacy_screen {
                        tr("断开后自动锁屏（隐私屏已强制开启）", "Auto-lock on disconnect (forced by privacy)")
                    } else {
                        tr("断开后自动锁屏", "Auto-lock on disconnect")
                    },
                    look.privacy_screen || look.lock_on_disconnect,
                    look.privacy_screen,
                ),
            ];
            let mut ry = y + pv_top_h;
            for (action, label, on, disabled) in rows {
                elems.push(MonElem::Line { l: pad + px(12), r: w - pad - px(12), y: ry });
                elems.push(MonElem::Button {
                    r: rect(pad + px(4), ry, w - pad - px(4), ry + sw_row_h),
                    radius: px(6),
                    text: String::new(),
                    action,
                    style: BtnStyle::Row,
                    active: false,
                    disabled,
                    font: MonFont::Tiny,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(12), ry + sw_pad_y, sw_l - px(8), ry + sw_row_h - sw_pad_y),
                    text: label.into(),
                    color: if disabled { pal.text3 } else { pal.text2 },
                    center: false,
                    font: MonFont::Small,
                });
                switch(&mut elems, px, pal, sw_r, ry, sw_row_h, on);
                ry += sw_row_h;
            }
            if show_unlock {
                elems.push(MonElem::Line { l: pad + px(12), r: w - pad - px(12), y: ry });
                elems.push(MonElem::Button {
                    r: rect(pad + px(4), ry, w - pad - px(4), ry + sw_row_h),
                    radius: px(6),
                    text: String::new(),
                    action: MonAction::ToggleAutoUnlock,
                    style: BtnStyle::Row,
                    active: false,
                    disabled: false,
                    font: MonFont::Tiny,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(12), ry + sw_pad_y, sw_l - px(8), ry + sw_row_h - sw_pad_y),
                    text: tr("连接时自动解锁", "Auto-unlock on connect").into(),
                    color: pal.text2,
                    center: false,
                    font: MonFont::Small,
                });
                switch(&mut elems, px, pal, sw_r, ry, sw_row_h, look.auto_unlock && look.has_unlock_password);
                ry += sw_row_h;

                elems.push(MonElem::Line { l: pad + px(12), r: w - pad - px(12), y: ry });
                elems.push(MonElem::Button {
                    r: rect(pad + px(4), ry, w - pad - px(4), ry + sw_row_h),
                    radius: px(6),
                    text: String::new(),
                    action: MonAction::SetUnlockPassword,
                    style: BtnStyle::Row,
                    active: false,
                    disabled: false,
                    font: MonFont::Tiny,
                });
                let hw = c.text_width(pw_hint, f_xs);
                elems.push(MonElem::Text {
                    r: rect(w - pad - px(12) - hw - 2, ry + sw_pad_y, w - pad - px(12), ry + sw_row_h - sw_pad_y),
                    text: pw_hint.into(),
                    color: pal.text3,
                    center: false,
                    font: MonFont::Tiny,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(12), ry + sw_pad_y, w - pad - px(12) - hw - px(10), ry + sw_row_h - sw_pad_y),
                    text: pw_label.into(),
                    color: pal.text2,
                    center: false,
                    font: MonFont::Small,
                });
                ry += sw_row_h;

                if look.has_unlock_password {
                    elems.push(MonElem::Line { l: pad + px(12), r: w - pad - px(12), y: ry });
                    elems.push(MonElem::Button {
                        r: rect(pad + px(4), ry, w - pad - px(4), ry + sw_row_h),
                        radius: px(6),
                        text: String::new(),
                        action: MonAction::ClearUnlockPassword,
                        style: BtnStyle::Row,
                        active: false,
                        disabled: false,
                        font: MonFont::Tiny,
                    });
                    elems.push(MonElem::Text {
                        r: rect(pad + px(12), ry + sw_pad_y, w - pad - px(12), ry + sw_row_h - sw_pad_y),
                        text: tr("清除已保存密码", "Clear saved password").into(),
                        color: pal.red_fg,
                        center: false,
                        font: MonFont::Small,
                    });
                }
            }
        }
        y += pv_h + pv_gap_before;
        elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
        y += pv_gap_after;
    }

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
        elems.push(MonElem::ActionIcon { cx: pad + px(16), cy: y + rh / 2, kind: icon_kind, color: pal.text2 });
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

/// ··· › Mac 快捷键: click one to send it; the keys to type it here beside it.
fn keys_layout(px: &dyn Fn(i32) -> i32, pal: &Pal, max_h: Option<i32>) -> MonLayout {
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);
    let n_rows = SHORTCUTS.len() as i32;

    // Natural vertical dimensions; tightened proportionally when exceeding `max_h`.
    let mut pad = px(6);
    let mut hdr_h = px(26);
    let mut hdr_gap1 = px(4);
    let mut hdr_gap2 = px(8);
    let mut sec_h = px(20);
    let mut rh = px(30);

    let calc_total = |pad: i32, hdr_h: i32, hdr_gap1: i32, hdr_gap2: i32, sec_h: i32, rh: i32| {
        pad * 2 + hdr_h + hdr_gap1 + hdr_gap2 + sec_h + rh * n_rows
    };

    let natural_h = calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh);
    if let Some(limit) = max_h
        && limit > 0
        && natural_h > limit
    {
        let scale = (limit as f32 / natural_h as f32).clamp(0.45, 1.0);
        let shrink = |v: i32, min_v: i32| ((v as f32) * scale).floor().max(min_v as f32) as i32;
        pad = shrink(pad, 2);
        hdr_h = shrink(hdr_h, 18);
        hdr_gap1 = shrink(hdr_gap1, 2);
        hdr_gap2 = shrink(hdr_gap2, 2);
        sec_h = shrink(sec_h, 14);
        rh = shrink(rh, 18);

        while calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh) > limit {
            let mut shrunk = false;
            if rh > 16 {
                rh -= 1;
                shrunk = true;
            }
            if hdr_h > 16 && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh) > limit {
                hdr_h -= 1;
                shrunk = true;
            }
            if sec_h > 12 && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh) > limit {
                sec_h -= 1;
                shrunk = true;
            }
            if hdr_gap2 > 2 && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh) > limit {
                hdr_gap2 -= 1;
                shrunk = true;
            }
            if hdr_gap1 > 1 && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh) > limit {
                hdr_gap1 -= 1;
                shrunk = true;
            }
            if pad > 1 && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh) > limit {
                pad -= 1;
                shrunk = true;
            }
            if !shrunk {
                break;
            }
        }
    }

    let note = tr("点按发送到 Mac；右侧是本机键盘的按法", "Click to send; right: the same keys here");
    let mut need_w = px(300).max(pad * 2 + px(24) + c.text_width(note, f_xs));
    for k in SHORTCUTS {
        need_w = need_w.max(pad * 2 + px(16) + c.text_width(k.label(), f_sm) + px(24) + c.text_width(k.pc, f_xs) + px(20));
    }
    let w = need_w.min(px(380));
    let mut elems = Vec::new();
    let mut y = pad;
    sub_header(
        &mut elems,
        px,
        pal,
        pad,
        w,
        &mut y,
        tr("Mac 快捷键", "Mac shortcuts"),
        MonAction::MoreBackFromMacKeys,
        hdr_h,
        hdr_gap1,
        hdr_gap2,
    );
    section(&mut elems, px, pal, pad, w, &mut y, note, sec_h);
    for (i, k) in SHORTCUTS.iter().enumerate() {
        elems.push(MonElem::Button {
            r: rect(pad, y, w - pad, y + rh),
            radius: px(8).min(rh / 2),
            text: String::new(),
            action: MonAction::SendMacShortcut(i),
            style: BtnStyle::Row,
            active: false,
            disabled: false,
            font: MonFont::Small,
        });
        key_row(&c, f_xs, &mut elems, px, pal, pad, w, y, rh, k.label(), k.pc);
        y += rh;
    }
    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

/// ··· › 使用指南: which key is which on the Mac, this window's shortcuts, tips.
fn guide_layout(px: &dyn Fn(i32) -> i32, pal: &Pal, max_h: Option<i32>) -> MonLayout {
    let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);
    let map = mac_keys::key_map();
    use crate::hotkeys::Action;
    let keys = crate::window::viewer_hotkeys();
    let label = |action| keys.get(action).map_or_else(|| tr("已禁用", "Disabled").to_owned(), |h| h.to_string());
    let shortcuts = [
        (tr("老板模式", "Boss mode"), label(Action::Boss)),
        (tr("全屏 / 退出全屏", "Toggle fullscreen"), label(Action::Fullscreen)),
        (tr("释放键鼠（切回本机）", "Release mouse & keyboard"), label(Action::Release)),
        (tr("切换游戏鼠标", "Toggle game mouse"), label(Action::GameMouse)),
        (tr("退出游戏鼠标", "Leave game mouse"), tr("长按 Esc", "Hold Esc").to_owned()),
        (tr("退出远程会话", "Close remote session"), label(Action::Quit)),
        (tr("切换远端显示器", "Switch remote display"), "Ctrl+Alt+Shift+←/→/1-9".to_owned()),
        (tr("强制退出应用", "Force Quit"), tr("Ctrl+Alt+Esc 或 End", "Ctrl+Alt+Esc or End").to_owned()),
    ];
    let tips: [&str; 3] = [
        tr("复制粘贴照常按 Ctrl+C / Ctrl+V", "Copy and paste: Ctrl+C / Ctrl+V as usual"),
        tr("全屏：点击顶部白条展开工具栏，可左右拖动", "Fullscreen: click top pill to expand, drag to move"),
        tr("切回本机：窗口模式点窗外；释放后点画面恢复", "Switch back: click outside; click canvas to resume"),
    ];

    let n_key_rows = (map.len() + shortcuts.len()) as i32;
    let n_tips = tips.len() as i32;

    // Natural vertical dimensions; tightened proportionally when exceeding `max_h`.
    let mut pad = px(6);
    let mut hdr_h = px(26);
    let mut hdr_gap1 = px(4);
    let mut hdr_gap2 = px(8);
    let mut sec_h = px(20);
    let mut rh = px(28);
    let mut div_before = px(4);
    let mut div_after = px(8);
    let mut tip_hdr_h = px(18);
    let mut tip_h = px(20);

    let calc_total = |pad: i32,
                      hdr_h: i32,
                      hdr_gap1: i32,
                      hdr_gap2: i32,
                      sec_h: i32,
                      rh: i32,
                      div_before: i32,
                      div_after: i32,
                      tip_hdr_h: i32,
                      tip_h: i32| {
        pad * 2
            + hdr_h
            + hdr_gap1
            + hdr_gap2
            + sec_h * 2
            + rh * n_key_rows
            + (div_before + div_after) * 2
            + tip_hdr_h
            + tip_h * n_tips
    };

    let natural_h = calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h);
    if let Some(limit) = max_h
        && limit > 0
        && natural_h > limit
    {
        let scale = (limit as f32 / natural_h as f32).clamp(0.45, 1.0);
        let shrink = |v: i32, min_v: i32| ((v as f32) * scale).floor().max(min_v as f32) as i32;
        pad = shrink(pad, 2);
        hdr_h = shrink(hdr_h, 18);
        hdr_gap1 = shrink(hdr_gap1, 2);
        hdr_gap2 = shrink(hdr_gap2, 2);
        sec_h = shrink(sec_h, 14);
        rh = shrink(rh, 18);
        div_before = shrink(div_before, 2);
        div_after = shrink(div_after, 2);
        tip_hdr_h = shrink(tip_hdr_h, 14);
        tip_h = shrink(tip_h, 14);

        while calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit {
            let mut shrunk = false;
            if rh > 16 {
                rh -= 1;
                shrunk = true;
            }
            if tip_h > 12
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                tip_h -= 1;
                shrunk = true;
            }
            if hdr_h > 16
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                hdr_h -= 1;
                shrunk = true;
            }
            if sec_h > 12
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                sec_h -= 1;
                shrunk = true;
            }
            if tip_hdr_h > 12
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                tip_hdr_h -= 1;
                shrunk = true;
            }
            if div_after > 2
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                div_after -= 1;
                shrunk = true;
            }
            if hdr_gap2 > 2
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                hdr_gap2 -= 1;
                shrunk = true;
            }
            if div_before > 1
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                div_before -= 1;
                shrunk = true;
            }
            if hdr_gap1 > 1
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                hdr_gap1 -= 1;
                shrunk = true;
            }
            if pad > 1
                && calc_total(pad, hdr_h, hdr_gap1, hdr_gap2, sec_h, rh, div_before, div_after, tip_hdr_h, tip_h) > limit
            {
                pad -= 1;
                shrunk = true;
            }
            if !shrunk {
                break;
            }
        }
    }

    let mut need_w = px(324);
    for (label, key) in map.iter() {
        need_w = need_w.max(pad * 2 + px(16) + c.text_width(label, f_sm) + px(16) + c.text_width(key, f_xs) + px(22));
    }
    for (label, key) in &shortcuts {
        need_w = need_w.max(pad * 2 + px(16) + c.text_width(label, f_sm) + px(16) + c.text_width(key, f_xs) + px(22));
    }
    for tip in &tips {
        need_w = need_w.max(pad * 2 + px(24) + c.text_width(tip, f_xs));
    }
    let w = need_w.min(px(380));
    let mut elems = Vec::new();
    let mut y = pad;
    sub_header(
        &mut elems,
        px,
        pal,
        pad,
        w,
        &mut y,
        tr("使用指南", "User guide"),
        MonAction::MoreBackFromGuide,
        hdr_h,
        hdr_gap1,
        hdr_gap2,
    );

    section(&mut elems, px, pal, pad, w, &mut y, tr("按键对应（本机 → Mac）", "Keys (here → Mac)"), sec_h);
    for (pc, mac) in map {
        key_row(&c, f_xs, &mut elems, px, pal, pad, w, y, rh, pc, mac);
        y += rh;
    }
    y += div_before;
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += div_after;

    section(&mut elems, px, pal, pad, w, &mut y, tr("常用快捷键", "Shortcuts"), sec_h);
    for (label, key) in shortcuts {
        key_row(&c, f_xs, &mut elems, px, pal, pad, w, y, rh, label, &key);
        y += rh;
    }
    y += div_before;
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += div_after;

    let tip_hdr_text_h = px(16).min((tip_hdr_h - (tip_hdr_h / 9).max(1)).max(1));
    elems.push(MonElem::Text {
        r: rect(pad + px(10), y, w - pad - px(10), y + tip_hdr_text_h),
        text: tr("操作提示", "Tips").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    y += tip_hdr_h;
    for tip in tips {
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, w - pad - px(10), y + tip_h),
            text: format!("· {tip}"),
            color: pal.text2,
            center: false,
            font: MonFont::Tiny,
        });
        y += tip_h;
    }
    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

/// The card over the picture when the Mac shows no display (lid closed,
/// asleep): offers a wake button when the host supports remote wake.
pub(super) fn no_display_card_layout(px: &dyn Fn(i32) -> i32, look: &Look, pal: &Pal) -> MonLayout {
    let w = px(352);
    let pad = px(22);
    let mut elems = Vec::new();
    let mut y = pad;
    elems.push(MonElem::Text {
        r: rect(pad, y, w - pad, y + px(22)),
        text: tr("对方 Mac 没有可用显示器", "No display available on the Mac").into(),
        color: pal.text,
        center: true,
        font: MonFont::Bold,
    });
    y += px(26);
    elems.push(MonElem::Text {
        r: rect(pad, y, w - pad, y + px(18)),
        text: tr("唤醒 Mac 或接上显示器后即可远程查看", "Wake the Mac or connect a display to continue").into(),
        color: pal.text2,
        center: true,
        font: MonFont::Small,
    });
    y += px(22);
    if look.host_mac && look.can_unlock && look.input && look.privacy_allowed {
        let mut c = Canvas::offscreen(1, 1, rgb(pal.pop_bg));
        let f = c.font(px(13), false);
        let btxt = tr("唤醒屏幕", "Wake display");
        y += px(10);
        let bh = px(32);
        let bw = (c.text_width(btxt, f) + px(34)).min(w - pad * 2);
        let bl = (w - bw) / 2;
        elems.push(MonElem::Button {
            r: rect(bl, y, bl + bw, y + bh),
            radius: bh / 2,
            text: btxt.into(),
            action: MonAction::WakeMacDisplay,
            style: BtnStyle::Primary,
            active: false,
            disabled: false,
            font: MonFont::Regular,
        });
        y += bh;
    }
    MonLayout { size: (w, y + pad), radius: px(14), elems }
}
