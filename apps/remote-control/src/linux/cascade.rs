//! 1-to-3 level hover-cascading Liquid Glass menus for the Linux viewer.
//!
//! Mirrors Windows `toolbar/cascade.rs` and macOS `mac/session_menu.rs` using
//! shared policy from `crate::viewer_menu`.

use std::time::{Duration, Instant};

use egui::{Align2, Color32, CornerRadius, FontId, Id, Order, Pos2, Rect, Sense, Shape, Stroke, Vec2};

use super::{
    ActionIcon, GlassRect, Palette, Popup, ToolbarOutput, error_banner, hsep,
    paint_action_icon, paint_chevron_right, single_line, slider_row,
};
use crate::{
    audio::config as audio,
    hotkeys::{Action as HotkeyAction, Hotkeys},
    i18n::tr,
    mac_keys,
    proto::{DPI_SCALE_STEPS, Msg, VDISP_KIND_PERSISTENT},
    quality::{self, BITRATES, FRAME_RATES, RESOLUTIONS, Res},
    view::actions as viewer_actions,
    viewer_menu::{
        self, HostOs, PC_SHORTCUTS, PrivacyState, VDISP_HZ_PRESETS, VDISP_RES_PRESETS, VdispSectionAction,
        VdispState,
    },
    window,
};

const MAX_DEPTH: usize = 3;
const CARD_RADIUS: f32 = 14.0;
const CARD_GAP: f32 = 6.0;
const BRIDGE_W: f32 = 8.0;
const HOVER_INTENT: Duration = Duration::from_millis(120);

#[derive(Clone, Debug)]
pub(super) enum CascadeAction {
    SetRes(Res),
    SetFps(u8),
    SetMbps(u16),
    ToggleSharp(bool),
    ToggleRelay(bool),
    SetRelayTcp(bool),
    SetAudioEnabled(bool),
    SetAudioLossless(bool),
    SetAudioChannels(u8),
    SelectMonitor(usize, String),
    DetachMonitor(String, String, bool),
    CloseVirtual(String),
    CreateVdisplay { width: u16, height: u16, hz: u16, follow: bool },
    OpenDisplayCreate,
    InstallDriver,
    ToggleRememberVdisplays,
    VirtualMain(bool),
    SetMonitorDpi(String, u16),
    ToggleRememberMonitorDpi,
    PullWindow(u64),
    OpenUnlock,
    SendSas,
    SendChord(&'static [u16]),
    ToggleGameMouse,
    ReleaseInput,
    OpenTerminal,
    TogglePrivacy,
    ToggleAutoPrivacy,
    ToggleLockOnDisconnect,
    SetPrivacyOverlay(bool),
    ToggleSwapCtrlCmd,
    ToggleInvertScroll,
    ToggleClipboardSync,
    ToggleLocalPassthrough,
    OpenGuide,
    Minimize,
    Disconnect,
}

#[derive(Clone, Copy)]
pub(super) enum SliderKind {
    Viewer,
    Host,
}

#[derive(Clone, Copy)]
pub(super) enum ErrorClear {
    Vdisplay,
    Privacy,
}

#[derive(Clone)]
pub(super) enum TrailingPill {
    Text { label: &'static str, action: Option<CascadeAction> },
    Icon { icon: ActionIcon, tooltip: &'static str, action: CascadeAction },
}

#[derive(Clone)]
pub(super) enum CascadeItem {
    Row {
        label: String,
        subtitle: Option<String>,
        hint: Option<String>,
        icon: Option<ActionIcon>,
        checked: bool,
        disabled: bool,
        action: CascadeAction,
    },
    DisplayRow {
        id: String,
        label: String,
        subtitle: String,
        checked: bool,
        disabled: bool,
        close_pill: Option<TrailingPill>,
        detach_pill: Option<TrailingPill>,
        action: CascadeAction,
    },
    Submenu {
        id: String,
        label: String,
        subtitle: Option<String>,
        icon: Option<ActionIcon>,
        disabled: bool,
        children: Vec<CascadeItem>,
    },
    Slider {
        kind: SliderKind,
        label: String,
        value: u8,
        amber_at_zero: bool,
        disabled: bool,
    },
    Section(String),
    Separator,
    Note { text: String, warn: bool },
    ErrorBanner { text: String, clear: ErrorClear },
}

impl CascadeItem {
    fn row(label: impl Into<String>, action: CascadeAction) -> Self {
        Self::Row {
            label: label.into(),
            subtitle: None,
            hint: None,
            icon: None,
            checked: false,
            disabled: false,
            action,
        }
    }

    fn check(label: impl Into<String>, checked: bool, action: CascadeAction) -> Self {
        Self::row(label, action).checked(checked)
    }

    fn submenu(id: impl Into<String>, label: impl Into<String>, children: Vec<Self>) -> Self {
        Self::Submenu {
            id: id.into(),
            label: label.into(),
            subtitle: None,
            icon: None,
            disabled: false,
            children,
        }
    }

    fn note(text: impl Into<String>) -> Self {
        Self::Note { text: text.into(), warn: false }
    }

    fn warn_note(text: impl Into<String>) -> Self {
        Self::Note { text: text.into(), warn: true }
    }

    fn sub(mut self, s: impl Into<Option<String>>) -> Self {
        let s = s.into();
        match &mut self {
            Self::Row { subtitle, .. } | Self::Submenu { subtitle, .. } => *subtitle = s,
            _ => {}
        }
        self
    }

    fn sub_str(self, s: &str) -> Self {
        self.sub(Some(s.to_owned()))
    }

    fn hint(mut self, h: impl Into<Option<String>>) -> Self {
        if let Self::Row { hint, .. } = &mut self {
            *hint = h.into();
        }
        self
    }

    fn icon(mut self, ic: ActionIcon) -> Self {
        match &mut self {
            Self::Row { icon, .. } | Self::Submenu { icon, .. } => *icon = Some(ic),
            _ => {}
        }
        self
    }

    fn checked(mut self, on: bool) -> Self {
        if let Self::Row { checked, .. } = &mut self {
            *checked = on;
        }
        self
    }

    fn disabled(mut self, off: bool) -> Self {
        match &mut self {
            Self::Row { disabled, .. } | Self::Submenu { disabled, .. } => *disabled = off,
            _ => {}
        }
        self
    }
}

#[derive(Default)]
pub(super) struct CascadeState {
    open_path: Vec<String>,
    pending: Option<(usize, Option<String>, Instant)>,
    card_rects: Vec<Rect>,
    bridge_rects: Vec<Rect>,
}

impl CascadeState {
    pub(super) fn reset(&mut self) {
        self.open_path.clear();
        self.pending = None;
        self.card_rects.clear();
        self.bridge_rects.clear();
    }

    pub(super) fn contains(&self, pos: Pos2, expand: f32) -> bool {
        self.card_rects.iter().any(|r| r.expand(expand).contains(pos))
            || self.bridge_rects.iter().any(|r| r.contains(pos))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        items: &[CascadeItem],
        pal: Palette,
        screen: Rect,
        anchor_x: f32,
        anchor_y: f32,
        alpha: f32,
        now: Instant,
        glass_rects: &mut Vec<GlassRect>,
    ) -> Option<CascadeAction> {
        let prev_cards = std::mem::take(&mut self.card_rects);
        let prev_bridges = std::mem::take(&mut self.bridge_rects);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let glass = window::ENABLE_LIQUID_GLASS;

        // Collect visible levels along open_path.
        let mut levels: Vec<&[CascadeItem]> = vec![items];
        let mut valid_len = 0usize;
        for id in &self.open_path {
            if levels.len() >= MAX_DEPTH {
                break;
            }
            let Some(children) = levels.last().and_then(|lvl| {
                lvl.iter().find_map(|it| match it {
                    CascadeItem::Submenu { id: sid, disabled: false, children, .. } if sid == id => {
                        Some(children.as_slice())
                    }
                    _ => None,
                })
            }) else {
                break;
            };
            levels.push(children);
            valid_len += 1;
        }
        self.open_path.truncate(valid_len);

        let mut triggered: Option<CascadeAction> = None;
        let mut hovered_target: Option<(usize, Option<String>)> = None;
        let mut clicked_sub: Option<(usize, String)> = None;
        let mut prev_open_row: Option<Rect> = None;

        for (depth, level_items) in levels.iter().enumerate() {
            let est_w = prev_cards.get(depth).map_or(236.0, Rect::width);
            let est_h = prev_cards.get(depth).map_or(160.0, Rect::height);
            let pos = if depth == 0 {
                let x = (anchor_x - est_w * 0.5).clamp(8.0, (screen.width() - est_w - 8.0).max(8.0));
                Pos2::new(x, anchor_y)
            } else {
                let parent_card = self.card_rects[depth - 1];
                let parent_row = prev_open_row.unwrap_or(parent_card);
                let right_x = parent_card.right() + CARD_GAP;
                let left_x = parent_card.left() - CARD_GAP - est_w;
                let x = if right_x + est_w <= screen.right() - 8.0 {
                    right_x
                } else if left_x >= screen.left() + 8.0 {
                    left_x
                } else {
                    (screen.right() - est_w - 8.0).max(8.0)
                };
                let y = (parent_row.top() - 6.0).clamp(
                    screen.top() + 8.0,
                    (screen.bottom() - est_h - 8.0).max(screen.top() + 8.0),
                );
                Pos2::new(x, y)
            };

            let avail_h = (screen.bottom() - pos.y - 20.0).max(60.0);
            let needs_scroll = est_content_h(level_items) > avail_h
                || prev_cards.get(depth).is_some_and(|r| r.height() - 12.0 > avail_h);
            let open_child = self.open_path.get(depth).map(String::as_str);
            let mut open_row_rect: Option<Rect> = None;

            let resp = egui::Area::new(Id::new(("rc_cascade", depth)))
                .order(Order::Tooltip)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    ui.multiply_opacity(alpha);
                    let frame = egui::Frame::NONE
                        .fill(if glass { Color32::TRANSPARENT } else { pal.pop_bg })
                        .corner_radius(CornerRadius::same(CARD_RADIUS as u8))
                        .stroke(if glass { Stroke::NONE } else { Stroke::new(1.0, pal.capsule_border) })
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::symmetric(5, 6));
                    frame.show(ui, |ui| {
                        let w = card_width(ui, level_items);
                        ui.set_width(w);
                        ui.visuals_mut().override_text_color = Some(pal.text);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let mut draw = |ui: &mut egui::Ui| {
                            render_level(
                                ui,
                                depth,
                                level_items,
                                open_child,
                                pal,
                                glass,
                                &mut triggered,
                                &mut hovered_target,
                                &mut clicked_sub,
                                &mut open_row_rect,
                            );
                        };
                        if needs_scroll {
                            egui::ScrollArea::vertical()
                                .id_salt(("rc_casc_scroll", depth))
                                .max_height(avail_h)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.set_width(w);
                                    draw(ui);
                                });
                        } else {
                            draw(ui);
                        }
                    });
                });

            let rect = resp.response.rect;
            self.card_rects.push(rect);
            if glass {
                glass_rects.push(GlassRect { rect, corner_radius: CARD_RADIUS, alpha });
            }
            if depth > 0 {
                let pcard = self.card_rects[depth - 1];
                let prow = prev_open_row.unwrap_or(pcard);
                let (bx0, bx1) = if rect.left() >= pcard.right() {
                    (pcard.right() - 1.0, (pcard.right() + BRIDGE_W).max(rect.left() + 1.0))
                } else {
                    ((pcard.left() - BRIDGE_W).min(rect.right() - 1.0), pcard.left() + 1.0)
                };
                self.bridge_rects.push(Rect::from_min_max(
                    Pos2::new(bx0, prow.top().min(rect.top())),
                    Pos2::new(bx1, prow.bottom().max(rect.bottom())),
                ));
            }
            prev_open_row = open_row_rect
                .map(|r| r.intersect(rect))
                .filter(|r| r.height() > 1.0);
        }

        // Apply immediate submenu click or 120ms hover-intent.
        if let Some((depth, id)) = clicked_sub {
            self.open_path.truncate(depth);
            self.open_path.push(id);
            self.pending = None;
            ctx.request_repaint();
        } else {
            let in_deeper_or_bridge = |d: usize| {
                pointer.is_some_and(|p| {
                    self.card_rects.iter().skip(d + 1).any(|r| r.contains(p))
                        || prev_bridges.get(d).is_some_and(|b| b.contains(p))
                        || self.bridge_rects.get(d).is_some_and(|b| b.contains(p))
                })
            };
            if let Some((depth, target)) = hovered_target {
                let current = self.open_path.get(depth).cloned();
                if current == target || (target.is_none() && in_deeper_or_bridge(depth)) {
                    self.pending = None;
                } else {
                    let since = match &self.pending {
                        Some((d, t, s)) if *d == depth && *t == target => *s,
                        _ => {
                            self.pending = Some((depth, target.clone(), now));
                            now
                        }
                    };
                    if let Some(rem) = HOVER_INTENT.checked_sub(now.saturating_duration_since(since)) {
                        ctx.request_repaint_after(rem);
                    } else {
                        self.open_path.truncate(depth);
                        if let Some(id) = target {
                            self.open_path.push(id);
                        }
                        self.pending = None;
                        ctx.request_repaint();
                    }
                }
            } else {
                self.pending = None;
            }
        }

        triggered
    }
}

fn est_content_h(items: &[CascadeItem]) -> f32 {
    items
        .iter()
        .map(|it| match it {
            CascadeItem::Separator => 11.0,
            CascadeItem::Section(_) | CascadeItem::Note { .. } => 23.0,
            CascadeItem::ErrorBanner { .. } => 44.0,
            CascadeItem::Slider { .. } => 31.0,
            CascadeItem::DisplayRow { .. } => 43.0,
            CascadeItem::Row { subtitle, .. } | CascadeItem::Submenu { subtitle, .. } => {
                if subtitle.is_some() { 43.0 } else { 30.0 }
            }
        })
        .sum()
}

fn text_width(p: &egui::Painter, text: &str, font: &FontId) -> f32 {
    p.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x
}

fn card_width(ui: &egui::Ui, items: &[CascadeItem]) -> f32 {
    let p = ui.painter();
    let f_reg = FontId::proportional(12.5);
    let f_sub = FontId::proportional(11.0);
    let mut w = 176.0f32;
    for it in items {
        let rw = match it {
            CascadeItem::Row { label, subtitle, hint, .. } => {
                let lw = text_width(p, label, &f_reg);
                let sw = subtitle.as_deref().map_or(0.0, |s| text_width(p, s, &f_sub));
                let hw = hint.as_deref().map_or(0.0, |h| text_width(p, h, &f_sub) + 14.0);
                44.0 + lw.max(sw) + hw + 14.0
            }
            CascadeItem::DisplayRow { label, subtitle, close_pill, detach_pill, .. } => {
                let lw = text_width(p, label, &f_reg);
                let sw = text_width(p, subtitle, &f_sub);
                let tw = [close_pill.as_ref(), detach_pill.as_ref()]
                    .into_iter()
                    .flatten()
                    .map(|tp| trailing_pill_width(p, tp) + 5.0)
                    .sum::<f32>();
                34.0 + lw.max(sw) + tw + 16.0
            }
            CascadeItem::Submenu { label, subtitle, .. } => {
                let lw = text_width(p, label, &f_reg);
                let sw = subtitle.as_deref().map_or(0.0, |s| text_width(p, s, &f_sub));
                44.0 + lw.max(sw) + 22.0
            }
            CascadeItem::Slider { .. } => 264.0,
            CascadeItem::Section(s) | CascadeItem::Note { text: s, .. } => 20.0 + text_width(p, s, &f_sub),
            CascadeItem::ErrorBanner { text, .. } => 48.0 + text_width(p, text, &f_sub),
            CascadeItem::Separator => 0.0,
        };
        w = w.max(rw);
    }
    w.clamp(176.0, 336.0)
}

#[allow(clippy::too_many_arguments)]
fn paint_row_shell(
    p: &egui::Painter,
    rect: Rect,
    disabled: bool,
    danger: bool,
    bg_open: bool,
    bg_down: bool,
    bg_hover: bool,
    checked: bool,
    icon: Option<ActionIcon>,
    has_check: bool,
    pal: Palette,
    on_glass: bool,
) -> Color32 {
    if !disabled {
        let fill = if bg_open {
            Some(pal.open_for(on_glass))
        } else if bg_down {
            Some(pal.down_for(on_glass))
        } else if bg_hover {
            Some(pal.hover_for(on_glass))
        } else {
            None
        };
        if let Some(fill) = fill {
            let pill_r = CornerRadius::same((rect.height().min(rect.width()) * 0.5).round() as u8);
            p.rect_filled(rect, pill_r, fill);
        }
    }
    let fg = if disabled {
        pal.text3
    } else if danger {
        pal.red_fg
    } else {
        pal.text
    };
    if checked {
        paint_check(p, Pos2::new(rect.left() + 14.0, rect.center().y), fg);
    }
    if let Some(ic) = icon {
        let ix = rect.left() + 14.0 + if has_check { 16.0 } else { 0.0 };
        let ic_col = if disabled {
            pal.text3
        } else if danger {
            pal.red_fg
        } else {
            pal.text2
        };
        paint_action_icon(p, Pos2::new(ix, rect.center().y), ic, ic_col);
    }
    fg
}

#[allow(clippy::too_many_arguments)]
fn render_level(
    ui: &mut egui::Ui,
    depth: usize,
    items: &[CascadeItem],
    open_child: Option<&str>,
    pal: Palette,
    on_glass: bool,
    triggered: &mut Option<CascadeAction>,
    hovered_target: &mut Option<(usize, Option<String>)>,
    clicked_sub: &mut Option<(usize, String)>,
    open_row_rect: &mut Option<Rect>,
) {
    let has_check = items.iter().any(|it| matches!(it, CascadeItem::Row { checked: true, .. } | CascadeItem::DisplayRow { .. }));
    let has_icon = items.iter().any(|it| matches!(
        it,
        CascadeItem::Row { icon: Some(_), .. } | CascadeItem::Submenu { icon: Some(_), .. }
    ));
    let left_pad = 8.0 + if has_check { 16.0 } else { 0.0 } + if has_icon { 20.0 } else { 0.0 };

    for (idx, item) in items.iter().enumerate() {
        match item {
            CascadeItem::Separator => {
                ui.add_space(4.0);
                hsep(ui, pal.sep_for(on_glass));
                ui.add_space(4.0);
            }
            CascadeItem::Section(s) => {
                ui.add_space(2.0);
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
                ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, s, FontId::proportional(11.0), pal.text3);
            }
            CascadeItem::Note { text, warn } => {
                let col = if *warn { pal.amber_fg } else { pal.text3 };
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
                let g = single_line(ui.painter(), text, FontId::proportional(11.0), col, (r.width() - 16.0).max(20.0));
                ui.painter().galley(Pos2::new(r.left() + 8.0, r.center().y - g.size().y * 0.5), g, col);
            }
            CascadeItem::ErrorBanner { text, clear } => {
                let clear = *clear;
                error_banner(ui, text, pal, on_glass, || match clear {
                    ErrorClear::Vdisplay => window::clear_vdisplay_error(),
                    ErrorClear::Privacy => window::clear_privacy_error(),
                });
                ui.add_space(4.0);
            }
            CascadeItem::Slider { kind, label, value, amber_at_zero, disabled } => {
                let mut v = *value;
                let id = Id::new(("rc_casc_slider", depth, idx));
                let lw = if crate::i18n::is_en() { 84.0 } else { 66.0 };
                ui.add_enabled_ui(!disabled, |ui| {
                    let (chg, done) = slider_row(ui, id, lw, label, &mut v, *amber_at_zero, pal, on_glass);
                    match kind {
                        SliderKind::Viewer => {
                            if chg { audio::set_volume_live(v); }
                            if done { audio::commit_volume(); }
                        }
                        SliderKind::Host => {
                            if chg { audio::set_host_volume_live(v); }
                            if done { audio::commit_host_volume(); }
                        }
                    }
                });
            }
            CascadeItem::Row { label, subtitle, hint, icon, checked, disabled, action } => {
                let h = if subtitle.is_some() { 42.0 } else { 29.0 };
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), h),
                    if *disabled { Sense::hover() } else { Sense::click() },
                );
                if resp.hovered() {
                    *hovered_target = Some((depth, None));
                }
                let p = ui.painter();
                let fg = paint_row_shell(
                    p, rect, *disabled, matches!(action, CascadeAction::Disconnect), false, resp.is_pointer_button_down_on(), resp.hovered(),
                    *checked, *icon, has_check, pal, on_glass,
                );
                let mut right_x = rect.right() - 8.0;
                if let Some(ht) = hint {
                    let hf = FontId::proportional(11.0);
                    let hw = text_width(p, ht, &hf);
                    p.text(Pos2::new(right_x, rect.center().y), Align2::RIGHT_CENTER, ht, hf, pal.text3);
                    right_x -= hw + 8.0;
                }
                paint_label_sub(p, rect, rect.left() + left_pad, right_x, label, subtitle.as_deref(), fg, pal.text3);
                if !disabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *triggered = Some(action.clone());
                }
            }
            CascadeItem::Submenu { id, label, subtitle, icon, disabled, .. } => {
                let h = if subtitle.is_some() { 42.0 } else { 29.0 };
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), h),
                    if *disabled { Sense::hover() } else { Sense::click() },
                );
                let is_open = open_child == Some(id.as_str());
                if is_open {
                    *open_row_rect = Some(rect);
                }
                if resp.hovered() {
                    *hovered_target = Some((depth, (!disabled).then(|| id.clone())));
                }
                let p = ui.painter();
                let fg = paint_row_shell(
                    p, rect, *disabled, false, is_open, false, resp.hovered(),
                    false, *icon, has_check, pal, on_glass,
                );
                paint_chevron_right(p, Pos2::new(rect.right() - 10.0, rect.center().y), pal.text3);
                paint_label_sub(p, rect, rect.left() + left_pad, rect.right() - 20.0, label, subtitle.as_deref(), fg, pal.text3);
                if !disabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *clicked_sub = Some((depth, id.clone()));
                }
            }
            CascadeItem::DisplayRow { id, label, subtitle, checked, disabled, close_pill, detach_pill, action } => {
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::hover());
                let mut right_x = row_rect.right() - 6.0;
                let mut pills: [Option<(u8, Rect, &TrailingPill)>; 2] = [None, None];
                for (out_slot, (slot, pill)) in pills
                    .iter_mut()
                    .zip([(1u8, close_pill.as_ref()), (0u8, detach_pill.as_ref())])
                {
                    if let Some(pill) = pill {
                        let w = trailing_pill_width(ui.painter(), pill);
                        let r = Rect::from_min_size(Pos2::new(right_x - w, row_rect.center().y - 11.0), Vec2::new(w, 22.0));
                        right_x = r.left() - 5.0;
                        *out_slot = Some((slot, r, pill));
                    }
                }
                let main_rect = Rect::from_min_max(row_rect.left_top(), Pos2::new(right_x.max(row_rect.left() + 40.0), row_rect.bottom()));
                let resp = ui.interact(main_rect, Id::new(("rc_casc_disp", depth, id)), if *disabled { Sense::hover() } else { Sense::click() });
                if resp.hovered() {
                    *hovered_target = Some((depth, None));
                }
                let p = ui.painter();
                let fg = paint_row_shell(
                    p, row_rect, *disabled, false, false, resp.is_pointer_button_down_on(), resp.hovered(),
                    *checked, None, false, pal, on_glass,
                );
                paint_label_sub(p, row_rect, row_rect.left() + 26.0, right_x, label, Some(subtitle.as_str()), fg, pal.text3);
                if !disabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *triggered = Some(action.clone());
                }
                for (slot, r, pill) in pills.into_iter().flatten() {
                    if let Some(act) = draw_trailing_pill(ui, Id::new(("rc_casc_tp", depth, id, slot)), r, pill, pal, on_glass) {
                        *triggered = Some(act);
                    }
                }
            }
        }
    }
}

fn trailing_pill_width(p: &egui::Painter, pill: &TrailingPill) -> f32 {
    match pill {
        TrailingPill::Text { label, .. } => text_width(p, label, &FontId::proportional(10.5)) + 14.0,
        TrailingPill::Icon { .. } => 24.0,
    }
}

fn draw_trailing_pill(
    ui: &mut egui::Ui,
    id: Id,
    rect: Rect,
    pill: &TrailingPill,
    pal: Palette,
    on_glass: bool,
) -> Option<CascadeAction> {
    match pill {
        TrailingPill::Text { label, action } => {
            let interactive = action.is_some();
            let resp = ui.interact(rect, id, if interactive { Sense::click() } else { Sense::hover() });
            let (bg, fg) = if !interactive {
                (pal.chip_bg_for(on_glass), pal.text3)
            } else if resp.is_pointer_button_down_on() {
                (pal.disc_down, Color32::WHITE)
            } else if resp.hovered() {
                (pal.disc_hover, Color32::WHITE)
            } else {
                (pal.disc_bg_for(on_glass), pal.red_fg)
            };
            ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, *label, FontId::proportional(10.5), fg);
            if interactive && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                action.clone()
            } else {
                None
            }
        }
        TrailingPill::Icon { icon, tooltip, action } => {
            let resp = ui.interact(rect, id, Sense::click()).on_hover_text(*tooltip);
            let bg = if resp.is_pointer_button_down_on() {
                pal.down_for(on_glass)
            } else if resp.hovered() {
                pal.chip_hover_for(on_glass)
            } else {
                pal.chip_bg_for(on_glass)
            };
            let icon_r = CornerRadius::same((rect.height().min(rect.width()) * 0.5).round() as u8);
            ui.painter().rect_filled(rect, icon_r, bg);
            paint_action_icon(ui.painter(), rect.center(), *icon, if resp.hovered() { pal.text } else { pal.text2 });
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked().then(|| action.clone())
        }
    }
}

fn paint_label_sub(
    p: &egui::Painter,
    rect: Rect,
    x: f32,
    right_x: f32,
    label: &str,
    sub: Option<&str>,
    fg: Color32,
    sub_fg: Color32,
) {
    let max_w = (right_x - x - 4.0).max(20.0);
    let lg = single_line(p, label, FontId::proportional(12.5), fg, max_w);
    if let Some(s) = sub.filter(|s| !s.is_empty()) {
        let sg = single_line(p, s, FontId::proportional(11.0), sub_fg, max_w);
        let total_h = lg.size().y + 1.0 + sg.size().y;
        let top = rect.center().y - total_h * 0.5;
        p.galley(Pos2::new(x, top), lg, fg);
        p.galley(Pos2::new(x, top + total_h - sg.size().y), sg, sub_fg);
    } else {
        p.galley(Pos2::new(x, rect.center().y - lg.size().y * 0.5), lg, fg);
    }
}

fn paint_check(p: &egui::Painter, c: Pos2, color: Color32) {
    p.add(Shape::line(
        vec![
            Pos2::new(c.x - 4.0, c.y + 0.5),
            Pos2::new(c.x - 1.2, c.y + 3.5),
            Pos2::new(c.x + 4.2, c.y - 3.0),
        ],
        Stroke::new(1.6, color),
    ));
}

pub(super) fn build_menu(
    pop: Popup,
    closing_vdisp: &std::collections::HashSet<String>,
    hotkeys: &Hotkeys,
) -> Vec<CascadeItem> {
    match pop {
        Popup::Picture => build_picture_menu(),
        Popup::Audio => build_audio_menu(),
        Popup::Display => build_display_menu(closing_vdisp),
        Popup::More => build_more_menu(hotkeys),
        _ => Vec::new(),
    }
}

fn build_picture_menu() -> Vec<CascadeItem> {
    let q = quality::choice();
    let auto = tr("自动", "Auto");
    let streaming = quality::streaming();

    let res_children = RESOLUTIONS.iter().map(|&r| CascadeItem::check(r.label(), q.res == r, CascadeAction::SetRes(r))).collect();
    let fps_children = FRAME_RATES.iter().map(|&v| {
        CascadeItem::check(if v == 0 { auto.into() } else { format!("{v} fps") }, q.fps == v, CascadeAction::SetFps(v))
    }).collect();
    let mbps_children = BITRATES.iter().map(|&v| {
        CascadeItem::check(if v == 0 { auto.into() } else { format!("{v} Mbps") }, q.mbps == v, CascadeAction::SetMbps(v))
    }).collect();

    let mut items = vec![
        CascadeItem::submenu("pic_res", tr("分辨率", "Resolution"), res_children)
            .sub(streaming.map(|((w, h), _)| format!("{w}×{h}"))),
        CascadeItem::submenu("pic_fps", tr("帧率", "Frame Rate"), fps_children)
            .sub(streaming.map(|(_, s)| format!("{} fps", s.fps))),
        CascadeItem::submenu("pic_mbps", tr("码率上限", "Max Bitrate"), mbps_children)
            .sub(streaming.map(|(_, s)| viewer_menu::fmt_mbps(s.max_kbps))),
    ];
    let can444 = matches!(streaming, Some((_, s)) if s.can444);
    let line_offered = quality::line_offered();
    if can444 || line_offered {
        items.push(CascadeItem::Separator);
    }
    if can444 {
        items.push(CascadeItem::check(tr("文字清晰 (4:4:4)", "Sharp Text (4:4:4)"), q.sharp, CascadeAction::ToggleSharp(!q.sharp)));
    }
    if line_offered {
        items.push(CascadeItem::submenu("pic_relay", tr("中转线路", "Route"), vec![
            CascadeItem::check(tr("只走中转", "Relay Only"), q.relay_only, CascadeAction::ToggleRelay(!q.relay_only)),
            CascadeItem::Separator,
            CascadeItem::Section(tr("中转模式", "Relay Mode").into()),
            CascadeItem::check(tr("智能", "Auto"), !q.relay_tcp, CascadeAction::SetRelayTcp(false)),
            CascadeItem::check(tr("强制 TCP", "Force TCP"), q.relay_tcp, CascadeAction::SetRelayTcp(true)),
        ]).sub_str(q.route_label()));
    }
    items.push(CascadeItem::Separator);
    items.push(CascadeItem::note(viewer_menu::picture_footer(streaming)));
    items
}

fn build_audio_menu() -> Vec<CascadeItem> {
    let a = audio::choice();
    let input = window::input();
    vec![
        CascadeItem::check(tr("声音传回本机", "Play Remote Audio"), a.enabled, CascadeAction::SetAudioEnabled(!a.enabled)),
        CascadeItem::Separator,
        CascadeItem::submenu("snd_q", tr("音质", "Audio Quality"), vec![
            CascadeItem::check(tr("标准", "Standard"), !a.lossless, CascadeAction::SetAudioLossless(false)),
            CascadeItem::check(tr("无损", "Lossless"), a.lossless, CascadeAction::SetAudioLossless(true)),
        ]).sub_str(if a.lossless { tr("无损", "Lossless") } else { tr("标准", "Standard") }),
        CascadeItem::submenu("snd_ch", tr("声道", "Channels"), vec![
            CascadeItem::check(tr("立体声", "Stereo"), a.channels != 1, CascadeAction::SetAudioChannels(2)),
            CascadeItem::check(tr("单声道", "Mono"), a.channels == 1, CascadeAction::SetAudioChannels(1)),
        ]).sub_str(if a.channels == 1 { tr("单声道", "Mono") } else { tr("立体声", "Stereo") }),
        CascadeItem::Separator,
        CascadeItem::Slider {
            kind: SliderKind::Viewer,
            label: tr("传回音量", "Playback Volume").into(),
            value: audio::display_volume(),
            amber_at_zero: false,
            disabled: false,
        },
        CascadeItem::Slider {
            kind: SliderKind::Host,
            label: tr("对方扬声器", "Host Speakers").into(),
            value: audio::display_host_volume(),
            amber_at_zero: true,
            disabled: !input,
        },
        CascadeItem::Separator,
        CascadeItem::note(viewer_menu::sound_footer(a, audio::active_rate_hz(), audio::host_muted())),
    ]
}

fn build_display_menu(closing_vdisp: &std::collections::HashSet<String>) -> Vec<CascadeItem> {
    let host = HostOs::current();
    let detached = window::detached();
    let input = window::input();
    let (cur, list) = window::monitors_list();
    let (vdriver_status, vdriver_error) = window::vdriver_status();
    let pref = quality::current().display_pref();

    let mut items = Vec::new();
    if let Some(err) = window::vdisplay_error() {
        items.push(CascadeItem::ErrorBanner { text: err, clear: ErrorClear::Vdisplay });
    }

    if list.is_empty() {
        items.push(CascadeItem::note(tr("暂无显示器", "No Displays Available")));
    } else {
        items.push(CascadeItem::Section(tr("显示器", "Displays").into()));
        let detached_ids = crate::view::detached_displays();
        let remaining = viewer_menu::remaining_display_count(&list, &detached_ids);
        let popouts = !detached && remaining > 1 && crate::view::can_detach_display();
        let (opening, failed) = if !detached {
            let mut op = window::opening_ids();
            op.extend(crate::view::pending_popouts());
            (op, window::failed_ids())
        } else {
            Default::default()
        };
        let privacy_screen = window::privacy_screen();
        let privacy_physical = window::privacy_physical();
        let pending_privacy = window::pending_privacy();
        let private = (privacy_screen && privacy_physical) || pending_privacy == Some(true);

        let bar = window::monitor_bar(&list, cur, detached);
        for (i, (m, chip)) in list.iter().zip(bar.chips).enumerate() {
            let active = chip.active;
            let title = chip.label;
            let mut spec = format!("{}×{} · {} Hz", m.width, m.height, m.hz);
            if m.dpi_percent > 0 {
                spec.push_str(&format!(" · {}%", m.dpi_percent));
            }
            let is_opening = opening.contains(&m.id);
            let separate = viewer_menu::is_display_detached(&detached_ids, m) || is_opening;
            if separate {
                spec.push_str(" · ");
                spec.push_str(if is_opening { tr("正在打开…", "Opening…") } else { tr("已在独立窗口打开", "In separate window") });
            }
            let did_fail = !separate && failed.contains(&m.id);
            let can_popout = popouts && pending_privacy != Some(false) && !m.id.is_empty()
                && !separate && !did_fail && (!private || crate::view::private_target(m, active));

            let detach_pill = if can_popout {
                Some(TrailingPill::Icon {
                    icon: ActionIcon::Popout,
                    tooltip: tr("在新窗口中打开此屏幕", "Open this display in a new window"),
                    action: CascadeAction::DetachMonitor(m.id.clone(), title.clone(), private),
                })
            } else if did_fail {
                Some(TrailingPill::Text { label: tr("没能打开", "Could not open"), action: None })
            } else {
                None
            };

            let close_pill = (!detached && !separate && m.is_virtual && m.kind != VDISP_KIND_PERSISTENT && input && !m.id.is_empty()).then(|| {
                let closing = !m.protected && closing_vdisp.contains(&m.id);
                let label = if m.protected { tr("保护中", "Protected") } else if closing { tr("关闭中", "Closing") } else { tr("关闭", "Close") };
                TrailingPill::Text {
                    label,
                    action: (!m.protected && !closing).then(|| CascadeAction::CloseVirtual(m.id.clone())),
                }
            });

            items.push(CascadeItem::DisplayRow {
                id: format!("disp_{i}_{}", m.id),
                label: title,
                subtitle: spec,
                checked: active,
                disabled: detached || separate || chip.locked_by_privacy,
                close_pill,
                detach_pill,
                action: CascadeAction::SelectMonitor(i, chip.display_id),
            });
        }
    }

    let (vdisp_action, restore) = viewer_menu::vdisp_section_policy(VdispState {
        host,
        detached,
        input,
        driver: vdriver_status,
        displays: &list,
        memory_supported: window::vdisplay_memory_supported(),
        remember: pref.remember_vdisplays,
        saved_count: pref.remembered_vdisplays.len(),
    });
    match vdisp_action {
        VdispSectionAction::Create { at_limit, enabled } => {
            items.push(CascadeItem::Separator);
            let follow = quality::follow_vdisplay_spec();
            let mut children = vec![
                CascadeItem::row(
                    tr("跟随本机屏幕", "Match This Display"),
                    CascadeAction::CreateVdisplay { width: follow.width, height: follow.height, hz: follow.hz, follow: true },
                )
                .sub(Some(format!("{}×{} · {} Hz", follow.width, follow.height, follow.hz)))
                .disabled(!enabled),
                CascadeItem::Separator,
            ];
            for &(w, h) in VDISP_RES_PRESETS {
                let hz_children = VDISP_HZ_PRESETS
                    .iter()
                    .map(|&hz| {
                        CascadeItem::row(format!("{hz} Hz"), CascadeAction::CreateVdisplay { width: w, height: h, hz, follow: false })
                            .disabled(!enabled)
                    })
                    .collect();
                children.push(
                    CascadeItem::submenu(format!("vdisp_res_{w}x{h}"), format!("{w}×{h}"), hz_children)
                        .disabled(!enabled),
                );
            }
            children.push(CascadeItem::Separator);
            children.push(CascadeItem::row(tr("自定义…", "Custom…"), CascadeAction::OpenDisplayCreate).disabled(!enabled));
            items.push(
                CascadeItem::submenu("vdisp_create", tr("新建虚拟显示器", "Create Virtual Display"), children)
                    .sub(at_limit.then(|| tr("已达上限", "Limit reached").into()))
                    .disabled(!enabled),
            );
        }
        VdispSectionAction::Installing => {
            items.push(CascadeItem::Separator);
            items.push(CascadeItem::warn_note(tr("正在安装虚拟屏驱动…", "Installing virtual display driver…")));
        }
        VdispSectionAction::InstallDriver { retry, enabled } => {
            items.push(CascadeItem::Separator);
            items.push(
                CascadeItem::row(
                    if retry { tr("重试安装", "Retry Install") } else { tr("安装虚拟屏驱动", "Install Virtual Display Driver") },
                    CascadeAction::InstallDriver,
                )
                .sub((!vdriver_error.is_empty()).then_some(vdriver_error))
                .disabled(!enabled),
            );
        }
        VdispSectionAction::Unavailable(msg) => {
            items.push(CascadeItem::Separator);
            items.push(CascadeItem::warn_note(msg));
        }
        VdispSectionAction::Hidden => {}
    }
    for c in viewer_menu::vdisp_role_choices(&list, input, detached) {
        items.push(CascadeItem::check(c.label, c.checked, CascadeAction::VirtualMain(c.main)).sub_str(c.subtitle).disabled(c.checked));
    }
    if restore.visible {
        items.push(
            CascadeItem::check(tr("连接此电脑时恢复虚拟屏", "Restore virtual displays"), restore.checked, CascadeAction::ToggleRememberVdisplays)
                .sub(restore.subtitle)
                .disabled(restore.disabled),
        );
    }

    let mut extras = Vec::new();
    if host == HostOs::Windows && input {
        if let Some(mon) = list.get(cur) && !mon.id.is_empty() {
            let active_dpi = window::active_monitor_dpi(&mon.id, &pref);
            let steps: Vec<u16> = DPI_SCALE_STEPS.iter().copied().filter(|&v| window::supports_dpi(mon, v)).collect();
            if !steps.is_empty() || active_dpi != 0 || pref.remember_monitor_dpi {
                let mut dpi_children = vec![CascadeItem::check(tr("还原", "Restore"), active_dpi == 0, CascadeAction::SetMonitorDpi(mon.id.clone(), 0))];
                dpi_children.extend(steps.into_iter().map(|d| CascadeItem::check(format!("{d}%"), active_dpi == d, CascadeAction::SetMonitorDpi(mon.id.clone(), d))));
                dpi_children.push(CascadeItem::Separator);
                dpi_children.push(CascadeItem::check(tr("记住缩放", "Remember Scale"), pref.remember_monitor_dpi, CascadeAction::ToggleRememberMonitorDpi));
                extras.push(
                    CascadeItem::submenu("disp_dpi", tr("显示器缩放", "Display Scale"), dpi_children).sub(
                        match (active_dpi, pref.remember_monitor_dpi) {
                            (0, false) => None,
                            (0, true) => Some(tr("已记住", "Remembered").into()),
                            (d, false) => Some(format!("{d}%")),
                            (d, true) => Some(format!("{d}% · {}", tr("已记住", "Remembered"))),
                        },
                    ),
                );
            }
        }
    }

    if !detached && input && list.len() > 1 {
        let mut pullable: Vec<CascadeItem> = window::remote_windows()
            .into_iter()
            .filter(|w| {
                let m = usize::from(w.monitor);
                m != cur && m < list.len() && !w.title.is_empty()
            })
            .take(6)
            .map(|w| {
                let src = viewer_menu::monitor_label(&list, usize::from(w.monitor));
                CascadeItem::row(w.title, CascadeAction::PullWindow(w.hwnd))
                    .sub(Some(if w.app_name.is_empty() { src } else { format!("{} · {src}", w.app_name) }))
            })
            .collect();
        if pullable.is_empty() {
            pullable.push(CascadeItem::note(tr("暂无可移动的窗口", "No windows to move")));
        }
        extras.push(CascadeItem::submenu("disp_pull", tr("拉窗口到当前屏", "Pull Window Here"), pullable).icon(ActionIcon::PullWindow));
    }
    if !extras.is_empty() {
        items.push(CascadeItem::Separator);
        items.extend(extras);
    }
    items.push(CascadeItem::Separator);
    items.push(CascadeItem::note(tr("Ctrl+Alt+Shift+→ 切到下一块", "Ctrl+Alt+Shift+→ Next display")));
    items
}

fn build_more_menu(keys: &Hotkeys) -> Vec<CascadeItem> {
    let host = HostOs::current();
    let input = window::input();
    let detached = window::detached();
    let q = quality::current();
    let hk = |a: HotkeyAction| keys.get(a).map(|h| h.label());

    let mut items = Vec::new();
    if let Some(err) = window::privacy_error() {
        items.push(CascadeItem::ErrorBanner { text: err, clear: ErrorClear::Privacy });
    }

    if input && !detached && window::remote_can_unlock() {
        items.push(
            CascadeItem::row(tr("解锁屏幕", "Unlock screen"), CascadeAction::OpenUnlock)
                .hint(Some(tr("输入密码", "Password").into()))
                .icon(ActionIcon::Privacy),
        );
        items.push(CascadeItem::Separator);
    }

    if host == HostOs::Mac {
        let swap = q.effective_swap_ctrl_cmd();
        let mac_children = mac_keys::SHORTCUTS
            .iter()
            .map(|k| CascadeItem::row(k.label(), CascadeAction::SendChord(k.scans)).hint(Some(k.pc_hint(swap).into_owned())).disabled(!input))
            .collect();
        items.push(
            CascadeItem::submenu("more_mac_keys", tr("发送快捷键", "Send Shortcuts"), mac_children)
                .icon(ActionIcon::SendSas)
                .disabled(!input),
        );
        let fq = mac_keys::SHORTCUTS.iter().find(|s| s.pc == mac_keys::FORCE_QUIT_PC);
        items.push(
            CascadeItem::row(tr("强制退出应用", "Force Quit"), CascadeAction::SendChord(fq.map_or(&[], |s| s.scans)))
                .hint(fq.map(|s| s.pc_hint(swap).into_owned()))
                .icon(ActionIcon::ForceQuit)
                .disabled(!input),
        );
    } else {
        items.push(
            CascadeItem::row(tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"), CascadeAction::SendSas)
                .hint(hk(HotkeyAction::Sas))
                .icon(ActionIcon::SendSas)
                .disabled(!input),
        );
        let pc_children = PC_SHORTCUTS
            .iter()
            .map(|sc| CascadeItem::row(tr(sc.zh, sc.en), CascadeAction::SendChord(sc.scans)).hint(Some(sc.keys.into())).disabled(!input))
            .collect();
        items.push(
            CascadeItem::submenu("more_pc_keys", tr("发送快捷键", "Send Shortcuts"), pc_children)
                .icon(ActionIcon::SendSas)
                .disabled(!input),
        );
    }

    if input {
        items.push(
            CascadeItem::check(tr("游戏鼠标", "Game Mouse"), window::game_mouse::active(), CascadeAction::ToggleGameMouse)
                .hint(hk(HotkeyAction::GameMouse))
                .icon(ActionIcon::GameMouse),
        );
        items.push(
            CascadeItem::row(
                if window::captured() { tr("释放键鼠", "Release input") } else { tr("恢复键鼠控制", "Resume input") },
                CascadeAction::ReleaseInput,
            )
            .hint(hk(HotkeyAction::Release))
            .icon(ActionIcon::Release),
        );
    }

    items.push(
        CascadeItem::row(tr("打开远程终端", "Open Remote Terminal"), CascadeAction::OpenTerminal)
            .hint(Some(match host { HostOs::Mac => "zsh", HostOs::Linux => "sh", HostOs::Windows => "PowerShell" }.into()))
            .icon(ActionIcon::Terminal)
            .disabled(!input),
    );

    let on = window::privacy_screen();
    let allowed = window::privacy_allowed();
    let pending = window::pending_privacy();
    let pv = viewer_menu::privacy_policy(PrivacyState {
        host,
        detached,
        input,
        allowed,
        on,
        pending,
        privacy_physical: window::privacy_physical(),
        overlay_pref: q.privacy_overlay(),
    });
    if pv.visible {
        items.push(CascadeItem::Separator);
        let priv_note = if !input {
            tr("只读会话不能更改隐私屏", "Read-only session cannot change privacy screen")
        } else if !allowed {
            tr("仅免确认设备（我的设备）可用", "Only available for trusted devices")
        } else if on {
            tr("断开后自动锁屏并恢复对方显示", "Locks host & restores display on disconnect")
        } else {
            tr("遮住对方桌面并阻止本地键鼠输入", "Hides host screen & blocks local input")
        };
        let can_edit = allowed && input;
        let mut priv_children = vec![
            CascadeItem::check(pv.title, on, CascadeAction::TogglePrivacy)
                .sub_str(priv_note)
                .icon(ActionIcon::Privacy)
                .disabled(!pv.toggle_enabled),
            CascadeItem::check(tr("连接时自动开启", "Auto-Enable on Connect"), q.auto_privacy(), CascadeAction::ToggleAutoPrivacy)
                .disabled(!can_edit),
            CascadeItem::check(
                if on { tr("断开后自动锁屏 · 已强制", "Auto-lock on disconnect · Required") } else { tr("断开后自动锁屏", "Lock on Disconnect") },
                on || q.lock_on_disconnect(),
                CascadeAction::ToggleLockOnDisconnect,
            )
            .disabled(!can_edit || on),
        ];
        if pv.mode_visible {
            let mode_base = if pv.overlay_selected { tr("黑屏遮罩", "Black-screen overlay") } else { tr("物理熄屏", "Physical screen off") };
            let mode_sub = if on { format!("{mode_base}{}", tr(" · 关闭后可切换", " · Turn off to switch")) } else { mode_base.into() };
            priv_children.push(CascadeItem::Separator);
            priv_children.push(
                CascadeItem::submenu("priv_mode", tr("隐私方式", "Privacy Mode"), vec![
                    CascadeItem::check(tr("黑屏遮罩（推荐）", "Black-screen overlay (Recommended)"), pv.overlay_selected, CascadeAction::SetPrivacyOverlay(true))
                        .sub_str(tr("兼容性强", "Best compatibility"))
                        .disabled(!pv.mode_enabled),
                    CascadeItem::check(tr("物理熄屏", "Physical screen off"), !pv.overlay_selected, CascadeAction::SetPrivacyOverlay(false))
                        .sub((host == HostOs::Linux).then(|| tr("Linux 被控端不支持", "Unavailable on Linux host").into()))
                        .disabled(!pv.physical_enabled),
                ])
                .sub(Some(mode_sub))
                .disabled(!pv.mode_enabled),
            );
        }
        let priv_sub = if pending.is_some() { tr("切换中…", "Switching…") } else if on { tr("已开启", "On") } else { tr("已关闭", "Off") };
        items.push(
            CascadeItem::submenu("more_privacy", tr("隐私屏", "Privacy Screen"), priv_children)
                .sub_str(priv_sub)
                .icon(ActionIcon::Privacy),
        );
    }

    items.push(CascadeItem::Separator);
    if host == HostOs::Mac && q.show_swap_ctrl_cmd() {
        items.push(
            CascadeItem::check(tr("互换 Ctrl / Cmd", "Swap Ctrl / Cmd"), q.effective_swap_ctrl_cmd(), CascadeAction::ToggleSwapCtrlCmd)
                .disabled(!input),
        );
    }
    items.push(
        CascadeItem::check(tr("反转滚轮方向", "Invert Scroll Direction"), q.invert_scroll(), CascadeAction::ToggleInvertScroll)
            .sub_str(tr("上下和左右", "Vertical & Horizontal"))
            .disabled(!input),
    );
    if !detached && input {
        items.push(CascadeItem::check(tr("剪贴板同步", "Clipboard sync"), q.clipboard_sync(), CascadeAction::ToggleClipboardSync));
    }
    {
        let lp = super::window::configured_passthrough();
        let configured = !lp.is_empty();
        let active = configured && !super::window::local_passthrough_paused();
        let pt_sub = if active { tr("已开启", "On") } else { tr("已关闭", "Off") };
        let pt_toggle_label = if active {
            tr("关闭快捷键透传", "Turn Off Hotkey Passthrough")
        } else {
            tr("开启快捷键透传", "Turn On Hotkey Passthrough")
        };
        let pt_note = if !input {
            tr("只读会话不能更改快捷键透传", "Read-only session cannot change passthrough")
        } else if !configured {
            tr("尚未在设置中添加透传按键", "No passthrough keys configured yet")
        } else if active {
            tr("以下按键直接交由本机处理", "Listed keys pass directly to local OS")
        } else {
            tr("本次会话已暂停，按键照常发往远端", "Paused for this session; keys go to host")
        };
        let mut pt_children = vec![
            CascadeItem::check(pt_toggle_label, active, CascadeAction::ToggleLocalPassthrough)
                .sub_str(pt_note)
                .icon(ActionIcon::SendSas)
                .disabled(!input || !configured),
            CascadeItem::Separator,
        ];
        if configured {
            pt_children.push(CascadeItem::Section(tr("已配置按键", "Configured Keys").into()));
            for key in lp.keys() {
                pt_children.push(CascadeItem::note(key.label()));
            }
        } else {
            pt_children.push(CascadeItem::note(tr("暂未添加透传快捷键", "No passthrough keys added")));
        }
        pt_children.push(CascadeItem::Separator);
        pt_children.push(CascadeItem::note(tr("可在大厅「设置」中修改", "Configure in Lobby Settings")));
        items.push(
            CascadeItem::submenu("more_passthrough", tr("快捷键透传", "Hotkey passthrough"), pt_children)
                .sub_str(pt_sub)
                .icon(ActionIcon::SendSas),
        );
    }
    items.push(CascadeItem::Separator);
    items.push(CascadeItem::row(tr("快捷键指南", "Shortcut Guide"), CascadeAction::OpenGuide).icon(ActionIcon::Guide));
    items.push(CascadeItem::Separator);
    items.push(CascadeItem::row(tr("最小化", "Minimize"), CascadeAction::Minimize).icon(ActionIcon::Minimize));
    items.push(CascadeItem::row(super::disconnect_label(), CascadeAction::Disconnect).icon(ActionIcon::Disconnect));
    items
}

pub(super) fn execute_action(
    action: CascadeAction,
    tb: &mut super::ToolbarUi,
    out: &mut ToolbarOutput,
) {
    match action {
        CascadeAction::SetRes(r) => quality::choose(|c| c.res = r),
        CascadeAction::SetFps(v) => quality::choose(|c| c.fps = v),
        CascadeAction::SetMbps(v) => quality::choose(|c| c.mbps = v),
        CascadeAction::ToggleSharp(on) => quality::choose(|c| c.sharp = on),
        CascadeAction::ToggleRelay(on) => quality::choose(|c| c.relay_only = on),
        CascadeAction::SetRelayTcp(tcp) => quality::choose(|c| c.relay_tcp = tcp),
        CascadeAction::SetAudioEnabled(on) => audio::choose(|c| c.enabled = on),
        CascadeAction::SetAudioLossless(on) => audio::choose(|c| c.lossless = on),
        CascadeAction::SetAudioChannels(ch) => audio::choose(|c| c.channels = ch),
        CascadeAction::SelectMonitor(index, id) => {
            window::select_monitor(index, &id);
            tb.set_popup(None);
        }
        CascadeAction::DetachMonitor(id, name, private) => {
            crate::view::detach_display(id, name, private);
            tb.set_popup(None);
        }
        CascadeAction::CloseVirtual(id) => {
            tb.closing_vdisp.insert(id.clone());
            window::clear_vdisplay_error();
            window::send_ctrl(Msg::VirtualDisplayClose { id });
        }
        CascadeAction::CreateVdisplay { width, height, hz, follow } => {
            tb.create_vdisp_preset((!follow).then_some((width, height, hz)));
        }
        CascadeAction::OpenDisplayCreate => tb.open_custom_vdisp_create(),
        CascadeAction::InstallDriver => viewer_actions::install_vdisplay_driver(),
        CascadeAction::VirtualMain(on) => {
            viewer_actions::set_virtual_main(on);
            tb.set_popup(None);
        }
        CascadeAction::ToggleRememberVdisplays => {
            window::toggle_remember_vdisplays();
        }
        CascadeAction::SetMonitorDpi(id, dpi) => {
            window::set_monitor_dpi(id, dpi);
        }
        CascadeAction::ToggleRememberMonitorDpi => {
            window::toggle_remember_monitor_dpi();
        }
        CascadeAction::PullWindow(hwnd) => {
            let (cur, _) = window::monitors_list();
            window::move_window_to_monitor(hwnd, cur);
            tb.set_popup(None);
        }
        CascadeAction::OpenUnlock => {
            tb.open_unlock_popup();
        }
        CascadeAction::SendSas => {
            window::send_sas();
            tb.set_popup(None);
        }
        CascadeAction::SendChord(scans) => {
            if !scans.is_empty() {
                window::send_chord(scans);
            }
            tb.set_popup(None);
        }
        CascadeAction::ToggleGameMouse => {
            out.toggle_game_mouse = true;
            tb.set_popup(None);
        }
        CascadeAction::ReleaseInput => {
            out.release_input = true;
            tb.set_popup(None);
        }
        CascadeAction::OpenTerminal => {
            crate::term::open_for_session();
            tb.set_popup(None);
        }
        CascadeAction::TogglePrivacy => {
            window::request_privacy_screen(!window::privacy_screen());
        }
        CascadeAction::ToggleAutoPrivacy => {
            quality::current().toggle_auto_privacy();
        }
        CascadeAction::ToggleLockOnDisconnect => {
            let next = quality::current().toggle_lock_on_disconnect();
            window::send_ctrl(Msg::SetLockOnDisconnect { on: next });
        }
        CascadeAction::SetPrivacyOverlay(on) => {
            quality::current().set_privacy_overlay(on);
        }
        CascadeAction::ToggleSwapCtrlCmd => {
            viewer_actions::toggle_swap_ctrl_cmd();
        }
        CascadeAction::ToggleClipboardSync => {
            viewer_actions::toggle_clipboard_sync();
        }
        CascadeAction::ToggleInvertScroll => {
            viewer_actions::toggle_invert_scroll();
        }
        CascadeAction::ToggleLocalPassthrough => {
            if window::input() {
                super::window::toggle_local_passthrough_enabled();
            }
        }
        CascadeAction::OpenGuide => {
            tb.set_popup(Some(Popup::Guide));
        }
        CascadeAction::Minimize => {
            tb.set_popup(None);
            out.minimize = true;
        }
        CascadeAction::Disconnect => {
            tb.set_popup(None);
            window::disconnect();
        }
    }
}
