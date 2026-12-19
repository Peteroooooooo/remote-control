//! Lightweight visual layer for the Linux lobby.
//!
//! The palette and card/control shapes mirror the Windows/macOS lobby
//! (`lobby/ui/palette.rs`, `widgets.rs`) without its animations or ambient
//! backdrop. The Linux node exposes the same settings requests, so the same
//! settings surface is available here.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Response, RichText, Sense, Shadow, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::theme::{ThemeAxes, ThemeStyle};

#[derive(Clone, Copy)]
pub struct Pal {
    pub bg: Color32,
    pub side: Color32,
    pub card: Color32,
    pub card_hi: Color32,
    pub field: Color32,
    pub stroke: Color32,
    pub sep: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    pub accent: Color32,
    pub accent_tint: Color32,
    pub on_accent: Color32,
    pub btn: Color32,
    pub btn_hover: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub green: Color32,
    pub green_bg: Color32,
    pub amber: Color32,
    pub amber_bg: Color32,
    pub red: Color32,
    pub red_bg: Color32,
    pub blue: Color32,
    pub blue_bg: Color32,
    pub shadow: Color32,
    pub light: bool,
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(360.0) / 360.0;
    let (r, g, b) = if s <= 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        let hue = |mut t: f32| {
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            }
        };
        (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
    };
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

fn accent(axes: ThemeAxes, light: bool) -> Color32 {
    if axes.vivid <= 3 {
        return if light { Color32::from_rgb(0x00, 0x7a, 0xff) } else { Color32::from_rgb(0x0a, 0x84, 0xff) };
    }
    let s = (0.42 + (axes.vivid as f32 / 100.0) * 0.40).min(0.86);
    let l = if light { 0.46 } else { 0.68 };
    hsl_to_rgb(axes.hue as f32, s, l)
}

pub fn pal(light: bool, axes: ThemeAxes) -> Pal {
    let ac = accent(axes, light);
    if light {
        Pal {
            bg: Color32::from_rgb(0xee, 0xf0, 0xf4),
            side: Color32::from_rgb(0xf6, 0xf7, 0xfa),
            card: Color32::from_rgb(0xff, 0xff, 0xff),
            card_hi: Color32::from_rgb(0xf7, 0xf8, 0xfb),
            field: Color32::from_rgb(0xff, 0xff, 0xff),
            stroke: Color32::from_rgb(0xd5, 0xd9, 0xe2),
            sep: Color32::from_rgb(0xe3, 0xe6, 0xed),
            text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
            text2: Color32::from_rgb(0x55, 0x5a, 0x66),
            text3: Color32::from_rgb(0x8a, 0x8f, 0x9c),
            accent: ac,
            accent_tint: Color32::from_rgba_premultiplied(
                (ac.r() as f32 * 0.14) as u8,
                (ac.g() as f32 * 0.14) as u8,
                (ac.b() as f32 * 0.14) as u8,
                36,
            ),
            on_accent: Color32::from_rgb(0xff, 0xff, 0xff),
            btn: Color32::from_rgb(0xe8, 0xea, 0xf0),
            btn_hover: Color32::from_rgb(0xdd, 0xe1, 0xea),
            hover: Color32::from_rgb(0xe9, 0xed, 0xf5),
            selected: Color32::from_rgb(0xe2, 0xe8, 0xf5),
            green: Color32::from_rgb(0x1f, 0x9d, 0x48),
            green_bg: Color32::from_rgb(0xe3, 0xf6, 0xe9),
            amber: Color32::from_rgb(0xb8, 0x6e, 0x00),
            amber_bg: Color32::from_rgb(0xfd, 0xf1, 0xdc),
            red: Color32::from_rgb(0xd9, 0x2d, 0x20),
            red_bg: Color32::from_rgb(0xfd, 0xe7, 0xe5),
            blue: Color32::from_rgb(0x00, 0x66, 0xd6),
            blue_bg: Color32::from_rgb(0xe4, 0xef, 0xff),
            shadow: Color32::from_black_alpha(18),
            light,
        }
    } else {
        Pal {
            bg: Color32::from_rgb(0x0d, 0x0f, 0x17),
            side: Color32::from_rgb(0x11, 0x13, 0x1c),
            card: Color32::from_rgb(0x17, 0x1a, 0x24),
            card_hi: Color32::from_rgb(0x1e, 0x22, 0x30),
            field: Color32::from_rgb(0x10, 0x13, 0x1b),
            stroke: Color32::from_rgb(0x2a, 0x2e, 0x3b),
            sep: Color32::from_rgb(0x23, 0x27, 0x35),
            text: Color32::from_rgb(0xf5, 0xf5, 0xf7),
            text2: Color32::from_rgb(0xb3, 0xb6, 0xc2),
            text3: Color32::from_rgb(0x7d, 0x81, 0x90),
            accent: ac,
            accent_tint: Color32::from_rgba_premultiplied(
                (ac.r() as f32 * 0.18) as u8,
                (ac.g() as f32 * 0.18) as u8,
                (ac.b() as f32 * 0.18) as u8,
                46,
            ),
            on_accent: Color32::from_rgb(0x0b, 0x0d, 0x14),
            btn: Color32::from_rgb(0x22, 0x26, 0x36),
            btn_hover: Color32::from_rgb(0x2b, 0x30, 0x44),
            hover: Color32::from_rgb(0x1d, 0x22, 0x31),
            selected: Color32::from_rgb(0x23, 0x2b, 0x3d),
            green: Color32::from_rgb(0x30, 0xd1, 0x58),
            green_bg: Color32::from_rgb(0x13, 0x33, 0x22),
            amber: Color32::from_rgb(0xff, 0xb3, 0x40),
            amber_bg: Color32::from_rgb(0x3a, 0x2b, 0x12),
            red: Color32::from_rgb(0xff, 0x45, 0x3a),
            red_bg: Color32::from_rgb(0x3a, 0x1a, 0x1a),
            blue: Color32::from_rgb(0x0a, 0x84, 0xff),
            blue_bg: Color32::from_rgb(0x13, 0x2a, 0x4a),
            shadow: Color32::from_black_alpha(90),
            light,
        }
    }
}

pub fn apply(ctx: &egui::Context, light: bool, p: &Pal) {
    let theme = if light { egui::Theme::Light } else { egui::Theme::Dark };
    ctx.set_theme(theme);
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.stroke);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow { offset: [0, 8], blur: 24, spread: 0, color: p.shadow };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 14, spread: 0, color: p.shadow };
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = p.side;
    v.selection.bg_fill = p.accent_tint;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = Color32::TRANSPARENT;
    w.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.stroke);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = CornerRadius::same(8);
    for (state, fill) in [(&mut w.inactive, p.btn), (&mut w.hovered, p.btn_hover), (&mut w.active, p.btn), (&mut w.open, p.btn_hover)] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, p.stroke);
        state.fg_stroke = Stroke::new(1.0, p.text);
        state.corner_radius = CornerRadius::same(8);
        state.expansion = 0.0;
    }
    ctx.style_mut_of(theme, |s| {
        s.visuals = v;
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.menu_margin = Margin::same(6);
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
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(20.0));
    });
}

pub fn card<R>(ui: &mut Ui, p: &Pal, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(p.card)
        .corner_radius(12.0)
        .stroke(Stroke::new(1.0, p.stroke))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn section_title(ui: &mut Ui, p: &Pal, title: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(12.0).strong().color(p.text3));
    ui.add_space(2.0);
}

pub fn hairline(ui: &mut Ui, p: &Pal) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.sep));
}

pub fn primary_button(ui: &mut Ui, p: &Pal, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(p.on_accent))
            .fill(p.accent)
            .stroke(Stroke::NONE)
            .corner_radius(8.0)
            .min_size(vec2(0.0, 30.0)),
    )
}

pub fn button(ui: &mut Ui, p: &Pal, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(p.text))
            .fill(p.btn)
            .stroke(Stroke::new(1.0, p.stroke))
            .corner_radius(8.0)
            .min_size(vec2(0.0, 30.0)),
    )
}

pub fn ghost_button(ui: &mut Ui, p: &Pal, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(p.text2))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(8.0)
            .min_size(vec2(0.0, 28.0)),
    )
}

pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    Frame::new()
        .fill(bg)
        .corner_radius(9.0)
        .inner_margin(Margin { left: 8, right: 8, top: 2, bottom: 2 })
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(fg));
        })
        .response
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// A Win11-style switch; returns true when clicked.
pub fn switch(ui: &mut Ui, p: &Pal, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    let hovered = resp.hovered();
    let bg = if on {
        if hovered { p.accent.gamma_multiply(1.12) } else { p.accent }
    } else if hovered {
        p.btn_hover
    } else {
        p.btn
    };
    let radius = rect.height() / 2.0;
    ui.painter().rect_filled(rect, radius, bg);
    ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, p.stroke), StrokeKind::Inside);
    let kx = if on { rect.right() - rect.height() / 2.0 } else { rect.left() + rect.height() / 2.0 };
    let knob = pos2(kx, rect.center().y);
    ui.painter().circle_filled(knob, 8.0, if on { p.on_accent } else { p.text2 });
    resp.clicked()
}

/// A settings row with a title, optional description and a trailing control.
pub fn setting_row<R>(ui: &mut Ui, p: &Pal, title: &str, desc: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut result = None;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).color(p.text).size(13.5));
            if !desc.is_empty() {
                ui.label(RichText::new(desc).color(p.text3).size(11.5));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            result = Some(add(ui));
        });
    });
    result.expect("setting row closure runs")
}

/// A pill button used for segmented choices; returns true when clicked.
pub fn segment(ui: &mut Ui, p: &Pal, label: &str, selected: bool) -> bool {
    let fill = if selected { p.accent_tint } else { p.btn };
    let stroke = if selected { Stroke::new(1.0, p.accent) } else { Stroke::new(1.0, p.stroke) };
    let text = if selected { p.accent } else { p.text2 };
    ui.add(
        egui::Button::new(RichText::new(label).color(text).size(12.5))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(8.0)
            .min_size(vec2(64.0, 28.0)),
    )
    .clicked()
}

/// Draws a rounded background for a device row and returns its response.
pub fn device_card(ui: &mut Ui, p: &Pal, id: egui::Id, add: impl FnOnce(&mut Ui)) -> Response {
    let resp = Frame::new()
        .fill(p.card)
        .corner_radius(12.0)
        .stroke(Stroke::new(1.0, p.stroke))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        })
        .response;
    let _ = id;
    let rect = resp.rect;
    // Hover feedback is drawn faintly behind the next frame's content.
    if resp.hovered() {
        ui.painter().rect_stroke(rect, 12.0, Stroke::new(1.0, p.stroke), StrokeKind::Inside);
    }
    resp
}

pub fn badge_for_status<'a>(state: &'a str) -> (&'a str, bool) {
    match state {
        "online" => ("在线", true),
        "offline" => ("离线", false),
        "unreachable" => ("无法连接", false),
        s if s.starts_with("refused:") => ("对方拒绝", false),
        "checking" => ("检测中", false),
        _ => ("未知", false),
    }
}

pub fn style_label(ui: &mut Ui, text: &str, color: Color32, size: f32) {
    ui.label(RichText::new(text).color(color).size(size));
}

pub fn theme_style_name(style: ThemeStyle) -> &'static str {
    match style {
        ThemeStyle::Glow => "Glow",
        ThemeStyle::Aurora => "Aurora",
        ThemeStyle::Beam => "Beam",
    }
}

pub fn muted(ui: &mut Ui, p: &Pal, text: &str) {
    ui.label(RichText::new(text).color(p.text2).size(12.5));
}

pub fn mono(ui: &mut Ui, p: &Pal, text: &str) {
    ui.label(RichText::new(text).font(FontId::monospace(12.5)).color(p.text2));
}

pub fn heading(ui: &mut Ui, p: &Pal, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(20.0).strong().color(p.text));
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).size(12.5).color(p.text3));
    }
}

/// A left navigation item; returns true when clicked.
pub fn nav_item(ui: &mut Ui, p: &Pal, label: &str, selected: bool) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
    let fill = if selected {
        p.selected
    } else if resp.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    if selected {
        let bar = egui::Rect::from_min_size(rect.left_center() + vec2(0.0, -8.0), vec2(3.0, 16.0));
        ui.painter().rect_filled(bar, 1.5, p.accent);
    }
    let color = if selected { p.text } else { p.text2 };
    ui.painter().text(
        pos2(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        color,
    );
    resp.clicked()
}
