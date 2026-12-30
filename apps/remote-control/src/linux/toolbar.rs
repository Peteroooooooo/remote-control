//! Linux viewer toolbar: custom windowed caption bar, fullscreen draggable pill
//! handle / Liquid Glass floating capsule, live stats / display / picture / audio / more
//! popovers, and No-Display modal card.

#[path = "cascade.rs"]
mod cascade;

use std::{
    collections::HashSet,
    sync::{Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Sense, Shadow, Shape,
    Stroke, StrokeKind, UiBuilder, Vec2, text::LayoutJob, vec2,
};
use winit::window::Window;

use crate::{
    audio::config as audio,
    hotkeys::{Action as HotkeyAction, Hotkeys},
    i18n::{is_en, tr},
    mac_keys,
    proto::{Msg, VDRIVER_FAILED},
    quality, theme,
    tabs::{HostWindowId, SessionId},
    vdisplay::{DEFAULT_HEIGHT, DEFAULT_HZ, DEFAULT_WIDTH},
    view::actions as viewer_actions,
    viewer_menu::{self, HostOs, NoDisplayButton, VDISP_HZ_PRESETS, VDISP_RES_PRESETS},
    window,
};

/// Windowed custom title bar height in logical points.
pub(crate) const CAPTION_H: f32 = 36.0;
pub(crate) const CAP_BTN_W: f32 = 46.0;
const ICON_W: f32 = 30.0;
const ICON_H: f32 = 26.0;
const BADGE_H_WIN: f32 = 26.0;
const BADGE_H_FULL: f32 = 26.0;
const CHIP_H: f32 = 26.0;
const BAR_H: f32 = 36.0;
const BAR_FLOAT_Y: f32 = 10.0;
const BAR_TAB_W: f32 = 56.0;
const BAR_TAB_H: f32 = 4.0;
const BAR_TAB_Y: f32 = 4.0;
const BAR_TAB_HIT_W: f32 = 76.0;
const BAR_TAB_HIT_H: f32 = 18.0;
const BAR_TAB_DRAG_THRESHOLD: f32 = 8.0;
const TAB_TEAR_MARGIN: f32 = 14.0;
const POPUP_RADIUS: f32 = 16.0;
const POPUP_MARGIN: i8 = 14;
const BAR_ANIM_SECS: f32 = 0.22;
const POPUP_ANIM_SECS: f32 = 0.15;
const FIRST_SHOW: Duration = Duration::from_millis(1500);
const LINGER: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Good,
    Fair,
    Bad,
}

#[derive(Default, Clone)]
pub struct Info {
    pub tone: Tone,
    pub badge: String,
    pub rows: Vec<(String, String)>,
    pub hold: bool,
    pub closed: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum TabAction {
    Select(SessionId),
    Close(SessionId),
    Reorder(SessionId, usize),
    Detach(SessionId, Option<Pos2>),
    Merge(SessionId, HostWindowId),
}

#[derive(Default)]
pub(crate) struct ToolbarSession {
    info: Mutex<Info>,
    file_peer: Mutex<Option<(iroh::EndpointId, crate::files::FileTransferHandle)>>,
    file_jobs: Mutex<FileJobs>,
    file_picker_err: Mutex<Option<String>>,
    open_files_popup: AtomicBool,
}

#[derive(Default)]
struct FileJobs {
    rows: Vec<crate::files::TransferJobSnapshot>,
    autoclose_armed: bool,
}

impl FileJobs {
    fn active(&self) -> bool {
        use crate::files::Phase;
        self.rows.iter().any(|j| matches!(j.phase, Phase::Preparing | Phase::Transferring | Phase::Reconnecting))
    }

    fn begin_view(&mut self) {
        self.autoclose_armed = self.active();
    }

    fn update(&mut self, jobs: Vec<crate::files::TransferJobSnapshot>) {
        self.rows = jobs;
        // Observe activity on publication, even if a small transfer finishes between paints.
        self.autoclose_armed |= self.active();
    }

    fn should_autoclose(&self) -> bool {
        self.autoclose_armed && !self.rows.is_empty()
            && self.rows.iter().all(|j| j.phase == crate::files::Phase::Completed)
    }
}
pub fn info() -> Info {
    window::current_instance().toolbar.info.lock().unwrap().clone()
}

pub fn update(tone: Tone, badge: String, rows: Vec<(String, String)>, hold: bool) {
    {
        let session = window::current_instance();
        let mut info = session.toolbar.info.lock().unwrap();
        *info = Info { tone, badge, rows, hold, closed: info.closed.take() };
    }
    refresh();
}

pub fn closed(why: &str) {
    {
        let session = window::current_instance();
        let mut i = session.toolbar.info.lock().unwrap();
        i.tone = Tone::Bad;
        i.closed = Some(why.to_string());
    }
    refresh();
}

pub fn refresh() {
    crate::window::refresh_chrome();
}

pub fn set_file_transfer(target: Option<(iroh::EndpointId, crate::files::FileTransferHandle)>) {
    let empty = target.is_none();
    let session = window::current_instance();
    *session.toolbar.file_peer.lock().unwrap() = target;
    if empty {
        *session.toolbar.file_jobs.lock().unwrap() = FileJobs::default();
        *session.toolbar.file_picker_err.lock().unwrap() = None;
    }
    refresh();
}

pub fn set_file_jobs(jobs: Vec<crate::files::TransferJobSnapshot>) {
    window::current_instance().toolbar.file_jobs.lock().unwrap().update(jobs);
    refresh();
}

pub(crate) fn can_drop_files() -> bool {
    let session = window::current_instance();
    viewer_menu::files_caps(window::input(), session.toolbar.file_peer.lock().unwrap().is_some()).can_drop
}

pub fn send_files(sources: Vec<std::path::PathBuf>) {
    if sources.is_empty() {
        return;
    }
    let session = window::current_instance();
    let peer_opt = session.toolbar.file_peer.lock().unwrap().clone();
    if !viewer_menu::files_caps(window::input(), peer_opt.is_some()).can_send {
        return;
    }
    if let Some((peer, handle)) = peer_opt {
        session.toolbar.file_jobs.lock().unwrap().begin_view();
        let _ = handle.request(crate::files::FileCommand::Send { peer, sources });
        session.toolbar.open_files_popup.store(true, Ordering::Release);
        refresh();
    }
}

fn pick_files_async() {
    *window::current_instance().toolbar.file_picker_err.lock().unwrap() = None;
    std::thread::spawn(crate::session_log::worker(|| match window::file_picker::pick(false) {
        Ok(paths) => send_files(paths),
        Err(e) => {
            crate::log!("files: file picker failed: {e:#}");
            *window::current_instance().toolbar.file_picker_err.lock().unwrap() = Some(
                tr("无法打开文件选择器", "File picker unavailable").into(),
            );
            refresh();
        }
    }));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Popup {
    Stats,
    Display,
    DisplayCreate,
    Picture,
    Audio,
    Files,
    More,
    Guide,
    Unlock,
}

impl Popup {
    fn is_cascade(self) -> bool {
        matches!(self, Self::Display | Self::Picture | Self::Audio | Self::More)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VdispPreset {
    Follow,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarIcon {
    Dock,
    Monitor,
    Quality,
    Audio,
    Files,
    More,
    Pin(bool),
    Fullscreen(bool),
}

impl BarIcon {
    fn sense(self, x11: bool) -> Sense {
        if self == Self::Dock && x11 { Sense::click_and_drag() } else { Sense::click() }
    }
}

fn bar_icons(detached: bool, fullscreen: bool) -> impl Iterator<Item = BarIcon> {
    use BarIcon::*;
    [
        (detached && crate::popout_link::has_parent_pipe()).then_some(Dock),
        Some(Monitor),
        Some(Quality),
        (!detached).then_some(Audio),
        Some(Files),
        Some(More),
        Some(Fullscreen(fullscreen)),
    ]
    .into_iter()
    .flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CapBtn {
    Min,
    Max,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionIcon {
    Popout,
    PullWindow,
    Close,
    GameMouse,
    SendSas,
    ForceQuit,
    Release,
    Terminal,
    Privacy,
    Guide,
    Minimize,
    Disconnect,
}

/// Pure-Rust state machine for the fullscreen top-edge pill handle and floating capsule.
/// Click-to-expand only (never hover auto-pop); horizontal drag repositions along top edge.
#[derive(Clone, Debug)]
pub(crate) struct FullscreenPill {
    pub open: bool,
    pub center_frac: f32,
    dragging: bool,
    drag_moved: bool,
    drag_start_x: f32,
    drag_start_frac: f32,
    started: Instant,
    last_near: Instant,
}

impl FullscreenPill {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            open: false,
            center_frac: 0.5,
            dragging: false,
            drag_moved: false,
            drag_start_x: 0.0,
            drag_start_frac: 0.5,
            started: now,
            last_near: now,
        }
    }

    pub(crate) fn on_enter_fullscreen(&mut self, now: Instant) {
        self.open = true;
        self.dragging = false;
        self.drag_moved = false;
        self.started = now;
        self.last_near = now;
    }

    pub(crate) fn on_exit_fullscreen(&mut self) {
        self.open = false;
        self.dragging = false;
        self.drag_moved = false;
    }

    pub(crate) fn on_handle_press(&mut self, x: f32) {
        self.dragging = true;
        self.drag_moved = false;
        self.drag_start_x = x;
        self.drag_start_frac = self.center_frac;
    }

    pub(crate) fn on_handle_drag(&mut self, x: f32, screen_w: f32) {
        if !self.dragging || screen_w <= 1.0 {
            return;
        }
        let dx = x - self.drag_start_x;
        if !self.drag_moved && dx.abs() >= BAR_TAB_DRAG_THRESHOLD {
            self.drag_moved = true;
        }
        if self.drag_moved {
            self.center_frac = (self.drag_start_frac + dx / screen_w).clamp(0.08, 0.92);
        }
    }

    /// Returns `true` if the release was a click (expanding the floating capsule).
    pub(crate) fn on_handle_release(&mut self, now: Instant) -> bool {
        if !self.dragging {
            return false;
        }
        let clicked = !self.drag_moved;
        self.dragging = false;
        self.drag_moved = false;
        if clicked {
            self.open = true;
            self.last_near = now;
        }
        clicked
    }

    pub(crate) fn on_canvas_click(&mut self, held: bool, now: Instant) {
        if self.open && !held {
            self.open = false;
            self.started = now.checked_sub(FIRST_SHOW).unwrap_or(now);
            self.last_near = now.checked_sub(LINGER).unwrap_or(now);
        }
    }

    /// Updates auto-hide timer. Returns the next deadline to wake if the bar will auto-hide.
    pub(crate) fn tick(&mut self, now: Instant, pointer_near: bool, held: bool) -> Option<Instant> {
        if held {
            self.open = true;
            self.last_near = now;
            return None;
        }
        if !self.open {
            return None;
        }
        if pointer_near {
            self.last_near = now;
            return None;
        }
        let first_end = self.started + FIRST_SHOW;
        let linger_end = self.last_near + LINGER;
        let hide_at = first_end.max(linger_end);
        if now >= hide_at {
            self.open = false;
            None
        } else {
            Some(hide_at)
        }
    }

    pub(crate) fn handle_hit_rect(&self, screen_w: f32) -> Rect {
        let cx = (self.center_frac * screen_w)
            .clamp(BAR_TAB_HIT_W * 0.5, (screen_w - BAR_TAB_HIT_W * 0.5).max(BAR_TAB_HIT_W * 0.5));
        Rect::from_min_size(Pos2::new(cx - BAR_TAB_HIT_W * 0.5, 0.0), Vec2::new(BAR_TAB_HIT_W, BAR_TAB_HIT_H))
    }

    fn bar_origin_x(&self, screen_w: f32, bar_w: f32, left_w: f32) -> f32 {
        let half = bar_w * 0.5;
        let margin = 12.0;
        let min_cx = (half + margin).min(screen_w * 0.5);
        let max_cx = (screen_w - half - margin).max(min_cx);
        let cx = (self.center_frac * screen_w - left_w * 0.5).clamp(min_cx, max_cx);
        (cx - half).max(0.0)
    }
}

/// Logical-point rounded rectangle eligible for the Liquid Glass backdrop pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GlassRect {
    pub rect: Rect,
    pub corner_radius: f32,
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DockGesture { Return, Drop(Pos2) }

#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct ToolbarOutput {
    pub dock: Option<DockGesture>,
    pub start_drag: bool,
    pub toggle_pin: bool,
    pub toggle_fullscreen: bool,
    pub toggle_game_mouse: bool,
    pub release_input: bool,
    pub close_window: bool,
    pub minimize: bool,
}

struct TabGroup {
    tab: window::SessionTab,
    name_w: f32,
    chip_widths: Vec<f32>,
    width: f32,
}

fn tab_groups(p: &egui::Painter) -> Vec<TabGroup> {
    let measure = |s: &str, size| p.layout_no_wrap(s.to_owned(), FontId::proportional(size), Color32::WHITE).size().x.ceil();
    window::session_tabs().into_iter().map(|tab| {
        let name_w = 10.0 + measure(&tab.title, 13.0).clamp(16.0, 130.0) + 4.0;
        let chip_widths: Vec<_> = tab.chips.iter().map(|c| measure(&c.label, 12.0) + 12.0).collect();
        let width = name_w + chip_widths.iter().sum::<f32>() + 26.0;
        TabGroup { tab, name_w, chip_widths, width }
    }).collect()
}

fn strip_width(groups: &[TabGroup]) -> f32 {
    groups.iter().map(|g| g.width).sum::<f32>() + if groups.first().is_some_and(|g| g.tab.id.0 != 0) { 30.0 } else { 0.0 }
}

// Keep a scrollable slice of each side when the whole strip no longer fits.
fn left_share(wanted: f32, budget: f32, controls: f32) -> f32 {
    wanted.min((budget - controls - 6.0).max((budget * 0.45).min(110.0)))
}

fn primary_release_pos(input: &egui::InputState) -> Option<Pos2> {
    // winit_util sends a synthetic off-screen release for cancelled touches.
    if !input.focused || input.events.iter().any(|event| matches!(event,
        egui::Event::Touch { phase: egui::TouchPhase::Cancel, .. }
    )) {
        return None;
    }
    input.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: false, pos, .. } => Some(*pos),
        _ => None,
    })
}

#[derive(Default)]
struct SessionTabs {
    drop_zone: Option<Rect>,
    dock_tabs: Vec<(SessionId, Rect, f32)>, // visible tab and start of its close button
    dock_blank: Vec<Rect>,
    offset: f32,
    selection: Option<(SessionId, usize, Option<usize>, f32)>,
    menu_open: bool,
    dragging: bool,
}

impl SessionTabs {
    fn draw(&mut self, ui: &mut egui::Ui, row: Rect, pal: Palette, groups: &[TabGroup], on_glass: bool) {
        let active = SessionId(window::current_instance().session_id.load(Ordering::Acquire));
        let hosted = active.0 != 0;
        self.drop_zone = Some(row);
        let mut clip = row;
        let add_visible = hosted && row.width() >= 56.0;
        if add_visible { clip.max.x -= 30.0; }
        let total: f32 = groups.iter().map(|g| g.width).sum();
        let mut x = 0.0;
        for (slot, g) in groups.iter().enumerate() {
            if g.tab.id == active {
                let selected = g.tab.chips.iter().position(|chip| chip.active);
                let key = (active, slot, selected, clip.width());
                if self.selection != Some(key) {
                    self.selection = Some(key);
                    let (start, end) = match selected {
                        Some(i) if g.width > clip.width() => {
                            let start = x + g.name_w + g.chip_widths[..i].iter().sum::<f32>();
                            (start, start + g.chip_widths[i])
                        }
                        _ => (x, x + g.width),
                    };
                    self.offset = self.offset.max(end - clip.width()).min(start);
                }
                break;
            }
            x += g.width;
        }
        if ui.rect_contains_pointer(clip) && !egui::Popup::is_any_open(ui.ctx()) {
            let delta = ui.input(|i| i.smooth_scroll_delta());
            self.offset -= delta.x + delta.y;
        }
        self.offset = self.offset.clamp(0.0, (total - clip.width()).max(0.0));
        let origin = clip.left() - self.offset;
        let mut x = origin;
        let mut content = ui.new_child(UiBuilder::new().max_rect(clip));
        content.set_clip_rect(ui.clip_rect().intersect(clip));
        self.dock_blank.push(content.clip_rect());
        for (slot, g) in groups.iter().enumerate() {
            let id = g.tab.id;
            let tab = Rect::from_min_size(Pos2::new(x, row.center().y - 13.0), vec2(g.width - 4.0, 26.0));
            x += g.width;
            let hit = Rect::from_min_size(tab.min, vec2(g.name_w, tab.height()));
            let close = Rect::from_min_max(Pos2::new(tab.right() - 22.0, tab.top()), tab.max);
            self.dock_tabs.push((id, tab.intersect(content.clip_rect()), close.left()));
            let body = content.interact(hit, Id::new(("session-tab", id)), Sense::click_and_drag());
            let cross = content.interact(close, Id::new(("close-tab", id)), Sense::click());
            let is_active = id == active;
            let tab_hot = body.hovered() || cross.hovered() || content.rect_contains_pointer(tab);
            let p = content.painter();
            let tab_r = CornerRadius::same((tab.height().min(tab.width()) * 0.5).round() as u8);
            if is_active {
                let (bg, rim) = match (on_glass, pal.light) {
                    (false, false) => (Color32::from_rgb(0x34, 0x38, 0x46), Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
                    (false, true) => (Color32::WHITE, Color32::from_rgba_unmultiplied(0, 0, 0, 26)),
                    (true, false) => (Color32::from_rgba_unmultiplied(255, 255, 255, 51), Color32::from_rgba_unmultiplied(255, 255, 255, 51)),
                    (true, true) => (Color32::from_rgba_unmultiplied(255, 255, 255, 224), Color32::from_rgba_unmultiplied(0, 0, 0, 26)),
                };
                p.rect(tab, tab_r, bg, Stroke::new(1.0, rim), StrokeKind::Inside);
            } else if tab_hot {
                p.rect_filled(tab, tab_r, pal.hover_for(on_glass));
            }
            let title_fg = if is_active { pal.text } else if tab_hot { pal.text2 } else { pal.text3 };
            let label = single_line(p, &g.tab.title, FontId::proportional(13.0), title_fg, g.name_w - 14.0);
            p.galley(Pos2::new(hit.left() + 10.0, hit.center().y - label.size().y * 0.5), label, title_fg);
            let mut chip_x = hit.right();
            for (i, (chip, &width)) in g.tab.chips.iter().zip(&g.chip_widths).enumerate() {
                let r = Rect::from_min_size(Pos2::new(chip_x, tab.top() + 2.0), vec2(width, tab.height() - 4.0));
                chip_x += width;
                let can_drag = g.tab.can_popout && g.tab.chips.len() > 1 && !chip.display_id.is_empty();
                let sense = if can_drag { Sense::click_and_drag() }
                    else if chip.locked_by_privacy { Sense::hover() } else { Sense::click() };
                let mut chip_id = Id::new(("session-display", id, &chip.display_id));
                if chip.display_id.is_empty() || g.tab.chips.iter().enumerate().any(|(j, other)| j != i && other.display_id == chip.display_id) {
                    chip_id = chip_id.with(chip.index);
                }
                let resp = content.interact(r, chip_id, sense);
                let selected = chip.active && is_active;
                if selected || (resp.hovered() && !chip.locked_by_privacy) {
                    let chip_r = CornerRadius::same((r.height().min(r.width()) * 0.5).round() as u8);
                    p.rect_filled(r, chip_r, if selected { pal.chip_on } else { pal.chip_hover_for(on_glass) });
                }
                let fg = if selected { pal.chip_on_fg }
                    else if chip.locked_by_privacy { pal.text3 }
                    else if resp.hovered() { pal.text }
                    else if is_active { pal.text2 }
                    else { pal.text3 };
                p.text(r.center(), Align2::CENTER_CENTER, &chip.label, FontId::proportional(12.0), fg);
                self.dragging |= resp.dragged_by(egui::PointerButton::Primary);
                if can_drag && resp.drag_stopped_by(egui::PointerButton::Primary)
                    && ui.input(primary_release_pos).is_some_and(|pos| !row.expand(TAB_TEAR_MARGIN).contains(pos))
                {
                    window::detach_tab_display(id, &chip.display_id);
                } else if resp.clicked() && !chip.locked_by_privacy {
                    window::select_tab_display(id, chip.index, &chip.display_id);
                }
            }
            let close_center = Pos2::new(tab.right() - 13.0, tab.center().y);
            if cross.hovered() {
                p.circle_filled(close_center, 9.0, pal.chip_hover_for(on_glass));
            }
            let close_fg = if cross.hovered() { pal.text } else if is_active || tab_hot { pal.text2 } else { pal.text3 };
            p.text(close_center, Align2::CENTER_CENTER, "×", FontId::proportional(16.0), close_fg);
            if cross.clicked() || cross.middle_clicked() || body.middle_clicked() {
                window::tab_action(TabAction::Close(id));
            } else if body.clicked() && id != active {
                window::tab_action(TabAction::Select(id));
            }
            let dragging = body.dragged_by(egui::PointerButton::Primary);
            let stopped = body.drag_stopped_by(egui::PointerButton::Primary);
            if hosted && (dragging || stopped)
                && let Some(pos) = (if stopped { ui.input(primary_release_pos) } else { body.interact_pointer_pos() })
            {
                self.dragging |= dragging;
                if !row.expand(TAB_TEAR_MARGIN).contains(pos) {
                    if stopped { window::tab_action(TabAction::Detach(id, Some(pos))); }
                } else {
                    let mut line = origin;
                    let boundary = groups.iter().position(|group| {
                        if pos.x < line + group.width * 0.5 { true } else { line += group.width; false }
                    }).unwrap_or(groups.len());
                    p.vline(line, tab.y_range(), Stroke::new(2.0, pal.slider_fill));
                    if stopped && boundary != slot && boundary != slot + 1 {
                        let index = boundary - usize::from(boundary > slot);
                        window::tab_action(TabAction::Reorder(id, index));
                    }
                }
            }
            body.context_menu(|ui| {
                if groups.len() > 1 && ui.button(tr("移至新窗口", "Move to New Window")).clicked() {
                    window::tab_action(TabAction::Detach(id, None));
                    ui.close();
                }
                for (host, name) in window::other_windows() {
                    let label = format!("{} · {name}", tr("合并至", "Merge into"));
                    if ui.button(label).clicked() {
                        window::tab_action(TabAction::Merge(id, host));
                        ui.close();
                    }
                }
                if ui.button(tr("关闭标签页", "Close Tab")).clicked() {
                    window::tab_action(TabAction::Close(id));
                    ui.close();
                }
            });
            self.menu_open |= body.context_menu_opened();
        }
        if !add_visible { return; }
        let add = Rect::from_center_size(Pos2::new(clip.right() + 15.0, row.center().y), vec2(26.0, 26.0));
        let resp = ui.interact(add, Id::new("add-session"), Sense::click());
        if resp.hovered() {
            let add_r = CornerRadius::same((add.height().min(add.width()) * 0.5).round() as u8);
            ui.painter().rect_filled(add, add_r, pal.hover_for(on_glass));
        }
        ui.painter().text(add.center(), Align2::CENTER_CENTER, "+", FontId::proportional(18.0), pal.text);
        if resp.on_hover_text(tr("返回大厅", "Show Lobby")).clicked() {
            crate::viewer_host_ipc::show_lobby();
        }
    }
}

pub(crate) struct ToolbarUi {
    tabs: SessionTabs,
    x11: bool,
    dock_dragging: bool,
    popup: Option<Popup>,
    popup_anchor_x: Option<f32>,
    popup_opened_at: Option<Instant>,
    files_autoclose_at: Option<Instant>,
    cascade: cascade::CascadeState,
    no_disp_create_open: bool,
    vdisp_preset: VdispPreset,
    vdisp_w_buf: String,
    vdisp_h_buf: String,
    vdisp_hz_buf: String,
    vdisp_synced_dev: String,
    unlock_password: String,
    unlock_focus_pending: bool,
    closing_vdisp: HashSet<String>,
    cached_hotkeys: Option<Hotkeys>,
    pill: FullscreenPill,
    bar_anim: f32,
    bar_anim_at: Instant,
    last_fullscreen: bool,
    drop_hovered: bool,
    bar_rect: Option<Rect>,
    popup_rect: Option<Rect>,
    no_display_rect: Option<Rect>,
    glass_rects: Vec<GlassRect>,
}

impl ToolbarUi {
    pub(crate) fn new(x11: bool) -> Self {
        let now = Instant::now();
        Self {
            tabs: SessionTabs::default(),
            x11,
            dock_dragging: false,
            popup: None,
            popup_anchor_x: None,
            popup_opened_at: None,
            files_autoclose_at: None,
            cascade: cascade::CascadeState::default(),
            no_disp_create_open: false,
            vdisp_preset: VdispPreset::Follow,
            vdisp_w_buf: DEFAULT_WIDTH.to_string(),
            vdisp_h_buf: DEFAULT_HEIGHT.to_string(),
            vdisp_hz_buf: DEFAULT_HZ.to_string(),
            vdisp_synced_dev: String::new(),
            unlock_password: String::new(),
            unlock_focus_pending: false,
            closing_vdisp: HashSet::new(),
            cached_hotkeys: None,
            pill: FullscreenPill::new(now),
            bar_anim: 0.0,
            bar_anim_at: now,
            last_fullscreen: false,
            drop_hovered: false,
            bar_rect: None,
            popup_rect: None,
            no_display_rect: None,
            glass_rects: Vec::new(),
        }
    }

    /// Called while the outgoing session still owns the window and its popup subscriptions.
    pub(crate) fn reset_session(&mut self) {
        self.set_popup(None);
        let mut next = Self::new(self.x11);
        next.pill.center_frac = self.pill.center_frac;
        next.pill.open = self.pill.open;
        next.bar_anim = self.bar_anim;
        next.last_fullscreen = self.last_fullscreen;
        *self = next;
    }

    pub(crate) fn glass_rects(&self) -> &[GlassRect] {
        &self.glass_rects
    }

    fn set_popup(&mut self, next: Option<Popup>) {
        let prev = self.popup;
        if prev == next {
            return;
        }
        self.cascade.reset();
        if prev == Some(Popup::Files) {
            self.files_autoclose_at = None;
        }
        if prev == Some(Popup::Display) {
            window::request_remote_windows(false);
            self.closing_vdisp.clear();
        }
        if next == Some(Popup::Display) && !window::detached() {
            window::request_remote_windows(true);
            self.sync_vdisp_pref();
        }
        if matches!(next, Some(Popup::More | Popup::Guide)) {
            self.cached_hotkeys = Some(Hotkeys::load_for_key(&crate::net::default_key_path()));
        }
        if prev == Some(Popup::Unlock) {
            window::wipe_string(&mut self.unlock_password);
            self.unlock_focus_pending = false;
        }
        self.popup = next;
        self.popup_opened_at = match (prev, next) {
            (None, Some(_)) => Some(Instant::now()),
            _ => None,
        };
        if next.is_none() {
            self.popup_anchor_x = None;
        }
    }

    fn open_unlock_popup(&mut self) {
        self.set_popup(Some(Popup::Unlock));
        self.unlock_focus_pending = true;
    }

    fn sync_vdisp_pref(&mut self) {
        let Some(dev) = quality::current_device_id() else { return };
        if self.vdisp_synced_dev == dev {
            return;
        }
        self.vdisp_synced_dev = dev.clone();
        let pref = quality::vdisp_pref(&dev);
        self.vdisp_preset = if pref.auto_mode { VdispPreset::Follow } else { VdispPreset::Custom };
        self.vdisp_w_buf = pref.custom_w.to_string();
        self.vdisp_h_buf = pref.custom_h.to_string();
        self.vdisp_hz_buf = pref.custom_hz.to_string();
    }

    pub(super) fn open_custom_vdisp_create(&mut self) {
        if let Some(dev) = quality::current_device_id() {
            self.vdisp_synced_dev = dev.clone();
            let pref = quality::vdisp_pref(&dev);
            self.vdisp_w_buf = pref.custom_w.to_string();
            self.vdisp_h_buf = pref.custom_h.to_string();
            self.vdisp_hz_buf = pref.custom_hz.to_string();
        }
        self.vdisp_preset = VdispPreset::Custom;
        self.set_popup(Some(Popup::DisplayCreate));
    }

    fn create_vdisp_preset(&mut self, custom: Option<(u16, u16, u16)>) {
        if viewer_actions::create_vdisplay(custom) {
            self.no_disp_create_open = false;
            self.set_popup(None);
        }
    }

    pub(crate) fn caption_height(&self, fullscreen: bool) -> f32 {
        if fullscreen { 0.0 } else { CAPTION_H }
    }

    pub(super) fn tab_drop_zone(&self) -> Option<Rect> { self.tabs.drop_zone }

    pub(super) fn accepts_dock(&self, owner: SessionId, pos: Pos2) -> bool {
        if self.last_fullscreen { return false; } // wait for the windowed caption to repaint
        if let Some(&(id, _, close_x)) = self.tabs.dock_tabs.iter().find(|(_, tab, _)| tab.contains(pos)) {
            return owner == id && pos.x < close_x;
        }
        self.tabs.dock_blank.iter().any(|r| r.contains(pos))
    }

    pub(crate) fn has_popup(&self) -> bool {
        self.popup.is_some() || self.tabs.menu_open
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.pill.dragging || self.tabs.dragging || self.dock_dragging
    }

    pub(crate) fn is_tab_dragging(&self) -> bool {
        self.tabs.dragging
    }

    pub(crate) fn set_drop_hovered(&mut self, hovered: bool) {
        self.drop_hovered = hovered;
    }

    pub(crate) fn drop_hovered(&self) -> bool {
        self.drop_hovered
    }

    /// Returns `(closed_popup, collapsed_pill)`.
    pub(crate) fn dismiss(&mut self, now: Instant, fullscreen: bool) -> (bool, bool) {
        let closed_popup = self.popup.is_some() || self.tabs.menu_open;
        if self.popup.is_some() {
            self.set_popup(None);
        }
        self.tabs.menu_open = false;
        let was_open = self.pill.open;
        if fullscreen {
            let held = self.is_held(&info());
            self.pill.on_canvas_click(held, now);
        }
        (closed_popup, was_open && !self.pill.open)
    }

    pub(crate) fn pointer_over_chrome(&self, logical_pos: Pos2, fullscreen: bool, screen_w: f32) -> bool {
        if self.tabs.menu_open || (!fullscreen && logical_pos.y <= self.caption_height(false)) {
            return true;
        }
        if self.popup_rect.is_some_and(|r| r.contains(logical_pos))
            || self.cascade.contains(logical_pos, 0.0)
        {
            return true;
        }
        if self.no_display_rect.is_some_and(|r| r.contains(logical_pos)) {
            return true;
        }
        if fullscreen {
            if self.pill.open || self.bar_anim > 0.01 {
                if self.bar_rect.is_some_and(|r| r.expand(4.0).contains(logical_pos)) {
                    return true;
                }
            } else if self.pill.handle_hit_rect(screen_w).contains(logical_pos) {
                return true;
            }
        }
        false
    }

    /// Returns `(next_auto_hide_deadline, open_state_changed)`.
    pub(crate) fn next_deadline(
        &mut self,
        now: Instant,
        fullscreen: bool,
        pointer_logical: Option<Pos2>,
    ) -> (Option<Instant>, bool) {
        if !fullscreen {
            return (None, false);
        }
        let info = info();
        let held = self.is_held(&info);
        let near = pointer_logical
            .is_some_and(|p| self.bar_rect.is_some_and(|r| r.expand(10.0).contains(p)));
        let was_open = self.pill.open;
        let deadline = self.pill.tick(now, near, held);
        (deadline, was_open != self.pill.open)
    }

    fn is_held(&self, info: &Info) -> bool {
        self.has_popup() || self.tabs.dragging || self.dock_dragging
            || window::no_display()
            || info.hold
            || info.closed.is_some()
            || (window::input() && !window::captured())
    }

    fn toggle_popup(&mut self, target: Popup, anchor_x: f32) {
        if self.popup == Some(target) {
            self.set_popup(None);
        } else {
            if target == Popup::Files {
                window::current_instance().toolbar.file_jobs.lock().unwrap().begin_view();
            }
            self.popup_anchor_x = Some(anchor_x);
            self.set_popup(Some(target));
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        win: &Window,
        fullscreen: bool,
        pinned: bool,
        file_drop_hovered: bool,
    ) -> ToolbarOutput {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        if fullscreen != self.last_fullscreen {
            self.last_fullscreen = fullscreen;
            self.set_popup(None);
            self.bar_anim_at = now;
            if fullscreen {
                self.pill.on_enter_fullscreen(now);
                self.bar_anim = 0.0;
            } else {
                self.pill.on_exit_fullscreen();
                self.bar_anim = 0.0;
            }
        }
        if window::detached() && self.popup == Some(Popup::Audio) {
            self.set_popup(None);
        }
        if !window::no_display() {
            self.no_disp_create_open = false;
        }
        match window::take_unlock_dialog_action() {
            1 if window::input() && !window::detached() && window::remote_can_unlock() => {
                self.popup_anchor_x = None;
                self.open_unlock_popup();
                if fullscreen {
                    self.pill.open = true;
                }
            }
            2 => {
                if self.popup == Some(Popup::Unlock) {
                    self.set_popup(None);
                }
                self.unlock_focus_pending = false;
                window::wipe_string(&mut self.unlock_password);
            }
            _ => {}
        }

        if window::current_instance().toolbar.open_files_popup.swap(false, Ordering::AcqRel) {
            if self.popup != Some(Popup::Files) {
                self.popup_anchor_x = None;
            }
            self.files_autoclose_at = None;
            self.set_popup(Some(Popup::Files));
        }

        let info = info();
        let pal = Palette::current();
        let screen = ctx.content_rect();
        if file_drop_hovered && can_drop_files() {
            ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("rc_file_drop")))
                .rect_stroke(screen, 0, Stroke::new(2.0, pal.slider_fill), StrokeKind::Inside);
        }
        let mut out = ToolbarOutput::default();
        self.bar_rect = None;
        self.popup_rect = None;
        self.no_display_rect = None;
        self.glass_rects.clear();
        self.tabs.drop_zone = None;
        self.tabs.dock_tabs.clear();
        self.tabs.dock_blank.clear();
        self.tabs.dragging = false;
        self.dock_dragging = false;
        self.tabs.menu_open = false;

        if fullscreen {
            self.show_fullscreen(&ctx, &info, pal, screen, now, &mut out);
        } else {
            self.show_windowed(ui, win, &info, pal, pinned, &mut out);
        }

        if let Some(pop) = self.popup {
            let anchor_y = self.bar_rect.map_or(BAR_FLOAT_Y + BAR_H, |bar| bar.bottom()) + 6.0;
            let anchor_x = self
                .popup_anchor_x
                .or_else(|| self.bar_rect.map(|r| r.center().x))
                .unwrap_or(screen.center().x);
            let elapsed = self
                .popup_opened_at
                .map_or(POPUP_ANIM_SECS, |t| now.saturating_duration_since(t).as_secs_f32());
            let t = (elapsed / POPUP_ANIM_SECS).clamp(0.0, 1.0);
            if t < 1.0 {
                ctx.request_repaint();
            }
            let alpha = ease_out_cubic(t);
            let y = anchor_y - 6.0 * (1.0 - alpha);
            if pop.is_cascade() {
                if pop == Popup::Display && !self.closing_vdisp.is_empty() {
                    if window::vdisplay_error().is_some() {
                        self.closing_vdisp.clear();
                    } else {
                        let (_, list) = window::monitors_list();
                        self.closing_vdisp.retain(|id| list.iter().any(|m| m.is_virtual && m.id == *id));
                    }
                }
                let keys = self.cached_hotkeys.unwrap_or_default();
                let items = cascade::build_menu(pop, &self.closing_vdisp, &keys);
                let act = self.cascade.show(
                    &ctx,
                    &items,
                    pal,
                    screen,
                    anchor_x,
                    y,
                    alpha,
                    now,
                    &mut self.glass_rects,
                );
                if let Some(act) = act {
                    cascade::execute_action(act, self, &mut out);
                }
            } else {
                self.show_popup(&ctx, pop, &info, pal, screen, anchor_x, y, alpha, now);
            }
        } else if window::no_display() {
            self.show_no_display_card(&ctx, pal, screen, fullscreen);
        }

        out
    }

    fn show_windowed(
        &mut self,
        ui: &mut egui::Ui,
        win: &Window,
        info: &Info,
        pal: Palette,
        pinned: bool,
        out: &mut ToolbarOutput,
    ) {
        let pin = self.x11.then_some(pinned);
        let frame = egui::Frame::NONE.fill(pal.bar_bg);

        let resp = egui::Panel::top("rc_caption")
            .resizable(false)
            .exact_size(self.caption_height(false))
            .frame(frame)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.visuals_mut().override_text_color = Some(pal.text);
                let bar = ui.max_rect();
                let caps_left = bar.right() - CAP_BTN_W * 3.0;
                let groups = tab_groups(ui.painter());
                let title = if groups.is_empty() { window::name() } else { String::new() };
                let title_font = FontId::proportional(13.0);
                let wanted = if groups.is_empty() {
                    ui.painter().layout_no_wrap(title.clone(), title_font.clone(), pal.text).size().x
                } else { strip_width(&groups) };
                let controls_w = control_width(ui.painter(), info, false);
                let left = bar.left() + 6.0;
                let available = (caps_left - left - 6.0).max(0.0);
                let pin = pin.filter(|_| available >= 200.0);
                let pin_w = if pin.is_some() { ICON_W + 4.0 } else { 0.0 };
                let left_w = left_share(wanted, available - pin_w, controls_w);
                let left_end = left + left_w;
                let group_left = (bar.center().x - controls_w * 0.5)
                    .min(caps_left - controls_w - 4.0)
                    .max(left_end + pin_w + 6.0);
                let group_right = (group_left + controls_w).min(caps_left);
                let row = Rect::from_min_max(Pos2::new(left, bar.top()), Pos2::new(left_end, bar.bottom()));
                if !groups.is_empty() && left_w > 0.0 {
                    self.tabs.draw(ui, row, pal, &groups, false);
                } else if !title.is_empty() {
                    let label = single_line(ui.painter(), &title, title_font, pal.text, left_w);
                    ui.painter().galley(Pos2::new(left, row.center().y - label.size().y * 0.5), label, pal.text);
                }

                let pin_rect = pin.map(|pinned| {
                    let r = Rect::from_min_size(Pos2::new(left_end + 2.0, bar.center().y - ICON_H * 0.5),
                        vec2(ICON_W, ICON_H));
                    (pinned, r)
                });
                let drag_start = if groups.is_empty() { bar.left() } else { left_end };
                let left_drag_zones = match pin_rect {
                    Some((_, r)) => [
                        Rect::from_min_max(Pos2::new(drag_start, bar.top()), Pos2::new(r.left(), bar.bottom())),
                        Rect::from_min_max(Pos2::new(r.right(), bar.top()), Pos2::new(group_left, bar.bottom())),
                    ],
                    None => [
                        Rect::from_min_max(Pos2::new(drag_start, bar.top()), Pos2::new(group_left, bar.bottom())),
                        Rect::NOTHING,
                    ],
                };
                for (idx, zone) in left_drag_zones.into_iter().enumerate() {
                    if zone.width() > 2.0 {
                        self.tabs.dock_blank.push(zone.intersect(ui.clip_rect()));
                        let drag = ui.interact(zone, Id::new(("rc_caption_drag_l", idx)), Sense::click_and_drag());
                        if drag.double_clicked() {
                            win.set_maximized(!win.is_maximized());
                        } else if drag.drag_started_by(egui::PointerButton::Primary) {
                            let _ = win.drag_window();
                            out.start_drag = true;
                        }
                    }
                }
                let right_drag = Rect::from_min_max(Pos2::new(group_right, bar.top()), Pos2::new(caps_left, bar.bottom()));
                if right_drag.width() > 2.0 {
                    self.tabs.dock_blank.push(right_drag.intersect(ui.clip_rect()));
                    let drag = ui.interact(right_drag, Id::new("rc_caption_drag_r"), Sense::click_and_drag());
                    if drag.double_clicked() {
                        win.set_maximized(!win.is_maximized());
                    } else if drag.drag_started_by(egui::PointerButton::Primary) {
                        let _ = win.drag_window();
                        out.start_drag = true;
                    }
                }

                // Pin button right after the device name (X11/XWayland only).
                if let Some((pinned, r)) = pin_rect {
                    ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                        let icon = BarIcon::Pin(pinned);
                        let mut resp = icon_btn(ui, icon, self.x11, pinned, false, false, false, pal);
                        if self.popup.is_none() {
                            resp = resp.on_hover_text(icon_tooltip(icon, false));
                        }
                        if resp.clicked() {
                            out.toggle_pin = true;
                        }
                    });
                }

                let controls = Rect::from_min_max(Pos2::new(group_left, bar.top()), Pos2::new(group_right, bar.bottom()));
                if controls.is_positive() { self.control_row(ui, controls, controls_w, info, pal, false, out); }

                // 46px-wide pixel-snapped vector caption buttons on the right (Windows 11 style).
                let maxed = win.is_maximized();
                for (i, kind) in [CapBtn::Min, CapBtn::Max, CapBtn::Close].into_iter().enumerate() {
                    let r = Rect::from_min_size(
                        Pos2::new(bar.right() - CAP_BTN_W * (3 - i) as f32, bar.top()),
                        Vec2::new(CAP_BTN_W, CAPTION_H),
                    );
                    if caption_btn(ui, r, kind, maxed, pal).clicked() {
                        match kind {
                            CapBtn::Min => out.minimize = true,
                            CapBtn::Max => win.set_maximized(!maxed),
                            CapBtn::Close => out.close_window = true,
                        }
                    }
                }
            });

        let rect = resp.response.rect;
        ui.ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("rc_caption_sep")))
            .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal.sep));
        if self.drop_hovered {
            ui.ctx()
                .layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("rc_caption_drop_hover")))
                .rect_stroke(rect.shrink(1.0), 0, Stroke::new(2.0, pal.slider_fill), StrokeKind::Inside);
        }
        self.bar_rect = Some(rect);
    }

    fn show_fullscreen(
        &mut self,
        ctx: &egui::Context,
        info: &Info,
        pal: Palette,
        screen: Rect,
        now: Instant,
        out: &mut ToolbarOutput,
    ) {
        let held = self.is_held(info);
        if held {
            self.pill.open = true;
        }

        let dt = (now.saturating_duration_since(self.bar_anim_at)).as_secs_f32().min(0.05);
        self.bar_anim_at = now;
        let target = if self.pill.open { 1.0 } else { 0.0 };
        if (self.bar_anim - target).abs() > 0.001 {
            let step = dt / BAR_ANIM_SECS;
            if self.bar_anim < target {
                self.bar_anim = (self.bar_anim + step).min(1.0);
            } else {
                self.bar_anim = (self.bar_anim - step).max(0.0);
            }
            ctx.request_repaint();
        } else {
            self.bar_anim = target;
        }

        if self.bar_anim <= 0.001 {
            // Slim draggable top-edge pill handle: click-to-expand only, NO hover auto-pop.
            let hit = self.pill.handle_hit_rect(screen.width());
            egui::Area::new(Id::new("rc_fs_pill_handle"))
                .order(egui::Order::Foreground)
                .fixed_pos(hit.min)
                .show(ctx, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(hit.size(), Sense::click_and_drag());
                    if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                        if resp.is_pointer_button_down_on() && !self.pill.dragging {
                            self.pill.on_handle_press(pos.x);
                        }
                        if self.pill.dragging {
                            self.pill.on_handle_drag(pos.x, screen.width());
                        }
                    }
                    if !ctx.input(|i| i.pointer.primary_down())
                        && self.pill.dragging
                        && self.pill.on_handle_release(now)
                    {
                        ctx.request_repaint();
                    }
                    let active = resp.hovered() || self.pill.dragging;
                    let pill_w = if active { BAR_TAB_W + 6.0 } else { BAR_TAB_W };
                    let pill_h = if active { BAR_TAB_H + 1.0 } else { BAR_TAB_H };
                    let pill_rect = Rect::from_center_size(
                        Pos2::new(rect.center().x, BAR_TAB_Y + pill_h * 0.5),
                        Vec2::new(pill_w, pill_h),
                    );
                    let rad = (pill_h * 0.5).ceil() as u8;
                    let color = if active {
                        Color32::from_rgba_unmultiplied(248, 249, 252, 235)
                    } else {
                        Color32::from_rgba_unmultiplied(248, 249, 252, 138)
                    };
                    ui.painter().rect_filled(pill_rect, CornerRadius::same(rad), color);
                    ui.painter().rect_stroke(
                        pill_rect,
                        CornerRadius::same(rad),
                        Stroke::new(0.75, Color32::from_rgba_unmultiplied(18, 20, 26, if active { 76 } else { 52 })),
                        StrokeKind::Outside,
                    );
                });
            return;
        }

        let e = ease_out_cubic(self.bar_anim);
        let bar_y = -24.0 + (BAR_FLOAT_Y + 24.0) * e;
        let painter = ctx.layer_painter(egui::LayerId::background());
        let groups = tab_groups(&painter);
        let full_controls = control_width(&painter, info, true);
        let available = (screen.width() - 42.0).max(1.0);
        let tabs_w = left_share(strip_width(&groups), available, full_controls);
        let left_w = if groups.is_empty() { 0.0 } else { tabs_w + 4.0 };
        let width = (left_w + full_controls).min(available);
        let bar_x = self.pill.bar_origin_x(screen.width(), width + 18.0, left_w);
        let pill_rad = BAR_H * 0.5;
        let glass = window::ENABLE_LIQUID_GLASS;

        let area_resp = egui::Area::new(Id::new("rc_fs_capsule"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(bar_x, bar_y))
            .show(ctx, |ui| {
                ui.multiply_opacity(e);
                let frame = if glass {
                    egui::Frame::NONE
                        .fill(Color32::TRANSPARENT)
                        .corner_radius(CornerRadius::same(pill_rad.round() as u8))
                        .stroke(Stroke::NONE)
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::symmetric(8, 5))
                } else {
                    egui::Frame::NONE
                        .fill(pal.capsule_bg)
                        .corner_radius(CornerRadius::same(pill_rad.round() as u8))
                        .stroke(Stroke::new(1.0, pal.capsule_border))
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::symmetric(8, 5))
                };
                frame.show(ui, |ui| {
                    ui.visuals_mut().override_text_color = Some(pal.text);
                    let (row, _) = ui.allocate_exact_size(vec2(width, BAR_H - 10.0), Sense::hover());
                    if !groups.is_empty() {
                        let tabs = Rect::from_min_size(row.min, vec2(tabs_w, row.height()));
                        self.tabs.draw(ui, tabs, pal, &groups, glass);
                    }
                    let controls = Rect::from_min_max(Pos2::new(row.left() + left_w, row.top()), row.max);
                    self.control_row(ui, controls, full_controls, info, pal, true, out);
                });
            });

        let rect = area_resp.response.rect;
        self.bar_rect = Some(rect);
        if glass {
            self.glass_rects.push(GlassRect {
                rect,
                corner_radius: pill_rad,
                alpha: e,
            });
        }
    }

    fn control_row(&mut self, ui: &mut egui::Ui, rect: Rect, width: f32,
        info: &Info, pal: Palette, fullscreen: bool, out: &mut ToolbarOutput,
    ) {
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        child.set_clip_rect(ui.clip_rect().intersect(rect));
        if width <= rect.width() + 0.5 {
            self.draw_controls(&mut child, info, pal, fullscreen, out);
        } else {
            child.style_mut().always_scroll_the_only_direction = true;
            egui::ScrollArea::horizontal().id_salt("caption-tools")
                .min_scrolled_width(0.0)
                .show(&mut child, |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.set_min_height(rect.height());
                        self.draw_controls(ui, info, pal, fullscreen, out);
                    });
                });
        }
    }

    /// Draws the unified control strip `[Badge] [Icons...] [Status?]`.
    fn draw_controls(
        &mut self,
        ui: &mut egui::Ui,
        info: &Info,
        pal: Palette,
        fullscreen: bool,
        out: &mut ToolbarOutput,
    ) {
        ui.spacing_mut().item_spacing.x = 0.0;
        let show_tips = self.popup.is_none();
        let can_hover_switch = self.popup.is_some()
            && !matches!(self.popup, Some(Popup::DisplayCreate | Popup::Unlock))
            && !ui.input(|i| i.pointer.any_down());
        let on_glass = fullscreen && window::ENABLE_LIQUID_GLASS;

        // 1. Quality badge (clickable -> Stats popover)
        let badge_resp = self.quality_badge(ui, info, pal, fullscreen, on_glass);
        if self.popup == Some(Popup::Stats) {
            self.popup_anchor_x = Some(badge_resp.rect.center().x);
        }
        if badge_resp.clicked() {
            self.toggle_popup(Popup::Stats, badge_resp.rect.center().x);
        } else if can_hover_switch && badge_resp.hovered() && self.popup != Some(Popup::Stats) {
            self.popup_anchor_x = Some(badge_resp.rect.center().x);
            self.set_popup(Some(Popup::Stats));
        }

        if fullscreen {
            ui.add_space(6.0);
            sep(ui, pal.sep_for(on_glass), 14.0);
            ui.add_space(6.0);
        } else {
            ui.add_space(6.0);
            sep(ui, pal.sep, 14.0);
            ui.add_space(6.0);
        }

        // 2. Action icon buttons
        let detached = window::detached();
        let privacy = !detached && window::privacy_screen();
        for (idx, icon) in bar_icons(detached, fullscreen).enumerate() {
            if idx > 0 {
                ui.add_space(2.0);
            }
            let active = match icon {
                BarIcon::Monitor => matches!(self.popup, Some(Popup::Display | Popup::DisplayCreate)),
                BarIcon::Quality => self.popup == Some(Popup::Picture),
                BarIcon::Audio => self.popup == Some(Popup::Audio),
                BarIcon::Files => self.popup == Some(Popup::Files),
                BarIcon::More => matches!(self.popup, Some(Popup::More | Popup::Guide | Popup::Unlock)),
                BarIcon::Dock | BarIcon::Pin(_) | BarIcon::Fullscreen(_) => false,
            };
            let mut resp = icon_btn(ui, icon, self.x11, active, fullscreen, on_glass, privacy, pal);
            if icon == BarIcon::Dock { self.dock_dragging = resp.dragged_by(egui::PointerButton::Primary); }
            if active {
                self.popup_anchor_x = Some(resp.rect.center().x);
            }
            if show_tips {
                resp = resp.on_hover_text(icon_tooltip(icon, privacy));
            }
            let target_popup = match icon {
                BarIcon::Monitor => Some(Popup::Display),
                BarIcon::Quality => Some(Popup::Picture),
                BarIcon::Audio if !detached => Some(Popup::Audio),
                BarIcon::Audio => None,
                BarIcon::Files => Some(Popup::Files),
                BarIcon::More => Some(Popup::More),
                BarIcon::Dock | BarIcon::Pin(_) | BarIcon::Fullscreen(_) => None,
            };
            if icon == BarIcon::Dock && resp.drag_stopped_by(egui::PointerButton::Primary) {
                out.dock = ui.input(primary_release_pos).map(DockGesture::Drop);
            } else if icon == BarIcon::Audio && resp.secondary_clicked() {
                audio::current().toggle_enabled();
            } else if resp.clicked() {
                if let Some(target) = target_popup {
                    self.toggle_popup(target, resp.rect.center().x);
                } else {
                    match icon {
                        BarIcon::Dock => out.dock = Some(DockGesture::Return),
                        BarIcon::Pin(_) => out.toggle_pin = true,
                        BarIcon::Fullscreen(_) => out.toggle_fullscreen = true,
                        _ => {}
                    }
                }
            } else if can_hover_switch && resp.hovered() {
                if let Some(target) = target_popup.filter(|&t| self.popup != Some(t)) {
                    self.toggle_popup(target, resp.rect.center().x);
                }
            }
        }

        // 3. Optional status chip (released input / game mouse)
        if let Some(status) = status_chip_text(fullscreen) {
            ui.add_space(8.0);
            let (bg, fg) = if window::input() && !window::captured() {
                (pal.amber_tint_for(on_glass), pal.amber_fg)
            } else {
                (pal.green_tint_for(on_glass), pal.green_fg)
            };
            pill_chip(ui, status, bg, fg);
        }
    }

    fn quality_badge(
        &self,
        ui: &mut egui::Ui,
        info: &Info,
        pal: Palette,
        fullscreen: bool,
        on_glass: bool,
    ) -> egui::Response {
        let (dot, tint, tfg) = match info.tone {
            Tone::Good => (pal.green, pal.green_tint_for(on_glass), pal.green_fg),
            Tone::Fair => (pal.amber, pal.amber_tint_for(on_glass), pal.amber_fg),
            Tone::Bad => (pal.red, pal.red_tint_for(on_glass), pal.red_fg),
        };
        let text = badge_display_text(info, fullscreen);
        let font = FontId::proportional(12.0);
        let text_w = stable_badge_text_width(ui.painter(), text, font.clone());
        let h = if fullscreen { BADGE_H_FULL } else { BADGE_H_WIN };
        let w = 22.0 + text_w + 10.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());

        let active = self.popup == Some(Popup::Stats);
        let hot = resp.hovered();
        let down = resp.is_pointer_button_down_on();
        let alert = info.hold || info.tone != Tone::Good || info.closed.is_some();
        let rad = CornerRadius::same((h * 0.5).round() as u8);

        let (fill, fg) = if alert {
            let fill = if down {
                tint.gamma_multiply(0.85)
            } else if hot || active {
                tint.lerp_to_gamma(tfg, 0.16)
            } else {
                tint
            };
            (fill, tfg)
        } else {
            let fill = if down {
                pal.down_for(on_glass)
            } else if hot {
                pal.hover_for(on_glass)
            } else if active {
                pal.open_for(on_glass)
            } else if on_glass {
                // Windows glass chip: 5.5% black on light, 8% white on dark.
                if pal.light { Color32::from_black_alpha(14) } else { Color32::from_white_alpha(20) }
            } else {
                pal.bar_bg.lerp_to_gamma(pal.chip_bg, 0.5)
            };
            (fill, pal.text)
        };

        let p = ui.painter();
        p.rect_filled(rect, rad, fill);
        let label = p.layout_no_wrap(text.to_owned(), font, fg);
        const DOT_R: f32 = 4.0;
        const GAP: f32 = 6.0;
        let left = rect.center().x - (2.0 * DOT_R + GAP + label.size().x) * 0.5;
        let dot_pos = Pos2::new(left + DOT_R, rect.center().y);
        if fullscreen && !alert {
            p.circle_filled(dot_pos, 6.0, dot.gamma_multiply(0.24));
        }
        p.circle_filled(dot_pos, DOT_R, dot);
        let label_pos = Pos2::new(left + 2.0 * DOT_R + GAP, rect.center().y - label.size().y * 0.5);
        p.galley(label_pos, label, fg);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    #[allow(clippy::too_many_arguments)]
    fn show_popup(
        &mut self,
        ctx: &egui::Context,
        pop: Popup,
        info: &Info,
        pal: Palette,
        screen: Rect,
        anchor_x: f32,
        y: f32,
        alpha: f32,
        now: Instant,
    ) {
        let width = match pop {
            Popup::Stats => 332.0,
            Popup::DisplayCreate => 420.0,
            Popup::Files => 348.0,
            Popup::Guide => 368.0,
            Popup::Unlock => 320.0,
            _ => return,
        };
        let x = (anchor_x - width * 0.5).clamp(8.0, (screen.width() - width - 8.0).max(8.0));
        let glass = window::ENABLE_LIQUID_GLASS;
        let mut files_should_autoclose = false;

        let resp = egui::Area::new(Id::new("rc_toolbar_popup"))
            .order(egui::Order::Tooltip)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                ui.multiply_opacity(alpha);
                popup_frame(pal, glass, POPUP_MARGIN).show(ui, |ui| {
                    ui.set_width(width - f32::from(POPUP_MARGIN) * 2.0);
                    ui.visuals_mut().override_text_color = Some(pal.text);
                    match pop {
                        Popup::Stats => self.popup_stats(ui, info, pal),
                        Popup::DisplayCreate => self.popup_display_create(ui, pal, glass),
                        Popup::Files => files_should_autoclose = self.popup_files(ui, pal, glass),
                        Popup::Guide => self.popup_guide(ui, pal, glass),
                        Popup::Unlock => self.popup_unlock(ui, pal, glass),
                        _ => {}
                    }
                });
            });
        let rect = resp.response.rect;
        self.popup_rect = Some(rect);
        if glass {
            self.glass_rects.push(GlassRect {
                rect,
                corner_radius: POPUP_RADIUS,
                alpha,
            });
        }
        if pop == Popup::Files {
            let hovered = ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| rect.contains(p)));
            if files_should_autoclose && !hovered {
                let deadline = *self
                    .files_autoclose_at
                    .get_or_insert(now + Duration::from_millis(2500));
                if now >= deadline {
                    self.set_popup(None);
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(deadline.saturating_duration_since(now));
                }
            } else {
                self.files_autoclose_at = None;
            }
        }
    }

    fn show_no_display_card(
        &mut self,
        ctx: &egui::Context,
        pal: Palette,
        screen: Rect,
        fullscreen: bool,
    ) {
        let (vdriver_status, vdriver_error) = window::vdriver_status();
        let card = viewer_menu::no_display_card(
            HostOs::current(), window::detached(), window::input(),
            vdriver_status, &window::monitors_list().1, &vdriver_error,
        );
        let expanded = card.button == Some(NoDisplayButton::Create) && self.no_disp_create_open;
        let width = if expanded { 430.0 } else { 360.0 };
        let glass = window::ENABLE_LIQUID_GLASS;
        let top_offset = if fullscreen {
            self.bar_rect.map_or(BAR_FLOAT_Y + BAR_H, |bar| bar.bottom()) + 24.0
        } else {
            self.caption_height(false) + 24.0
        };
        let center_y = ((screen.height() + top_offset) * 0.5).max(top_offset + 80.0);

        let resp = egui::Area::new(Id::new("rc_no_display_card"))
            .order(egui::Order::Foreground)
            .pivot(Align2::CENTER_CENTER)
            .fixed_pos(Pos2::new(screen.center().x, center_y))
            .show(ctx, |ui| {
                popup_frame(pal, glass, 18).show(ui, |ui| {
                    ui.set_width(width - 36.0);
                    ui.visuals_mut().override_text_color = Some(pal.text);

                    if expanded {
                        ui.label(
                            egui::RichText::new(tr(
                                "对方没有显示器，新建一块虚拟屏",
                                "Remote PC has no display — create one",
                            ))
                            .strong()
                            .size(13.5),
                        );
                        ui.add_space(8.0);
                        if let Some(err) = window::vdisplay_error() {
                            error_banner(ui, &err, pal, glass, || window::clear_vdisplay_error());
                            ui.add_space(6.0);
                        }
                        if self.draw_vdisp_create_form(ui, pal, glass) {
                            self.no_disp_create_open = false;
                        }
                        return;
                    }

                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(card.title).strong().size(14.0));
                        ui.add_space(6.0);
                        let sub_col = if vdriver_status == VDRIVER_FAILED { pal.red_fg } else { pal.text2 };
                        ui.label(egui::RichText::new(card.detail).size(12.0).color(sub_col));
                        if let Some(err) = window::vdisplay_error() {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(err).size(11.5).color(pal.red_fg));
                        }
                        if let Some(button) = card.button {
                            let btxt = button.label();
                            let open_create = button == NoDisplayButton::Create;
                            ui.add_space(12.0);
                            let label = if open_create { format!("+ {btxt}") } else { btxt.to_owned() };
                            if primary_pill_btn(ui, &label, true, 32.0, false, pal).clicked() {
                                if open_create {
                                    self.sync_vdisp_pref();
                                    self.no_disp_create_open = true;
                                } else {
                                    viewer_actions::install_vdisplay_driver();
                                }
                            }
                        }
                    });
                });
            });

        let rect = resp.response.rect;
        self.no_display_rect = Some(rect);
        if glass {
            self.glass_rects.push(GlassRect {
                rect,
                corner_radius: POPUP_RADIUS,
                alpha: 1.0,
            });
        }
    }

    fn popup_stats(&self, ui: &mut egui::Ui, info: &Info, pal: Palette) {
        ui.label(egui::RichText::new(tr("实时状态", "Live Stats")).strong().size(13.0));
        if window::remote_locked() {
            ui.label(
                egui::RichText::new(tr("对方已锁屏或正在显示屏保", "Remote screen is locked or showing a screensaver"))
                    .size(12.0)
                    .color(pal.text2),
            );
        }
        if let Some(why) = &info.closed {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(why).size(12.0).color(pal.red_fg));
        }
        ui.add_space(8.0);
        if info.rows.is_empty() {
            ui.label(egui::RichText::new(tr("暂无数据", "No stats yet")).size(12.0).color(pal.text2));
            return;
        }
        egui::Grid::new("rc_stats_grid")
            .num_columns(2)
            .spacing([14.0, 5.0])
            .show(ui, |ui| {
                for (k, v) in &info.rows {
                    ui.label(egui::RichText::new(k).size(12.0).color(pal.text2));
                    ui.label(egui::RichText::new(v).size(12.0).color(pal.text));
                    ui.end_row();
                }
            });
    }

    fn popup_display_create(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        ui.label(egui::RichText::new(tr("新建虚拟屏", "New virtual display")).strong().size(13.0));
        ui.add_space(6.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(8.0);
        if let Some(err) = window::vdisplay_error() {
            error_banner(ui, &err, pal, on_glass, || window::clear_vdisplay_error());
            ui.add_space(6.0);
        }
        if self.draw_vdisp_create_form(ui, pal, on_glass) {
            self.set_popup(None);
        }
    }

    /// Renders the shared virtual display creation form. Returns `true` if Cancel was clicked.
    fn draw_vdisp_create_form(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) -> bool {
        let label_w = if is_en() { 58.0 } else { 48.0 };
        let follow = quality::follow_vdisplay_spec();
        let follow_on = self.vdisp_preset == VdispPreset::Follow;

        let form_row = |ui: &mut egui::Ui, label: &str, body: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (lrect, _) = ui.allocate_exact_size(Vec2::new(label_w, CHIP_H), Sense::hover());
                if !label.is_empty() {
                    ui.painter().text(
                        Pos2::new(lrect.left(), lrect.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(12.0),
                        pal.text2,
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(5.0);
                    body(ui);
                });
            });
        };

        form_row(ui, tr("规格", "Spec"), &mut |ui| {
            let auto_lbl = format!(
                "{} {}×{} · {}Hz",
                tr("自动", "Auto"),
                follow.width,
                follow.height,
                follow.hz
            );
            if chip_btn(ui, &auto_lbl, follow_on, pal, on_glass).clicked() {
                self.vdisp_preset = VdispPreset::Follow;
            }
            if chip_btn(ui, tr("自定义", "Custom"), !follow_on, pal, on_glass).clicked() {
                self.vdisp_preset = VdispPreset::Custom;
            }
        });

        if !follow_on {
            let cur_w = self.vdisp_w_buf.trim().parse::<u16>().ok();
            let cur_h = self.vdisp_h_buf.trim().parse::<u16>().ok();
            let cur_hz = self.vdisp_hz_buf.trim().parse::<u16>().ok();

            ui.add_space(6.0);
            form_row(ui, tr("分辨率", "Size"), &mut |ui| {
                for &(pw, ph) in VDISP_RES_PRESETS {
                    let lbl = format!("{pw}×{ph}");
                    if chip_btn(ui, &lbl, cur_w == Some(pw) && cur_h == Some(ph), pal, on_glass).clicked() {
                        self.vdisp_w_buf = pw.to_string();
                        self.vdisp_h_buf = ph.to_string();
                    }
                }
            });

            ui.add_space(4.0);
            form_row(ui, "", &mut |ui| {
                numeric_input(ui, &mut self.vdisp_w_buf, 4, 64.0, pal, on_glass);
                ui.label(egui::RichText::new("×").size(12.0).color(pal.text2));
                numeric_input(ui, &mut self.vdisp_h_buf, 4, 64.0, pal, on_glass);
            });

            ui.add_space(6.0);
            form_row(ui, tr("刷新率", "Refresh"), &mut |ui| {
                for &hz in VDISP_HZ_PRESETS {
                    let lbl = hz.to_string();
                    if chip_btn(ui, &lbl, cur_hz == Some(hz), pal, on_glass).clicked() {
                        self.vdisp_hz_buf = hz.to_string();
                    }
                }
            });

            ui.add_space(4.0);
            form_row(ui, "", &mut |ui| {
                numeric_input(ui, &mut self.vdisp_hz_buf, 3, 64.0, pal, on_glass);
                ui.label(egui::RichText::new("Hz").size(12.0).color(pal.text2));
            });
        }

        let draft = viewer_menu::parse_display_draft(
            follow_on, &self.vdisp_w_buf, &self.vdisp_h_buf, &self.vdisp_hz_buf,
        );
        if !follow_on && let Err(err) = draft {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(err).size(11.0).color(pal.red_fg));
        }

        let valid = draft.is_ok();
        ui.add_space(10.0);
        let mut cancelled = false;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("断开 2 分钟后删除", "Removed 2 min after disconnect"))
                    .size(11.0)
                    .color(pal.text3),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if primary_pill_btn(ui, tr("创建", "Create"), valid, 28.0, false, pal).clicked()
                    && let Ok(custom) = draft
                {
                    self.create_vdisp_preset(custom);
                }
                if ghost_pill_btn(ui, tr("取消", "Cancel"), 28.0, pal, on_glass).clicked() {
                    cancelled = true;
                }
            });
        });
        cancelled
    }

    fn popup_files(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) -> bool {
        use crate::files::{Direction, FileCommand, Phase};
        let session = window::current_instance();
        let (jobs, should_autoclose) = {
            let files = session.toolbar.file_jobs.lock().unwrap();
            (files.rows.clone(), files.should_autoclose())
        };
        let handle = session.toolbar.file_peer.lock().unwrap().as_ref().map(|(_, h)| h.clone());
        let caps = viewer_menu::files_caps(window::input(), handle.is_some());

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("文件传输", "File transfer")).size(13.0).strong().color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if glass_pill_btn(ui, tr("打开文件目录", "Open file folder"), caps.can_open_remote_dir, 24.0, pal, on_glass).clicked()
                    && caps.can_open_remote_dir
                {
                    window::send_ctrl(Msg::OpenFileTransferDir);
                }
                if glass_pill_btn(ui, tr("发送文件", "Send files"), caps.can_send, 24.0, pal, on_glass).clicked()
                    && caps.can_send
                {
                    pick_files_async();
                }
            });
        });
        ui.add_space(6.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);
        let picker_err = session.toolbar.file_picker_err.lock().unwrap().clone();
        if let Some(err) = picker_err {
            error_banner(ui, &err, pal, on_glass, || {
                *session.toolbar.file_picker_err.lock().unwrap() = None;
            });
            ui.add_space(4.0);
        }
        if jobs.is_empty() {
            let hint = if caps.can_drop && self.x11 {
                tr("拖入本机文件到窗口即可发送", "Drop local files onto this window to send")
            } else if caps.can_send {
                tr("点击「发送文件」选择本机文件", "Choose local files with Send files")
            } else if !window::input() {
                tr("只读会话无法发送文件", "File transfer is unavailable in a read-only session")
            } else {
                tr("文件传输通道连接中…", "Connecting file transfer channel…")
            };
            ui.label(egui::RichText::new(hint).size(12.0).color(pal.text2));
            return false;
        }

        egui::ScrollArea::vertical()
            .id_salt("rc_files_jobs")
            .max_height(260.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for job in &jobs {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let dot_col = match job.phase {
                            Phase::Completed => pal.green,
                            Phase::Reconnecting => pal.amber,
                            Phase::Failed => pal.red,
                            Phase::Cancelled => pal.text2,
                            _ => pal.slider_fill,
                        };
                        let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 3.5, dot_col);
                        ui.label(
                            egui::RichText::new(&job.title)
                                .size(12.0)
                                .strong()
                                .color(pal.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            match job.phase {
                                Phase::Preparing | Phase::Transferring | Phase::Reconnecting => {
                                    if let Some(h) = &handle
                                        && compact_pill_btn(ui, tr("取消", "Cancel"), pal, on_glass).clicked()
                                    {
                                        let _ = h.request(FileCommand::Cancel { job_id: job.job_id.clone() });
                                    }
                                }
                                Phase::Failed | Phase::Cancelled if job.can_retry => {
                                    if let Some(h) = &handle
                                        && compact_pill_btn(ui, tr("重试", "Retry"), pal, on_glass).clicked()
                                    {
                                        let _ = h.request(FileCommand::Retry { job_id: job.job_id.clone() });
                                    }
                                }
                                Phase::Completed => {
                                    if job.direction == Direction::Receive
                                        && let Some(dest) = job.primary_saved_path.as_ref().or(job.saved_dir.as_ref())
                                        && compact_pill_btn(ui, tr("打开", "Open"), pal, on_glass).clicked()
                                    {
                                        let _ = crate::files::open_containing_folder(dest);
                                    }
                                    let verb = match job.direction {
                                        Direction::Send => tr("已发送", "Sent"),
                                        Direction::Receive => tr("已接收", "Received"),
                                    };
                                    let done_meta = format!(
                                        "{verb} · {}",
                                        crate::files::format_bytes(job.bytes_total.max(job.bytes_done))
                                    );
                                    ui.label(egui::RichText::new(done_meta).size(11.0).color(pal.text2));
                                }
                                _ => {}
                            }
                        });
                    });
                    if job.phase == Phase::Completed {
                        continue;
                    }
                    let frac = if job.bytes_total > 0 {
                        (job.bytes_done as f32 / job.bytes_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let fill = match job.phase {
                        Phase::Reconnecting => pal.amber,
                        Phase::Failed => pal.red,
                        _ => pal.slider_fill,
                    };
                    let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
                    ui.painter().rect_filled(bar_rect, CornerRadius::same(2), pal.slider_track_for(on_glass));
                    if frac > 0.0 {
                        let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new((bar_rect.width() * frac).max(3.0).min(bar_rect.width()), 4.0));
                        ui.painter().rect_filled(fill_rect, CornerRadius::same(2), fill);
                    }
                    let (line, col) = match job.phase {
                        Phase::Preparing => (tr("准备中…", "Preparing…").into(), pal.text2),
                        Phase::Reconnecting => (crate::view::reconnecting_file_line(job), pal.amber),
                        Phase::Failed => (
                            job.error_message
                                .clone()
                                .unwrap_or_else(|| tr("传输失败", "Transfer failed").to_string()),
                            pal.red,
                        ),
                        Phase::Cancelled => (tr("已取消", "Canceled").to_string(), pal.text2),
                        _ => {
                            let mut s = job.progress_line();
                            if let Some(eta) = job.eta_secs {
                                s.push_str(&format!(" · ETA {eta}s"));
                            }
                            (s, pal.text2)
                        }
                    };
                    ui.label(egui::RichText::new(line).size(11.0).color(col));
                }
            });

        should_autoclose
    }

    fn popup_unlock(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        if !window::input() || window::detached() || !window::remote_can_unlock() {
            self.set_popup(None);
            return;
        }
        ui.label(egui::RichText::new(tr("解锁屏幕", "Unlock screen")).strong().size(13.0));
        ui.add_space(6.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(tr(
                "等待期间无法点击远程画面。也可以直接在被控设备上唤醒屏幕或解锁。",
                "The remote screen does not accept clicks while you wait. You can wake or unlock it on the device itself.",
            ))
            .size(11.5)
            .color(pal.text2),
        );
        ui.add_space(8.0);

        let frame = egui::Frame::NONE
            .fill(pal.input_bg_for(on_glass))
            .corner_radius(CornerRadius::same(8))
            .stroke(Stroke::new(1.0, pal.input_edge_for(on_glass)))
            .inner_margin(egui::Margin::symmetric(10, 6));
        let edit = frame
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.unlock_password)
                        .password(true)
                        .frame(egui::Frame::NONE)
                        .font(FontId::proportional(12.5))
                        .text_color(pal.text)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr("输入解锁密码", "Password")),
                )
            })
            .inner;
        if std::mem::take(&mut self.unlock_focus_pending) {
            edit.request_focus();
        }
        let submit_enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

        if let Some((ok, msg)) = window::unlock_feedback() {
            ui.add_space(6.0);
            let color = if ok { pal.green_fg } else { pal.red_fg };
            ui.label(egui::RichText::new(msg).size(12.0).color(color));
        }

        ui.add_space(8.0);
        let can_submit = !self.unlock_password.is_empty();
        let clicked = primary_pill_btn(ui, tr("解锁", "Unlock"), can_submit, 30.0, true, pal).clicked();
        if (clicked || submit_enter) && can_submit {
            let secret = std::mem::take(&mut self.unlock_password);
            window::submit_unlock_password(secret);
        }
    }

    fn popup_guide(&self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        ui.label(egui::RichText::new(tr("快捷键指南", "Shortcut Guide")).strong().size(13.0));
        ui.add_space(6.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);

        let host_mac = quality::host_mac();
        let keys = self.cached_hotkeys.unwrap_or_default();
        let hk_label = |a: HotkeyAction| {
            keys.get(a)
                .map_or_else(|| tr("已禁用", "Disabled").to_owned(), |h| h.label())
        };

        let swap = quality::current().effective_swap_ctrl_cmd();
        if host_mac {
            ui.label(
                egui::RichText::new(tr("按键对应（本机 → Mac）", "Keys (here → Mac)"))
                    .size(11.5)
                    .color(pal.text3),
            );
            ui.add_space(4.0);
            for (pc, mac) in mac_keys::key_map_for(swap) {
                keycap_row(ui, pc, mac, pal, on_glass);
            }
            ui.add_space(6.0);
            hsep(ui, pal.sep_for(on_glass));
            ui.add_space(6.0);
        }

        ui.label(egui::RichText::new(tr("常用快捷键", "Shortcuts")).size(11.5).color(pal.text3));
        ui.add_space(4.0);

        let last_row = if host_mac {
            let base = if swap { "Ctrl+Alt+Esc" } else { "Win+Alt+Esc" };
            let fq_hint = match keys.get(HotkeyAction::Sas) {
                Some(h) => format!("{base} {} {}", tr("或", "or"), h.label()),
                None => base.to_owned(),
            };
            (tr("强制退出应用", "Force Quit"), fq_hint)
        } else {
            (tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"), hk_label(HotkeyAction::Sas))
        };
        let shortcuts = [
            (tr("老板模式", "Boss mode"), hk_label(HotkeyAction::Boss)),
            (tr("全屏 / 退出全屏", "Toggle fullscreen"), hk_label(HotkeyAction::Fullscreen)),
            (tr("释放键鼠（切回本机）", "Release mouse & keyboard"), hk_label(HotkeyAction::Release)),
            (tr("切换游戏鼠标", "Toggle game mouse"), hk_label(HotkeyAction::GameMouse)),
            (tr("上一个标签页", "Previous tab"), hk_label(HotkeyAction::PrevTab)),
            (tr("下一个标签页", "Next tab"), hk_label(HotkeyAction::NextTab)),
            (tr("退出游戏鼠标", "Leave game mouse"), tr("长按 Esc", "Hold Esc").to_owned()),
            (tr("退出远程会话", "Close remote session"), hk_label(HotkeyAction::Quit)),
            (tr("切换远端显示器", "Switch remote display"), "Ctrl+Alt+Shift+←/→/1-9".to_owned()),
            last_row,
        ];
        for (lbl, key) in shortcuts {
            keycap_row(ui, lbl, &key, pal, on_glass);
        }

        ui.add_space(6.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);

        ui.label(egui::RichText::new(tr("操作提示", "Tips")).size(11.5).color(pal.text3));
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        if host_mac {
            let copy_tip = if swap {
                tr("复制粘贴照常按 Ctrl+C / Ctrl+V", "Copy and paste: Ctrl+C / Ctrl+V as usual")
            } else {
                tr(
                    "复制粘贴按 Super+C / Super+V（Ctrl / Cmd 未互换）",
                    "Copy and paste: Super+C / Super+V (Ctrl / Cmd not swapped)",
                )
            };
            ui.label(
                egui::RichText::new(format!("· {copy_tip}"))
                    .size(11.0)
                    .color(pal.text2),
            );
        }
        for tip in [
            tr("全屏：点击顶部白条展开工具栏，可左右拖动", "Fullscreen: click top pill to expand, drag to move"),
            tr("切回本机：窗口模式点窗外；释放后点画面恢复", "Switch back: click outside; click canvas to resume"),
        ] {
            ui.label(egui::RichText::new(format!("· {tip}")).size(11.0).color(pal.text2));
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    light: bool,
    bar_bg: Color32,
    pop_bg: Color32,
    capsule_bg: Color32,
    capsule_border: Color32,
    text: Color32,
    text2: Color32,
    text3: Color32,
    sep: Color32,
    glass_sep: Color32,
    hover: Color32,
    glass_hover: Color32,
    down: Color32,
    glass_down: Color32,
    open: Color32,
    glass_open: Color32,
    chip_bg: Color32,
    glass_chip_bg: Color32,
    chip_hover: Color32,
    glass_chip_hover: Color32,
    chip_edge: Color32,
    chip_on: Color32,
    chip_on_fg: Color32,
    slider_track: Color32,
    glass_slider_track: Color32,
    slider_fill: Color32,
    input_bg: Color32,
    glass_input_bg: Color32,
    input_edge: Color32,
    glass_input_edge: Color32,
    green: Color32,
    green_tint: Color32,
    glass_green_tint: Color32,
    green_fg: Color32,
    amber: Color32,
    amber_tint: Color32,
    glass_amber_tint: Color32,
    amber_fg: Color32,
    red: Color32,
    red_tint: Color32,
    glass_red_tint: Color32,
    red_fg: Color32,
    disc_bg: Color32,
    glass_disc_bg: Color32,
    disc_hover: Color32,
    disc_down: Color32,
    close_hover: Color32,
    close_down: Color32,
}

impl Palette {
    fn current() -> Self {
        if theme::viewer_light() {
            Self {
                light: true,
                bar_bg: Color32::from_rgb(0xf3, 0xf4, 0xf7),
                pop_bg: Color32::from_rgb(0xf7, 0xf8, 0xfb),
                capsule_bg: Color32::from_rgba_unmultiplied(0xf4, 0xf6, 0xfa, 238),
                capsule_border: Color32::from_rgba_unmultiplied(0x18, 0x1c, 0x24, 34),
                text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
                text2: Color32::from_rgb(0x4f, 0x52, 0x5c),
                text3: Color32::from_rgb(0x76, 0x79, 0x85),
                sep: Color32::from_rgb(0xdc, 0xdd, 0xe3),
                glass_sep: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                hover: Color32::from_rgb(0xe4, 0xe6, 0xed),
                glass_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                down: Color32::from_rgb(0xd9, 0xdc, 0xe4),
                glass_down: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                open: Color32::from_rgb(0xe1, 0xe4, 0xec),
                glass_open: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                chip_bg: Color32::from_rgb(0xed, 0xef, 0xf4),
                glass_chip_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                chip_hover: Color32::from_rgb(0xe2, 0xe5, 0xec),
                glass_chip_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
                chip_edge: Color32::from_rgb(0xd7, 0xda, 0xe3),
                chip_on: Color32::from_rgb(0x1d, 0x1d, 0x1f),
                chip_on_fg: Color32::WHITE,
                slider_track: Color32::from_rgb(0xd8, 0xdb, 0xe3),
                glass_slider_track: Color32::from_rgba_unmultiplied(0, 0, 0, 36),
                slider_fill: Color32::from_rgb(0x1d, 0x1d, 0x1f),
                input_bg: Color32::from_rgb(0xf1, 0xf3, 0xf7),
                glass_input_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 158),
                input_edge: Color32::from_rgb(0xd0, 0xd4, 0xde),
                glass_input_edge: Color32::from_rgba_unmultiplied(0, 0, 0, 36),
                green: Color32::from_rgb(0x28, 0xb4, 0x4c),
                green_tint: Color32::from_rgb(0xe3, 0xf6, 0xe8),
                glass_green_tint: Color32::from_rgba_unmultiplied(0x28, 0xb4, 0x4c, 36),
                green_fg: Color32::from_rgb(0x1e, 0x8e, 0x3e),
                amber: Color32::from_rgb(0xf0, 0x8c, 0x00),
                amber_tint: Color32::from_rgb(0xff, 0xf3, 0xde),
                glass_amber_tint: Color32::from_rgba_unmultiplied(0xf0, 0x8c, 0x00, 36),
                amber_fg: Color32::from_rgb(0xb8, 0x62, 0x00),
                red: Color32::from_rgb(0xff, 0x3b, 0x30),
                red_tint: Color32::from_rgb(0xfd, 0xeb, 0xec),
                glass_red_tint: Color32::from_rgba_unmultiplied(0xff, 0x3b, 0x30, 36),
                red_fg: Color32::from_rgb(0xd9, 0x2d, 0x20),
                disc_bg: Color32::from_rgb(0xfd, 0xeb, 0xec),
                glass_disc_bg: Color32::from_rgba_unmultiplied(0xff, 0x3b, 0x30, 38),
                disc_hover: Color32::from_rgb(0xff, 0x3b, 0x30),
                disc_down: Color32::from_rgb(0xd7, 0x32, 0x28),
                close_hover: Color32::from_rgb(0xc4, 0x2b, 0x1c),
                close_down: Color32::from_rgb(0xa8, 0x2a, 0x1c),
            }
        } else {
            Self {
                light: false,
                bar_bg: Color32::from_rgb(0x1b, 0x1d, 0x24),
                pop_bg: Color32::from_rgb(0x22, 0x25, 0x2e),
                capsule_bg: Color32::from_rgba_unmultiplied(0x1b, 0x1d, 0x26, 236),
                capsule_border: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 34),
                text: Color32::from_rgb(0xf5, 0xf5, 0xf7),
                text2: Color32::from_rgb(0xb4, 0xb8, 0xc4),
                text3: Color32::from_rgb(0x82, 0x86, 0x94),
                sep: Color32::from_rgb(0x32, 0x35, 0x40),
                glass_sep: Color32::from_rgba_unmultiplied(255, 255, 255, 31),
                hover: Color32::from_rgb(0x2e, 0x31, 0x3c),
                glass_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                down: Color32::from_rgb(0x25, 0x27, 0x30),
                glass_down: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                open: Color32::from_rgb(0x31, 0x34, 0x40),
                glass_open: Color32::from_rgba_unmultiplied(255, 255, 255, 41),
                chip_bg: Color32::from_rgb(0x31, 0x34, 0x3f),
                glass_chip_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 23),
                chip_hover: Color32::from_rgb(0x3c, 0x40, 0x4d),
                glass_chip_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 41),
                chip_edge: Color32::from_rgb(0x42, 0x46, 0x54),
                chip_on: Color32::from_rgb(0xf5, 0xf5, 0xf7),
                chip_on_fg: Color32::from_rgb(0x14, 0x15, 0x19),
                slider_track: Color32::from_rgb(0x3d, 0x40, 0x4d),
                glass_slider_track: Color32::from_rgba_unmultiplied(255, 255, 255, 46),
                slider_fill: Color32::from_rgb(0xf5, 0xf5, 0xf7),
                input_bg: Color32::from_rgb(0x1a, 0x1c, 0x23),
                glass_input_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 72),
                input_edge: Color32::from_rgb(0x3c, 0x3f, 0x4c),
                glass_input_edge: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                green: Color32::from_rgb(0x30, 0xd1, 0x58),
                green_tint: Color32::from_rgb(0x1f, 0x38, 0x29),
                glass_green_tint: Color32::from_rgba_unmultiplied(0x30, 0xd1, 0x58, 44),
                green_fg: Color32::from_rgb(0x6e, 0xe5, 0x9a),
                amber: Color32::from_rgb(0xff, 0xb3, 0x40),
                amber_tint: Color32::from_rgb(0x3c, 0x30, 0x1c),
                glass_amber_tint: Color32::from_rgba_unmultiplied(0xff, 0xb3, 0x40, 44),
                amber_fg: Color32::from_rgb(0xff, 0xc8, 0x65),
                red: Color32::from_rgb(0xff, 0x45, 0x3a),
                red_tint: Color32::from_rgb(0x3f, 0x23, 0x27),
                glass_red_tint: Color32::from_rgba_unmultiplied(0xff, 0x45, 0x3a, 52),
                red_fg: Color32::from_rgb(0xff, 0x75, 0x6c),
                disc_bg: Color32::from_rgb(0x3c, 0x23, 0x27),
                glass_disc_bg: Color32::from_rgba_unmultiplied(0xff, 0x45, 0x3a, 61),
                disc_hover: Color32::from_rgb(0xff, 0x45, 0x3a),
                disc_down: Color32::from_rgb(0xd7, 0x3a, 0x30),
                close_hover: Color32::from_rgb(0xc4, 0x2b, 0x1c),
                close_down: Color32::from_rgb(0xa8, 0x2a, 0x1c),
            }
        }
    }

    fn hover_for(self, g: bool) -> Color32 { if g { self.glass_hover } else { self.hover } }
    fn down_for(self, g: bool) -> Color32 { if g { self.glass_down } else { self.down } }
    fn open_for(self, g: bool) -> Color32 { if g { self.glass_open } else { self.open } }
    fn sep_for(self, g: bool) -> Color32 { if g { self.glass_sep } else { self.sep } }
    fn chip_bg_for(self, g: bool) -> Color32 { if g { self.glass_chip_bg } else { self.chip_bg } }
    fn chip_hover_for(self, g: bool) -> Color32 { if g { self.glass_chip_hover } else { self.chip_hover } }
    fn disc_bg_for(self, g: bool) -> Color32 { if g { self.glass_disc_bg } else { self.disc_bg } }
    fn slider_track_for(self, g: bool) -> Color32 { if g { self.glass_slider_track } else { self.slider_track } }
    fn input_bg_for(self, g: bool) -> Color32 { if g { self.glass_input_bg } else { self.input_bg } }
    fn input_edge_for(self, g: bool) -> Color32 { if g { self.glass_input_edge } else { self.input_edge } }
    fn green_tint_for(self, g: bool) -> Color32 { if g { self.glass_green_tint } else { self.green_tint } }
    fn amber_tint_for(self, g: bool) -> Color32 { if g { self.glass_amber_tint } else { self.amber_tint } }
    fn red_tint_for(self, g: bool) -> Color32 { if g { self.glass_red_tint } else { self.red_tint } }

    fn glass_shadow(self) -> Shadow {
        Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: if self.light {
                Color32::from_rgba_unmultiplied(0x18, 0x1c, 0x24, 38)
            } else {
                Color32::from_rgba_unmultiplied(0, 0, 0, 95)
            },
        }
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

pub(super) fn disconnect_label() -> &'static str {
    if window::detached() {
        tr("关闭窗口", "Close window")
    } else {
        tr("断开连接", "Disconnect")
    }
}

fn status_chip_text(fullscreen: bool) -> Option<&'static str> {
    if window::input() && !window::captured() {
        Some(if fullscreen {
            tr("已释放", "Released")
        } else {
            tr("键鼠已释放，点画面继续", "Input released — click screen to resume")
        })
    } else if window::game_mouse::active() {
        Some(tr("游戏鼠标", "Game Mouse"))
    } else {
        None
    }
}

fn control_width(p: &egui::Painter, info: &Info, fullscreen: bool) -> f32 {
    let badge = 32.0 + stable_badge_text_width(p, badge_display_text(info, fullscreen), FontId::proportional(12.0));
    let icons = bar_icons(window::detached(), fullscreen).count() as f32;
    let status = status_chip_text(fullscreen).map_or(0.0, |label| {
        22.0 + p.layout_no_wrap(label.to_owned(), FontId::proportional(11.0), Color32::WHITE).size().x
    });
    badge + 13.0 + icons * ICON_W + (icons - 1.0) * 2.0 + status
}

/// Compact badge text in full-screen when healthy (e.g. "3 ms" instead of "局域网直连 · 3 ms").
fn badge_display_text(info: &Info, fullscreen: bool) -> &str {
    if let Some(closed) = info.closed.as_deref().filter(|s| !s.is_empty()) {
        return closed;
    }
    if info.badge.is_empty() {
        return tr("连接中", "Connecting");
    }
    if fullscreen && info.tone == Tone::Good && !info.hold {
        info.badge.rsplit_once(" · ").map_or(info.badge.as_str(), |(_, tail)| tail)
    } else {
        info.badge.as_str()
    }
}

/// Reserves at least 3-digit latency width ("888 ms") so the top bar does not
/// jump horizontally when RTT fluctuates across "<1 ms" and 1/2/3 digits.
fn stable_badge_text_width(painter: &egui::Painter, text: &str, font: FontId) -> f32 {
    let mut w = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x;
    if let Some(sample) = crate::viewer_menu::badge_width_sample(text) {
        w = w.max(painter.layout_no_wrap(sample, font, Color32::WHITE).size().x);
    }
    w.ceil()
}

fn single_line(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = max_width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

fn icon_tooltip(icon: BarIcon, privacy_screen: bool) -> String {
    let host_mac = quality::host_mac();
    match icon {
        BarIcon::Monitor => {
            let (current, count) = window::monitors();
            if count == 0 {
                tr("屏幕：无可用屏幕", "Displays: none available").into()
            } else if window::detached() {
                if is_en() {
                    format!("Display {}/{count} (switch display for this window)", current + 1)
                } else {
                    format!("屏幕 {}/{count}（切换此窗口显示的屏幕）", current + 1)
                }
            } else if host_mac {
                if is_en() {
                    format!("Display {}/{count} (switch, pull windows)", current + 1)
                } else {
                    format!("屏幕 {}/{count}（切屏、拉窗口）", current + 1)
                }
            } else if is_en() {
                format!("Display {}/{count} (switch, virtual displays)", current + 1)
            } else {
                format!("屏幕 {}/{count}（切屏、虚拟屏）", current + 1)
            }
        }
        BarIcon::Quality => tr("画面：分辨率、帧率、码率", "Display: resolution, frame rate, bitrate").into(),
        BarIcon::Audio => {
            let main = if audio::viewer_enabled() {
                tr("声音：点开调音量，右键静音", "Audio: click for settings, right-click to mute")
            } else {
                tr("声音：已静音（点开设置，右键恢复）", "Audio: muted (click for settings, right-click to unmute)")
            };
            if audio::host_muted() {
                if is_en() {
                    format!("{main} · Host speakers muted")
                } else {
                    format!("{main} · 对方扬声器已静音")
                }
            } else {
                main.into()
            }
        }
        BarIcon::Files => tr("文件传输", "File transfer").into(),
        BarIcon::More => {
            if window::detached() {
                if host_mac {
                    tr("更多：Mac 快捷键、终端、指南", "More: Mac shortcuts, terminal, guide").into()
                } else {
                    tr("更多：Ctrl+Alt+Del、终端、指南", "More: Ctrl+Alt+Del, terminal, guide").into()
                }
            } else {
                let base = if host_mac {
                    tr(
                        "更多：隐私屏、锁屏、Mac 快捷键、终端",
                        "More: privacy screen, auto-lock, Mac shortcuts, terminal",
                    )
                } else {
                    tr(
                        "更多：隐私屏、锁屏、Ctrl+Alt+Del、终端",
                        "More: privacy screen, auto-lock, Ctrl+Alt+Del, terminal",
                    )
                };
                if privacy_screen {
                    if is_en() {
                        if !host_mac && window::privacy_physical() {
                            format!("Privacy screen ON (physical display off) · {base}")
                        } else {
                            format!("Privacy screen ON · {base}")
                        }
                    } else {
                        format!("隐私屏已开启 · {base}")
                    }
                } else {
                    base.into()
                }
            }
        }
        BarIcon::Dock => tr("返回原窗口", "Return to original window").into(),
        BarIcon::Pin(false) => tr("置顶窗口", "Keep window on top").into(),
        BarIcon::Pin(true) => tr("取消置顶", "Stop keeping window on top").into(),
        BarIcon::Fullscreen(true) => tr("退出全屏", "Exit full screen").into(),
        BarIcon::Fullscreen(false) => tr("全屏", "Full screen").into(),
    }
}

/// Icon-only toolbar button drawn with 16x16 vector paths.
fn icon_btn(
    ui: &mut egui::Ui,
    icon: BarIcon,
    x11: bool,
    active: bool,
    fullscreen: bool,
    on_glass: bool,
    privacy_screen: bool,
    pal: Palette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ICON_W, ICON_H), icon.sense(x11));
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let rad = CornerRadius::same((ICON_H * 0.5).round() as u8);

    let pin_on = icon == BarIcon::Pin(true);
    let fill = if pin_on {
        let a = if down {
            if pal.light { 62 } else { 88 }
        } else if hot {
            if pal.light { 48 } else { 72 }
        } else if pal.light {
            36
        } else {
            56
        };
        let (r, g, b) = if pal.light { (0x16, 0x7b, 0xe8) } else { (0x34, 0x84, 0xe0) };
        Some(Color32::from_rgba_unmultiplied(r, g, b, a))
    } else if down {
        Some(pal.down_for(on_glass))
    } else if hot {
        Some(pal.hover_for(on_glass))
    } else if active {
        Some(pal.open_for(on_glass))
    } else {
        None
    };

    let p = ui.painter();
    if let Some(fill) = fill {
        p.rect_filled(rect, rad, fill);
    }

    let color = if pin_on {
        if pal.light { Color32::from_rgb(0x16, 0x7b, 0xe8) } else { Color32::from_rgb(0x6b, 0xb0, 0xff) }
    } else if icon == BarIcon::More && privacy_screen {
        pal.green
    } else if hot || active {
        pal.text
    } else {
        pal.text2
    };

    let ox = rect.center().x - 8.0;
    let oy = rect.center().y - 8.0;
    let pt = |x: f32, y: f32| Pos2::new(ox + x, oy + y);
    let stroke = Stroke::new(1.5, color);
    let poly = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    };
    let frame = |l: f32, t: f32, r: f32, b: f32| {
        poly(&[(l, t), (r, t), (r, b), (l, b), (l, t)]);
    };

    match icon {
        BarIcon::Dock => {
            frame(1.5, 3.0, 14.5, 13.0);
            poly(&[(10.8, 6.0), (6.0, 10.0), (6.0, 6.7)]);
            poly(&[(6.0, 10.0), (9.8, 10.0)]);
        }
        BarIcon::Monitor => {
            frame(1.8, 2.8, 14.2, 10.8);
            poly(&[(8.0, 10.8), (8.0, 13.5)]);
            poly(&[(5.5, 13.5), (10.5, 13.5)]);
        }
        BarIcon::Quality => {
            for (y, k) in [(4.0, 10.5), (8.0, 5.0), (12.0, 9.0)] {
                poly(&[(1.5, y), (k - 1.8, y)]);
                poly(&[(k + 1.8, y), (14.5, y)]);
                frame(k - 1.8, y - 1.8, k + 1.8, y + 1.8);
            }
        }
        BarIcon::Audio => {
            poly(&[(2.2, 6.2), (4.6, 6.2), (8.0, 3.2), (8.0, 12.8), (4.6, 9.8), (2.2, 9.8), (2.2, 6.2)]);
            if audio::viewer_enabled() {
                poly(&[(10.2, 5.8), (11.2, 8.0), (10.2, 10.2)]);
                poly(&[(12.2, 3.8), (13.8, 8.0), (12.2, 12.2)]);
            } else {
                poly(&[(10.2, 6.0), (13.8, 10.0)]);
                poly(&[(13.8, 6.0), (10.2, 10.0)]);
            }
            if audio::host_muted() {
                let rim_col = fill.unwrap_or(if fullscreen { pal.capsule_bg } else { pal.bar_bg });
                let dot_pos = pt(13.8, 2.2);
                p.circle(dot_pos, 2.4, pal.amber, Stroke::new(1.0, rim_col));
            }
        }
        BarIcon::Files => {
            poly(&[(8.0, 2.5), (8.0, 10.2)]);
            poly(&[(5.2, 5.3), (8.0, 2.5), (10.8, 5.3)]);
            poly(&[(2.8, 10.5), (2.8, 13.2), (13.2, 13.2), (13.2, 10.5)]);
            if window::current_instance().toolbar.file_jobs.lock().unwrap().active() {
                p.circle_filled(Pos2::new(rect.right() - 5.0, rect.top() + 5.0), 3.0, pal.green);
            }
        }
        BarIcon::More => {
            for x in [3.0, 8.0, 13.0] {
                p.circle_filled(pt(x, 8.0), 1.25, color);
            }
            if privacy_screen {
                p.circle_filled(Pos2::new(rect.right() - 5.0, rect.top() + 5.0), 3.0, pal.green);
            }
        }
        BarIcon::Pin(pinned) => {
            // Geometric pushpin matching the sibling toolbar icons (`stroke = 1.5`):
            // 45° outline when unpinned, upright 0° solid fill when pinned.
            let (cos_a, sin_a) = if pinned {
                (1.0_f32, 0.0_f32)
            } else {
                let f = std::f32::consts::FRAC_1_SQRT_2;
                (f, f)
            };
            let m = |u: f32, v: f32| pt(8.0 + u * cos_a - v * sin_a, 8.0 + u * sin_a + v * cos_a);
            if pinned {
                // Two overlapping convex trapezoids matching the exact same silhouette.
                let edge = Stroke::new(1.35, color);
                let head = vec![m(-2.9, -5.2), m(2.9, -5.2), m(2.3, -0.7), m(-2.3, -0.7)];
                let collar = vec![m(-2.3, -1.1), m(2.3, -1.1), m(4.6, 1.5), m(-4.6, 1.5)];
                p.add(Shape::convex_polygon(head, color, edge));
                p.add(Shape::convex_polygon(collar, color, edge));
            } else {
                let body = vec![
                    m(-2.9, -5.2),
                    m(2.9, -5.2),
                    m(2.3, -0.9),
                    m(4.6, 1.5),
                    m(-4.6, 1.5),
                    m(-2.3, -0.9),
                    m(-2.9, -5.2),
                ];
                p.add(Shape::line(body, stroke));
            }
            p.line_segment([m(0.0, 1.5), m(0.0, 5.7)], stroke);
        }
        BarIcon::Fullscreen(true) => {
            poly(&[(6.0, 2.5), (6.0, 6.0), (2.5, 6.0)]);
            poly(&[(10.0, 2.5), (10.0, 6.0), (13.5, 6.0)]);
            poly(&[(13.5, 10.0), (10.0, 10.0), (10.0, 13.5)]);
            poly(&[(2.5, 10.0), (6.0, 10.0), (6.0, 13.5)]);
        }
        BarIcon::Fullscreen(false) => {
            poly(&[(2.5, 6.0), (2.5, 2.5), (6.0, 2.5)]);
            poly(&[(10.0, 2.5), (13.5, 2.5), (13.5, 6.0)]);
            poly(&[(13.5, 10.0), (13.5, 13.5), (10.0, 13.5)]);
            poly(&[(6.0, 13.5), (2.5, 13.5), (2.5, 10.0)]);
        }
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 46px-wide pixel-snapped vector caption button matching Windows & lobby chrome.rs.
fn caption_btn(ui: &mut egui::Ui, rect: Rect, kind: CapBtn, maxed: bool, pal: Palette) -> egui::Response {
    let id = Id::new(("rc_cap_btn", kind as u8));
    let resp = ui.interact(rect, id, Sense::click());
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let close = kind == CapBtn::Close;
    let p = ui.painter();

    if hot {
        let bg = match (close, down) {
            (true, false) => pal.close_hover,
            (true, true) => pal.close_down,
            (false, false) => pal.hover,
            (false, true) => pal.down,
        };
        p.rect_filled(rect, CornerRadius::ZERO, bg);
    }

    let fg = if hot && close {
        Color32::WHITE
    } else if hot {
        pal.text
    } else {
        pal.text2
    };

    let ppp = ui.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let half = 0.5 / ppp;
    let c = Pos2::new(snap(rect.center().x) + half, snap(rect.center().y) + half);
    let s = snap(5.0);
    let stroke = Stroke::new(1.1, fg);

    match kind {
        CapBtn::Min => {
            p.line_segment([c - vec2(s, 0.0), c + vec2(s, 0.0)], stroke);
        }
        CapBtn::Max if maxed => {
            let o = snap(2.0);
            let front = Rect::from_min_max(c + vec2(-s, -s + o), c + vec2(s - o, s));
            p.rect_stroke(front, 0.0, stroke, StrokeKind::Middle);
            p.add(Shape::line(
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
        CapBtn::Max => {
            let sq = Rect::from_center_size(c, vec2(s * 2.0, s * 2.0));
            p.rect_stroke(sq, 0.0, stroke, StrokeKind::Middle);
        }
        CapBtn::Close => {
            p.line_segment([c + vec2(-s, -s), c + vec2(s, s)], stroke);
            p.line_segment([c + vec2(s, -s), c + vec2(-s, s)], stroke);
        }
    }
    resp
}

/// Pill-style chip button (`rounding = CHIP_H / 2`, borderless on glass).
fn chip_btn(ui: &mut egui::Ui, label: &str, on: bool, pal: Palette, on_glass: bool) -> egui::Response {
    let font = FontId::proportional(11.5);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.text).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w + 20.0, CHIP_H), Sense::click());
    let hot = resp.hovered();
    let rad = CornerRadius::same((CHIP_H * 0.5).round() as u8);
    let (bg, fg, stroke) = if on {
        (pal.chip_on, pal.chip_on_fg, Stroke::NONE)
    } else if on_glass {
        (
            if hot { pal.glass_chip_hover } else { pal.glass_chip_bg },
            pal.text,
            Stroke::NONE,
        )
    } else {
        (
            if hot { pal.chip_hover } else { pal.chip_bg },
            pal.text,
            Stroke::new(1.0, pal.chip_edge),
        )
    };
    let p = ui.painter();
    p.rect(rect, rad, bg, stroke, StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn popup_frame(pal: Palette, glass: bool, margin: i8) -> egui::Frame {
    egui::Frame::NONE
        .fill(if glass { Color32::TRANSPARENT } else { pal.pop_bg })
        .corner_radius(CornerRadius::same(POPUP_RADIUS as u8))
        .stroke(if glass { Stroke::NONE } else { Stroke::new(1.0, pal.capsule_border) })
        .shadow(pal.glass_shadow())
        .inner_margin(egui::Margin::same(margin))
}

fn primary_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    height: f32,
    wide: bool,
    pal: Palette,
) -> egui::Response {
    let font = FontId::proportional(if wide { 12.5 } else { 12.0 });
    let w = if wide {
        ui.available_width()
    } else {
        ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x + 26.0
    };
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, height),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let bg = if !enabled {
        pal.chip_on.gamma_multiply(0.38)
    } else if resp.is_pointer_button_down_on() {
        pal.chip_on.gamma_multiply(0.82)
    } else if resp.hovered() {
        pal.chip_on.gamma_multiply(0.92)
    } else {
        pal.chip_on
    };
    let fg = if enabled { pal.chip_on_fg } else { pal.chip_on_fg.gamma_multiply(0.6) };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((height * 0.5).round() as u8), bg);
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn ghost_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    height: f32,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    let font = FontId::proportional(12.0);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.text2).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w + 22.0, height), Sense::click());
    let bg = if resp.is_pointer_button_down_on() {
        Some(pal.down_for(on_glass))
    } else if resp.hovered() {
        Some(pal.hover_for(on_glass))
    } else {
        None
    };
    let p = ui.painter();
    if let Some(bg) = bg {
        p.rect_filled(rect, CornerRadius::same((height * 0.5).round() as u8), bg);
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        if resp.hovered() { pal.text } else { pal.text2 },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn glass_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    height: f32,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    let font = FontId::proportional(11.5);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.text).size().x;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(text_w + 18.0, height),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let bg = if !enabled {
        pal.chip_bg_for(on_glass).gamma_multiply(0.55)
    } else if resp.is_pointer_button_down_on() {
        pal.down_for(on_glass)
    } else if resp.hovered() {
        pal.chip_hover_for(on_glass)
    } else {
        pal.chip_bg_for(on_glass)
    };
    let fg = if enabled { pal.text } else { pal.text3 };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((height * 0.5).round() as u8), bg);
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn compact_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    glass_pill_btn(ui, label, true, 20.0, pal, on_glass)
}

/// Custom-painted Apple volume slider row: label | 4pt rounded track + active fill + crisp thumb | `{pct}%`.
#[allow(clippy::too_many_arguments)]
fn slider_row(
    ui: &mut egui::Ui,
    id: Id,
    label_w: f32,
    label: &str,
    value: &mut u8,
    amber_at_zero: bool,
    pal: Palette,
    on_glass: bool,
) -> (bool, bool) {
    let row_h = 30.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
    let cy = rect.center().y;
    let p = ui.painter();

    p.text(
        Pos2::new(rect.left(), cy),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        pal.text2,
    );

    let val_w = 38.0;
    let track_l = rect.left() + label_w + 6.0;
    let track_r = (rect.right() - val_w - 10.0).max(track_l + 40.0);
    let hit_rect = Rect::from_min_max(
        Pos2::new(track_l - 6.0, rect.top() + 2.0),
        Pos2::new(track_r + 6.0, rect.bottom() - 2.0),
    );
    let resp = ui
        .interact(hit_rect, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let frac = ((pos.x - track_l) / (track_r - track_l)).clamp(0.0, 1.0);
        let next = (frac * 100.0).round() as u8;
        if next != *value {
            *value = next;
            changed = true;
        }
    }
    let done = resp.drag_stopped() || resp.clicked();

    let pct = (*value).min(100);
    let frac = f32::from(pct) / 100.0;
    let knob_x = track_l + (track_r - track_l) * frac;
    let track_rect = Rect::from_min_max(Pos2::new(track_l, cy - 2.0), Pos2::new(track_r, cy + 2.0));
    p.rect_filled(track_rect, CornerRadius::same(2), pal.slider_track_for(on_glass));
    if knob_x > track_l + 0.5 {
        let fill_rect = Rect::from_min_max(Pos2::new(track_l, cy - 2.0), Pos2::new(knob_x, cy + 2.0));
        p.rect_filled(fill_rect, CornerRadius::same(2), pal.slider_fill.gamma_multiply(0.92));
    }

    let active = resp.hovered() || resp.dragged();
    let knob_r = if active { 7.0 } else { 6.0 };
    let host_muted = amber_at_zero && pct == 0;
    let knob_fill = if host_muted { pal.amber } else { Color32::WHITE };
    p.circle_filled(
        Pos2::new(knob_x, cy + 0.9),
        knob_r,
        Color32::from_rgba_unmultiplied(0, 0, 0, if pal.light { 38 } else { 72 }),
    );
    let rim = if pal.light {
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 0, 0, 42))
    } else {
        Stroke::NONE
    };
    p.circle(Pos2::new(knob_x, cy), knob_r, knob_fill, rim);

    let val_col = if host_muted {
        pal.amber_fg
    } else if pct > 0 {
        pal.text
    } else {
        pal.text2
    };
    p.text(
        Pos2::new(rect.right(), cy),
        Align2::RIGHT_CENTER,
        format!("{pct}%"),
        FontId::proportional(12.0),
        val_col,
    );

    (changed, done)
}

fn numeric_input(
    ui: &mut egui::Ui,
    buf: &mut String,
    max_len: usize,
    width: f32,
    pal: Palette,
    on_glass: bool,
) {
    let frame = egui::Frame::NONE
        .fill(pal.input_bg_for(on_glass))
        .corner_radius(CornerRadius::same(8))
        .stroke(Stroke::new(1.0, pal.input_edge_for(on_glass)))
        .inner_margin(egui::Margin::symmetric(8, 4));
    frame.show(ui, |ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(buf)
                .desired_width(width - 16.0)
                .frame(egui::Frame::NONE)
                .font(FontId::proportional(12.0))
                .text_color(pal.text)
                .horizontal_align(Align::Center),
        );
        if resp.changed() {
            buf.retain(|c| c.is_ascii_digit());
            if buf.len() > max_len {
                buf.truncate(max_len);
            }
        }
    });
}

fn error_banner(
    ui: &mut egui::Ui,
    err: &str,
    pal: Palette,
    on_glass: bool,
    on_dismiss: impl FnOnce(),
) {
    let frame = egui::Frame::NONE
        .fill(pal.red_tint_for(on_glass))
        .corner_radius(CornerRadius::same(8))
        .stroke(Stroke::new(1.0, pal.red.gamma_multiply(0.45)))
        .inner_margin(egui::Margin::symmetric(10, 6));
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(err).size(11.5).color(pal.red_fg));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(6), pal.disc_bg_for(on_glass));
                }
                paint_action_icon(ui.painter(), r.center(), ActionIcon::Close, pal.red_fg);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    on_dismiss();
                }
            });
        });
    });
}

fn paint_chevron_right(p: &egui::Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    p.add(Shape::line(
        vec![
            Pos2::new(c.x - 2.0, c.y - 4.0),
            Pos2::new(c.x + 2.0, c.y),
            Pos2::new(c.x - 2.0, c.y + 4.0),
        ],
        stroke,
    ));
}

fn keycap_row(
    ui: &mut egui::Ui,
    label: &str,
    keys: &str,
    pal: Palette,
    on_glass: bool,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    let p = ui.painter();
    let kf = FontId::proportional(10.5);
    let kw = p.layout_no_wrap(keys.to_owned(), kf.clone(), pal.text2).size().x + 12.0;
    let kr = Rect::from_min_size(Pos2::new(rect.right() - 6.0 - kw, rect.center().y - 10.0), Vec2::new(kw, 20.0));
    p.rect_filled(kr, CornerRadius::same(6), pal.chip_bg_for(on_glass));
    p.text(kr.center(), Align2::CENTER_CENTER, keys, kf, pal.text2);

    let max_w = (kr.left() - rect.left() - 14.0).max(20.0);
    let g = single_line(p, label, FontId::proportional(12.0), pal.text, max_w);
    p.galley(Pos2::new(rect.left() + 6.0, rect.center().y - g.size().y * 0.5), g, pal.text);
}

/// 14x14 vector icons for popup rows, matching Windows `toolbar/monitor.rs::paint_action_icon`.
fn paint_action_icon(p: &egui::Painter, center: Pos2, kind: ActionIcon, color: Color32) {
    let ox = center.x - 7.0;
    let oy = center.y - 7.0;
    let pt = |x: f32, y: f32| Pos2::new(ox + x, oy + y);
    let stroke = Stroke::new(1.4, color);
    let ln = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    };
    match kind {
        ActionIcon::Popout => {
            let pstroke = Stroke::new(1.35, color);
            let pln = |pts: &[(f32, f32)]| {
                p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), pstroke));
            };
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
        ActionIcon::PullWindow => {
            ln(&[(2.0, 2.5), (12.0, 2.5), (12.0, 11.5), (2.0, 11.5), (2.0, 2.5)]);
            ln(&[(2.0, 5.2), (12.0, 5.2)]);
            ln(&[(8.8, 7.2), (5.4, 9.6)]);
            ln(&[(5.4, 7.2), (5.4, 9.6), (7.8, 9.6)]);
        }
        ActionIcon::Close => {
            ln(&[(3.5, 3.5), (10.5, 10.5)]);
            ln(&[(10.5, 3.5), (3.5, 10.5)]);
        }
        ActionIcon::GameMouse => {
            ln(&[(7.0, 1.0), (7.0, 5.0)]);
            ln(&[(7.0, 9.0), (7.0, 13.0)]);
            ln(&[(1.0, 7.0), (5.0, 7.0)]);
            ln(&[(9.0, 7.0), (13.0, 7.0)]);
        }
        ActionIcon::SendSas => {
            ln(&[(1.5, 3.5), (12.5, 3.5), (12.5, 10.5), (1.5, 10.5), (1.5, 3.5)]);
            p.circle_filled(pt(3.8, 7.0), 0.75, color);
            p.circle_filled(pt(6.0, 7.0), 0.75, color);
            ln(&[(8.2, 7.0), (10.5, 7.0)]);
        }
        ActionIcon::ForceQuit => {
            ln(&[
                (4.8, 1.5),
                (9.2, 1.5),
                (12.5, 4.8),
                (12.5, 9.2),
                (9.2, 12.5),
                (4.8, 12.5),
                (1.5, 9.2),
                (1.5, 4.8),
                (4.8, 1.5),
            ]);
            ln(&[(5.0, 5.0), (9.0, 9.0)]);
            ln(&[(9.0, 5.0), (5.0, 9.0)]);
        }
        ActionIcon::Release => {
            ln(&[
                (3.2, 2.0),
                (3.2, 11.2),
                (5.8, 8.8),
                (8.2, 12.2),
                (9.8, 11.2),
                (7.4, 7.8),
                (10.8, 7.8),
                (3.2, 2.0),
            ]);
        }
        ActionIcon::Terminal => {
            ln(&[(1.5, 2.5), (12.5, 2.5), (12.5, 11.5), (1.5, 11.5), (1.5, 2.5)]);
            ln(&[(3.8, 5.5), (6.0, 7.2), (3.8, 8.9)]);
            ln(&[(7.2, 9.2), (10.2, 9.2)]);
        }
        ActionIcon::Privacy => {
            ln(&[
                (7.0, 1.5),
                (12.0, 3.3),
                (12.0, 7.2),
                (10.3, 10.6),
                (7.0, 12.6),
                (3.7, 10.6),
                (2.0, 7.2),
                (2.0, 3.3),
                (7.0, 1.5),
            ]);
            ln(&[(4.5, 4.5), (9.5, 9.5)]);
        }
        ActionIcon::Guide => {
            ln(&[(1.8, 3.0), (6.4, 3.8), (6.4, 11.4), (1.8, 10.6), (1.8, 3.0)]);
            ln(&[(12.2, 3.0), (7.6, 3.8), (7.6, 11.4), (12.2, 10.6), (12.2, 3.0)]);
        }
        ActionIcon::Minimize => {
            p.rect_stroke(
                Rect::from_min_max(pt(1.8, 1.8), pt(12.2, 12.2)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Middle,
            );
            let ppp = p.ctx().pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let bar_h = (1.8 * ppp).round().max(1.0) / ppp;
            let y0 = snap(center.y - bar_h * 0.5);
            p.rect_filled(
                Rect::from_min_max(Pos2::new(pt(4.3, 0.0).x, y0), Pos2::new(pt(9.7, 0.0).x, y0 + bar_h)),
                CornerRadius::same(1),
                color,
            );
        }
        ActionIcon::Disconnect => {
            ln(&[(6.5, 2.2), (2.8, 2.2), (2.8, 11.8), (6.5, 11.8)]);
            ln(&[(6.2, 7.0), (11.5, 7.0)]);
            ln(&[(9.2, 4.5), (11.6, 7.0), (9.2, 9.5)]);
        }
    }
}

fn pill_chip(ui: &mut egui::Ui, label: &str, bg: Color32, fg: Color32) {
    let font = FontId::proportional(11.0);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), fg).size().x;
    let h = 20.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(text_w + 14.0, h), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
}

fn sep(ui: &mut egui::Ui, color: Color32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, color));
}

fn hsep(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_hover_state_clears_after_drag_end() {
        let mut toolbar = ToolbarUi::new(true);
        assert!(!toolbar.drop_hovered);
        toolbar.set_drop_hovered(true);
        assert!(toolbar.drop_hovered);
        toolbar.set_drop_hovered(false);
        assert!(!toolbar.drop_hovered);
    }

    #[test]
    fn dismiss_closes_tab_context_menu() {
        let mut toolbar = ToolbarUi::new(true);
        toolbar.tabs.menu_open = true;
        assert!(toolbar.has_popup());
        let (closed, collapsed) = toolbar.dismiss(Instant::now(), false);
        assert!(closed);
        assert!(!collapsed);
        assert!(!toolbar.has_popup());
    }

    #[test]
    fn autoclose_requires_fresh_activity_not_reopened_history() {
        use crate::files::{Direction, Phase, TransferJobSnapshot};
        let job = |phase| TransferJobSnapshot {
            job_id: "file".into(), peer_id: "peer".into(), direction: Direction::Send, phase,
            title: "file".into(), files_done: 0, files_total: 1, bytes_done: 0, bytes_total: 1,
            speed_bps: 0.0, eta_secs: None, primary_saved_path: None, saved_file_paths: None,
            saved_dir: None, error_message: None, can_retry: false, can_cancel: false, updated_at_ms: 0,
        };
        let mut files = FileJobs::default();
        files.update(vec![job(Phase::Preparing)]);
        files.update(vec![job(Phase::Completed)]); // both before the next paint
        assert!(files.should_autoclose());
        files.begin_view();
        files.update(vec![job(Phase::Completed)]);
        assert!(!files.should_autoclose());
        files.update(vec![job(Phase::Reconnecting)]);
        files.begin_view();
        assert!(!files.should_autoclose());
        files.update(vec![job(Phase::Failed)]);
        assert!(!files.should_autoclose());
        files.update(vec![job(Phase::Transferring)]);
        files.update(vec![job(Phase::Completed)]);
        assert!(files.should_autoclose());
    }

    #[test]
    fn pill_click_expands_and_drag_repositions_without_expanding() {
        let t0 = Instant::now();
        let mut pill = FullscreenPill::new(t0);
        assert!(!pill.open);

        // Pure click (< threshold) expands
        pill.on_handle_press(500.0);
        pill.on_handle_drag(503.0, 1000.0);
        assert!(pill.on_handle_release(t0 + Duration::from_millis(20)));
        assert!(pill.open);
        assert!((pill.center_frac - 0.5).abs() < 1e-5);

        // Collapse on canvas click
        pill.on_canvas_click(false, t0 + Duration::from_millis(30));
        assert!(!pill.open);

        // Drag >= threshold repositions handle and does NOT expand
        pill.on_handle_press(500.0);
        pill.on_handle_drag(700.0, 1000.0);
        assert!(!pill.on_handle_release(t0 + Duration::from_millis(50)));
        assert!(!pill.open);
        assert!((pill.center_frac - 0.7).abs() < 1e-5);
    }

    #[test]
    fn pill_autohides_after_first_show_and_linger_unless_held() {
        let t0 = Instant::now();
        let mut pill = FullscreenPill::new(t0);
        pill.on_enter_fullscreen(t0);
        assert!(pill.open);

        // Still open before FIRST_SHOW
        let next = pill.tick(t0 + Duration::from_millis(500), false, false);
        assert!(pill.open);
        assert_eq!(next, Some(t0 + FIRST_SHOW));

        // Pointer near extends linger
        let t_near = t0 + Duration::from_millis(1400);
        assert_eq!(pill.tick(t_near, true, false), None);
        assert!(pill.open);

        // After FIRST_SHOW but within LINGER -> still open
        let next = pill.tick(t_near + Duration::from_millis(300), false, false);
        assert!(pill.open);
        assert_eq!(next, Some(t_near + LINGER));

        // Past LINGER -> closes
        assert_eq!(pill.tick(t_near + LINGER, false, false), None);
        assert!(!pill.open);

        // Held forces open
        assert_eq!(pill.tick(t_near + LINGER + Duration::from_secs(1), false, true), None);
        assert!(pill.open);
    }

    #[test]
    fn dock_button_needs_a_parent_and_drag_is_x11_only() {
        assert!(!bar_icons(true, false).any(|icon| icon == BarIcon::Dock)); // CLI --display
        assert_eq!(BarIcon::Dock.sense(false), Sense::click());
        assert_eq!(BarIcon::Dock.sense(true), Sense::click_and_drag());
        let mut ui = ToolbarUi::new(true);
        let start = Instant::now();
        ui.pill.on_enter_fullscreen(start);
        ui.dock_dragging = true;
        assert!(ui.is_dragging());
        assert_eq!(ui.next_deadline(start + FIRST_SHOW + LINGER, true, None), (None, false));
        assert!(ui.pill.open);
    }

    #[test]
    fn badge_compacts_in_fullscreen_only_when_healthy() {
        let mut i = Info {
            tone: Tone::Good,
            badge: "局域网直连 · 3 ms".into(),
            rows: vec![],
            hold: false,
            closed: None,
        };
        assert_eq!(badge_display_text(&i, false), "局域网直连 · 3 ms");
        assert_eq!(badge_display_text(&i, true), "3 ms");

        i.tone = Tone::Fair;
        assert_eq!(badge_display_text(&i, true), "局域网直连 · 3 ms");

        i.tone = Tone::Good;
        i.hold = true;
        assert_eq!(badge_display_text(&i, true), "局域网直连 · 3 ms");
    }
}
