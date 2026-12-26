//! A notice over the picture for a few seconds, in a window of its own that
//! takes neither the mouse nor the keys (game mouse: how to get out of it).
//! It shows in full screen too, where the title bar is not there to read.
use super::*;
use crate::gdi::{self, Canvas, rect, rgb};

const CLASS: PCWSTR = w!("remote-control-notice");
const HIDE_TIMER: usize = 1;
const BG: u32 = 0x1f2228;

pub(crate) struct NoticeState {
    hwnd: Cell<HWND>,
    upload: Cell<HWND>,
    progress: std::cell::RefCell<Option<String>>,
}

impl NoticeState {
    pub(crate) fn new() -> Self {
        Self {
            hwnd: Cell::new(HWND(std::ptr::null_mut())),
            upload: Cell::new(HWND::default()),
            progress: Default::default(),
        }
    }
}

fn forget(hwnd: HWND) {
    let native_ctx = crate::window::ui_ctx();
    if native_ctx.notice.hwnd.get() == hwnd {
        native_ctx.notice.hwnd.set(HWND::default());
    }
    if native_ctx.notice.upload.get() == hwnd {
        native_ctx.notice.upload.set(HWND::default());
        native_ctx.notice.progress.take();
    }
}

/// The notice window, made on first use (again if its owner is not `owner`).
fn window_for(owner: HWND, slot: &Cell<HWND>) -> Option<HWND> {
    unsafe {
        let h = slot.get();
        if !h.is_invalid() && IsWindow(Some(h)).as_bool() && GetWindow(h, GW_OWNER).ok() == Some(owner) {
            return Some(h);
        }
        if !h.is_invalid() && IsWindow(Some(h)).as_bool() {
            let _ = DestroyWindow(h);
        }
        let inst = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW { lpfnWndProc: Some(notice_proc), hInstance: inst.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&wc);
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
            None,
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )
        .ok()?;
        slot.set(h);
        Some(h)
    }
}

/// Shows `title` over `line`, centred near the top of the picture, for `shown`.
pub(super) fn show(title: &str, line: &str, shown: Duration) {
    show_inner(title, line, Some(shown), false);
}

/// Shows `title` over `line` until `hide()` or another notice replaces it.
pub(super) fn show_persistent(title: &str, line: &str) {
    show_inner(title, line, None, false);
}

/// Game mouse and keyboard notices have independent hide timers and
/// must never erase a transfer that may still be running for minutes.
pub(super) fn upload(line: &str, done: bool) {
    let ctx = crate::window::ui_ctx();
    ctx.notice.progress.replace((!done).then(|| line.to_owned()));
    if super::boss_hidden() || unsafe { IsIconic(hwnd()) }.as_bool() {
        hide_window(ctx.notice.upload.get());
        return;
    }
    show_inner("rcY", line, done.then(|| Duration::from_secs(5)), true);
}

pub(super) fn follow_upload() {
    let line = crate::window::ui_ctx().notice.progress.borrow().clone();
    if let Some(line) = line && !super::boss_hidden() && !unsafe { IsIconic(hwnd()) }.as_bool() {
        show_inner("rcY", &line, None, true);
    }
}

/// Bound the HUD to three detail lines. Split by character boundary even
/// for long paths without whitespace and let GDI ellipsize the last line.
fn notice_lines(text: &str, available: i32, measure: impl Fn(&str) -> i32) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for mut line in text.lines() {
        while !line.is_empty() {
            if result.len() == 3 {
                result[2].push('…');
                return result;
            }
            let mut end = line.len();
            if measure(line) > available {
                let chars = line.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
                let count = chars.partition_point(|&i| measure(&line[..i]) <= available);
                if let Some(&i) = chars.get(count.saturating_sub(1).max(1)) {
                    end = i;
                }
            }
            result.push(line[..end].to_owned());
            line = &line[end..];
        }
    }
    result
}

#[test]
fn notice_lines_wrap_unicode_and_bound_long_paths() {
    let measure = |s: &str| s.chars().count() as i32;
    assert_eq!(notice_lines("上传\n📁一二三四五六七八九十", 3, measure), ["上传", "📁一二", "三四五…"]);
    assert_eq!(notice_lines("a界", 0, measure), ["a", "界"]);
}

fn show_inner(title: &str, line: &str, shown: Option<Duration>, upload: bool) {
    let (owner, pic) = (hwnd(), picture());
    let mut r = RECT::default();
    if owner.is_invalid() || pic.is_invalid() || unsafe { GetWindowRect(pic, &mut r) }.is_err() {
        return;
    }
    let ctx = crate::window::ui_ctx();
    let slot = if upload { &ctx.notice.upload } else { &ctx.notice.hwnd };
    let Some(h) = window_for(owner, slot) else { return };
    let px = gdi::scale(pic);
    let (w, lines) = {
        let mut c = Canvas::offscreen(1, 1, rgb(BG));
        let (ft, fl) = (c.font(px(16), true), c.font(px(13), false));
        let max_w = (r.right - r.left - px(16)).clamp(px(120), px(680));
        let lines = notice_lines(line, max_w - px(48), |s| c.text_width(s, fl));
        let width = lines.iter().map(|s| c.text_width(s, fl)).max().unwrap_or_default();
        ((c.text_width(title, ft).max(width) + px(48)).min(max_w), lines)
    };
    let ht = px(48 + 20 * lines.len().max(1) as i32);
    let x = r.left + (r.right - r.left - w) / 2;
    let y = if upload {
        (r.bottom - ht - (r.bottom - r.top) / 8).max(r.top)
    } else {
        r.top + ((r.bottom - r.top) / 5).max(px(56))
    };
    let mut c = Canvas::offscreen(w, ht, rgb(BG));
    let (ft, fl) = (c.font(px(16), true), c.font(px(13), false));
    c.text(&rect(px(12), px(12), w - px(12), px(36)), title, ft, rgb(0xffffff), true);
    for (i, line) in lines.iter().enumerate() {
        let top = 38 + 20 * i as i32;
        c.text(&rect(px(12), px(top), w - px(12), px(top + 20)), line, fl, rgb(0xd2d6de), true);
    }
    let card = [0.0, 0.0, w as f32, ht as f32];
    let radius = px(12) as f32;
    c.present_layered_with(h, x, y, |x, y, rgb| (rgb, 0.94 * gdi::coverage(card, radius, x, y)));
    unsafe {
        let _ = KillTimer(Some(h), HIDE_TIMER);
        let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        if let Some(shown) = shown {
            SetTimer(Some(h), HIDE_TIMER, shown.as_millis().min(u32::MAX as u128) as u32, None);
        }
    }
}

pub(super) fn hide() {
    hide_window(crate::window::ui_ctx().notice.hwnd.get());
}

fn hide_window(h: HWND) {
    if !h.is_invalid() {
        unsafe {
            let _ = KillTimer(Some(h), HIDE_TIMER);
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

unsafe extern "system" fn notice_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER if wp.0 == HIDE_TIMER => {
            let ctx = crate::window::ui_ctx();
            // KillTimer does not remove an already posted WM_TIMER.
            if ctx.notice.upload.get() != hwnd || ctx.notice.progress.borrow().is_none() {
                hide_window(hwnd);
            }
            LRESULT(0)
        }
        // Gone with its owner: never touch the handle again (it may be reused).
        WM_NCDESTROY => {
            forget(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

#[test]
fn notice_is_thread_local_and_only_its_own_destroy_clears_it() {
    let native_ctx = crate::window::ui_ctx();
    native_ctx.notice.hwnd.set(HWND_MESSAGE);
    std::thread::spawn(|| assert!(crate::window::ui_ctx().notice.hwnd.get().is_invalid())).join().unwrap();
    native_ctx.notice.upload.set(HWND_BOTTOM);
    native_ctx.notice.progress.replace(Some("1/2".into()));
    forget(HWND_BOTTOM);
    assert!(native_ctx.notice.upload.get().is_invalid());
    assert!(native_ctx.notice.progress.borrow().is_none());
    assert_eq!(native_ctx.notice.hwnd.get(), HWND_MESSAGE);
    forget(HWND_MESSAGE);
    assert!(native_ctx.notice.hwnd.get().is_invalid());
}
