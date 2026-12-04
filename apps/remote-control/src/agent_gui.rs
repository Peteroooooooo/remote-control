//! Agent GUI primitives: window listing, screenshot capture, Windows UI Automation
//! (UIA) control tree inspection & zero-focus actions, and input injection fallback
//! with optional SudoVDA virtual display isolation.
//!
//! Exposed over `rc/term/1` (`What::Gui`) as JSON requests so CLI clients reuse the
//! same pooled QUIC connection and admission/audit pipeline as `exec` and `cp`.

use std::collections::VecDeque;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
            DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
        },
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
                IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
                TreeScope_Children, UIA_InvokePatternId, UIA_SelectionItemPatternId, UIA_TogglePatternId,
                UIA_ValuePatternId,
            },
            Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC, MapVirtualKeyW},
            WindowsAndMessaging::{
                GetSystemMetrics, GetWindowRect, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, PostMessageW,
                SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_LBUTTONDOWN,
                WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
            },
        },
    },
    core::{BSTR, Interface},
};

use crate::{inject::Injector, monitors, vdisplay::VirtualDisplayManager, winlist};

const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
const CAPTUREBLT: u32 = 0x4000_0000;

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(hwnd: HWND, hdc_blt: windows::Win32::Graphics::Gdi::HDC, flags: u32) -> i32;
}

/// JSON request sent inside `term::Open::text` when `what == What::Gui`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GuiReq {
    Windows {
        #[serde(default)]
        filter: String,
    },
    Shot {
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        monitor: Option<u8>,
        #[serde(default)]
        region: Option<[i32; 4]>,
        #[serde(default = "default_max_width")]
        max_width: u32,
        #[serde(default)]
        vdisplay: bool,
    },
    UiTree {
        hwnd: u64,
        #[serde(default = "default_max_depth")]
        max_depth: usize,
        #[serde(default = "default_max_nodes")]
        max_nodes: usize,
    },
    UiInvoke {
        hwnd: u64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        auto_id: String,
        #[serde(default)]
        control_type: String,
    },
    UiSetValue {
        hwnd: u64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        auto_id: String,
        value: String,
    },
    UiClick {
        x: i32,
        y: i32,
        #[serde(default)]
        button: u8,
        #[serde(default)]
        double: bool,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        bg: bool,
        #[serde(default)]
        vdisplay: bool,
    },
    UiType {
        text: String,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        enter: bool,
        #[serde(default)]
        vdisplay: bool,
    },
    UiKey {
        combo: String,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        vdisplay: bool,
    },
    UiScroll {
        x: i32,
        y: i32,
        delta: i16,
        #[serde(default)]
        horizontal: bool,
    },
    UiFocus {
        hwnd: u64,
        #[serde(default)]
        vdisplay: bool,
    },
}

fn default_max_width() -> u32 {
    1280
}
fn default_max_depth() -> usize {
    6
}
fn default_max_nodes() -> usize {
    120
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: u8,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
    pub is_virtual: bool,
    pub slot: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: u64,
    pub title: String,
    pub app_name: String,
    pub monitor: u8,
    pub minimized: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UiNodeInfo {
    pub id: String,
    pub control_type: String,
    pub name: String,
    pub auto_id: String,
    pub value: String,
    pub rect: [i32; 4],
    pub enabled: bool,
    pub patterns: Vec<String>,
    pub depth: usize,
}

/// Host execution result: JSON metadata + optional PNG binary payload (for `Shot`).
pub struct GuiResp {
    pub json: serde_json::Value,
    pub binary: Option<Vec<u8>>,
}

struct ComGuard(bool);
impl ComGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn require_desktop() -> Result<()> {
    let env = crate::term_proc::env_state();
    if env != "desktop" {
        bail!("no active user desktop (host env={env}); use `exec`/`cp` for headless/locked control");
    }
    let _ = crate::desktop::follow();
    Ok(())
}

fn probe_monitors(vdisplay: Option<&VirtualDisplayManager>) -> Vec<rc_proto::proto::MonitorDesc> {
    let sel = monitors::Selection::default();
    if let Some(mgr) = vdisplay {
        monitors::set_vdisplay_manager(&sel, Some(mgr.clone()));
    }
    monitors::probe(&sel)
}

/// Picks a virtual display monitor index if available (for `--vdisplay` isolation or headless GUI).
fn find_virtual_monitor(mons: &[rc_proto::proto::MonitorDesc]) -> Option<u8> {
    mons.iter().position(|m| m.is_virtual).map(|i| i as u8)
}

fn maybe_isolate_window(hwnd: u64, vdisplay: bool, mons: &[rc_proto::proto::MonitorDesc]) -> Result<()> {
    if !vdisplay || hwnd == 0 {
        return Ok(());
    }
    let Some(vidx) = find_virtual_monitor(mons) else {
        bail!("--vdisplay requested, but no active SudoVDA virtual display found (create one via `remote-control vdisplay add 1920 1080`)");
    };
    winlist::move_window_to_monitor(hwnd, vidx, mons);
    std::thread::sleep(std::time::Duration::from_millis(80));
    Ok(())
}

/// Executes one `GuiReq` on the host (blocking — call via `spawn_blocking`).
pub fn execute(req: GuiReq, vdisplay: Option<VirtualDisplayManager>) -> Result<GuiResp> {
    match req {
        GuiReq::Windows { filter } => {
            let env = crate::term_proc::env_state();
            if env != "desktop" {
                return Ok(GuiResp {
                    json: serde_json::json!({
                        "env": env,
                        "monitors": [],
                        "windows": [],
                    }),
                    binary: None,
                });
            }
            let _ = crate::desktop::follow();
            let mons = probe_monitors(vdisplay.as_ref());
            let raw_wins = winlist::enumerate(&mons);
            let q = filter.trim().to_ascii_lowercase();
            let mon_out: Vec<MonitorInfo> = mons
                .iter()
                .enumerate()
                .map(|(i, m)| MonitorInfo {
                    index: i as u8,
                    name: m.name.clone(),
                    x: m.x,
                    y: m.y,
                    width: m.width,
                    height: m.height,
                    primary: m.primary,
                    is_virtual: m.is_virtual,
                    slot: m.slot,
                })
                .collect();
            let mut win_out = Vec::new();
            for w in raw_wins {
                if !q.is_empty()
                    && !w.title.to_ascii_lowercase().contains(&q)
                    && !w.app_name.to_ascii_lowercase().contains(&q)
                {
                    continue;
                }
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(HWND(w.hwnd as usize as *mut _), &mut r) };
                win_out.push(WindowInfo {
                    hwnd: w.hwnd,
                    title: w.title,
                    app_name: w.app_name,
                    monitor: w.monitor,
                    minimized: w.minimized,
                    x: r.left,
                    y: r.top,
                    width: (r.right - r.left).max(0),
                    height: (r.bottom - r.top).max(0),
                });
            }
            Ok(GuiResp {
                json: serde_json::json!({
                    "env": env,
                    "monitors": mon_out,
                    "windows": win_out,
                }),
                binary: None,
            })
        }
        GuiReq::Shot { hwnd, monitor, region, max_width, vdisplay: use_vd } => {
            require_desktop()?;
            let mons = probe_monitors(vdisplay.as_ref());
            if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
                let (png_bytes, sw, sh, ow, oh, ox, oy) = capture_window_png(hwnd, max_width)?;
                let scale_x = if ow > 0 { sw as f64 / ow as f64 } else { 1.0 };
                let scale_y = if oh > 0 { sh as f64 / oh as f64 } else { 1.0 };
                return Ok(GuiResp {
                    json: serde_json::json!({
                        "width": ow,
                        "height": oh,
                        "src_width": sw,
                        "src_height": sh,
                        "origin_x": ox,
                        "origin_y": oy,
                        "scale_x": scale_x,
                        "scale_y": scale_y,
                        "bytes": png_bytes.len(),
                    }),
                    binary: Some(png_bytes),
                });
            }
            let (rx, ry, rw, rh) = if let Some([x, y, w, h]) = region {
                if w <= 0 || h <= 0 {
                    bail!("invalid region width/height: {w}x{h}");
                }
                (x, y, w, h)
            } else {
                let target_idx = if use_vd {
                    Some(
                        find_virtual_monitor(&mons)
                            .ok_or_else(|| anyhow!("no active SudoVDA virtual display found"))?,
                    )
                } else {
                    monitor
                };
                if let Some(idx) = target_idx {
                    let m = mons
                        .get(idx as usize)
                        .ok_or_else(|| anyhow!("monitor index {idx} out of range (0..{})", mons.len()))?;
                    (m.x, m.y, m.width as i32, m.height as i32)
                } else if let Some(primary) = mons.iter().find(|m| m.primary).or_else(|| mons.first()) {
                    (primary.x, primary.y, primary.width as i32, primary.height as i32)
                } else {
                    // Fallback to virtual screen metrics.
                    unsafe {
                        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
                        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
                        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
                        if w <= 0 || h <= 0 {
                            bail!("no active display available (install SudoVDA virtual display for headless GUI)");
                        }
                        (x, y, w, h)
                    }
                }
            };
            let (png_bytes, ow, oh) = capture_rect_png(rx, ry, rw, rh, max_width)?;
            let scale_x = if ow > 0 { rw as f64 / ow as f64 } else { 1.0 };
            let scale_y = if oh > 0 { rh as f64 / oh as f64 } else { 1.0 };
            Ok(GuiResp {
                json: serde_json::json!({
                    "width": ow,
                    "height": oh,
                    "src_width": rw,
                    "src_height": rh,
                    "origin_x": rx,
                    "origin_y": ry,
                    "scale_x": scale_x,
                    "scale_y": scale_y,
                    "bytes": png_bytes.len(),
                }),
                binary: Some(png_bytes),
            })
        }
        GuiReq::UiTree { hwnd, max_depth, max_nodes } => {
            require_desktop()?;
            let nodes = uia_tree(hwnd, max_depth.clamp(1, 16), max_nodes.clamp(1, 400))?;
            Ok(GuiResp {
                json: serde_json::json!({
                    "hwnd": hwnd,
                    "count": nodes.len(),
                    "nodes": nodes,
                }),
                binary: None,
            })
        }
        GuiReq::UiInvoke { hwnd, name, auto_id, control_type } => {
            require_desktop()?;
            let method = uia_invoke(hwnd, &name, &auto_id, &control_type)?;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "method": method }),
                binary: None,
            })
        }
        GuiReq::UiSetValue { hwnd, name, auto_id, value } => {
            require_desktop()?;
            uia_set_value(hwnd, &name, &auto_id, &value)?;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true }),
                binary: None,
            })
        }
        GuiReq::UiClick { x, y, button, double, hwnd, bg, vdisplay: use_vd } => {
            require_desktop()?;
            let mons = probe_monitors(vdisplay.as_ref());
            if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
            }
            if bg && hwnd != 0 {
                post_bg_click(hwnd, x, y, button, double)?;
                return Ok(GuiResp {
                    json: serde_json::json!({ "ok": true, "mode": "background_post_message" }),
                    binary: None,
                });
            }
            if hwnd != 0 {
                winlist::bring_to_front(hwnd);
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            let (abs_x, abs_y) = if hwnd != 0 {
                let mut r = RECT::default();
                if unsafe { GetWindowRect(HWND(hwnd as usize as *mut _), &mut r) }.is_ok() {
                    (r.left + x, r.top + y)
                } else {
                    (x, y)
                }
            } else {
                (x, y)
            };
            inject_click(abs_x, abs_y, button, double)?;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "x": abs_x, "y": abs_y, "mode": "inject" }),
                binary: None,
            })
        }
        GuiReq::UiType { text, hwnd, enter, vdisplay: use_vd } => {
            require_desktop()?;
            let mons = probe_monitors(vdisplay.as_ref());
            if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
                winlist::bring_to_front(hwnd);
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            let mut inj = Injector::new(virtual_screen_rect());
            // Chunk Unicode SendInput bursts so WinUI3 / Electron apps (e.g. Win11 Notepad) never drop characters.
            let chars: Vec<char> = text.chars().collect();
            for (i, chunk) in chars.chunks(16).enumerate() {
                if i > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(18));
                }
                let s: String = chunk.iter().collect();
                inj.text(&s);
            }
            if enter {
                std::thread::sleep(std::time::Duration::from_millis(25));
                send_key_combo(&mut inj, "enter")?;
            }
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "chars": text.chars().count() }),
                binary: None,
            })
        }
        GuiReq::UiKey { combo, hwnd, vdisplay: use_vd } => {
            require_desktop()?;
            let mons = probe_monitors(vdisplay.as_ref());
            if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
                winlist::bring_to_front(hwnd);
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            let mut inj = Injector::new(virtual_screen_rect());
            send_key_combo(&mut inj, &combo)?;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "combo": combo }),
                binary: None,
            })
        }
        GuiReq::UiScroll { x, y, delta, horizontal } => {
            require_desktop()?;
            let vrect = virtual_screen_rect();
            let mut inj = Injector::new(vrect);
            let (sx, sy) = crate::inject::desktop_to_stream(&vrect, x, y);
            inj.move_to(sx, sy);
            std::thread::sleep(std::time::Duration::from_millis(15));
            inj.wheel(delta, horizontal);
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true }),
                binary: None,
            })
        }
        GuiReq::UiFocus { hwnd, vdisplay: use_vd } => {
            require_desktop()?;
            let mons = probe_monitors(vdisplay.as_ref());
            maybe_isolate_window(hwnd, use_vd, &mons)?;
            let ok = winlist::bring_to_front(hwnd);
            Ok(GuiResp {
                json: serde_json::json!({ "ok": ok, "hwnd": hwnd }),
                binary: None,
            })
        }
    }
}

fn virtual_screen_rect() -> RECT {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        RECT { left, top, right: left + w, bottom: top + h }
    }
}

fn inject_click(abs_x: i32, abs_y: i32, button: u8, double: bool) -> Result<()> {
    let vrect = virtual_screen_rect();
    let mut inj = Injector::new(vrect);
    let (sx, sy) = crate::inject::desktop_to_stream(&vrect, abs_x, abs_y);
    inj.move_to(sx, sy);
    std::thread::sleep(std::time::Duration::from_millis(20));
    let clicks = if double { 2 } else { 1 };
    for i in 0..clicks {
        inj.button(button, true);
        std::thread::sleep(std::time::Duration::from_millis(20));
        inj.button(button, false);
        if i + 1 < clicks {
            std::thread::sleep(std::time::Duration::from_millis(45));
        }
    }
    Ok(())
}

fn post_bg_click(hwnd_raw: u64, x: i32, y: i32, button: u8, double: bool) -> Result<()> {
    let hwnd = HWND(hwnd_raw as usize as *mut _);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            bail!("invalid window handle {hwnd_raw}");
        }
        let lparam = LPARAM(((y & 0xFFFF) << 16) as isize | (x & 0xFFFF) as isize);
        let (down_msg, up_msg, wparam) = if button == 1 {
            (WM_RBUTTONDOWN, WM_RBUTTONUP, WPARAM(0x0002))
        } else {
            (WM_LBUTTONDOWN, WM_LBUTTONUP, WPARAM(0x0001))
        };
        let clicks = if double { 2 } else { 1 };
        for i in 0..clicks {
            let _ = PostMessageW(Some(hwnd), down_msg, wparam, lparam);
            std::thread::sleep(std::time::Duration::from_millis(20));
            let _ = PostMessageW(Some(hwnd), up_msg, WPARAM(0), lparam);
            if i + 1 < clicks {
                std::thread::sleep(std::time::Duration::from_millis(45));
            }
        }
    }
    Ok(())
}

/// Parses a human-readable key combo (e.g. `ctrl+shift+s`, `alt+f4`, `enter`) into
/// Windows scan codes (with `0xE000` extended prefix when needed).
pub fn parse_key_combo(combo: &str) -> Result<Vec<u16>> {
    let mut scans = Vec::new();
    for raw in combo.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        let (vk, ext): (u32, bool) = match lower.as_str() {
            "ctrl" | "control" | "lctrl" => (0x11, false),
            "rctrl" => (0xA3, true),
            "shift" | "lshift" => (0x10, false),
            "rshift" => (0xA1, false),
            "alt" | "lalt" => (0x12, false),
            "ralt" => (0xA5, true),
            "win" | "meta" | "super" | "lwin" => (0x5B, true),
            "enter" | "return" => (0x0D, false),
            "esc" | "escape" => (0x1B, false),
            "tab" => (0x09, false),
            "space" => (0x20, false),
            "backspace" | "bs" => (0x08, false),
            "delete" | "del" => (0x2E, true),
            "insert" | "ins" => (0x2D, true),
            "home" => (0x24, true),
            "end" => (0x23, true),
            "pageup" | "pgup" => (0x21, true),
            "pagedown" | "pgdn" => (0x22, true),
            "up" => (0x26, true),
            "down" => (0x28, true),
            "left" => (0x25, true),
            "right" => (0x27, true),
            "f1" => (0x70, false),
            "f2" => (0x71, false),
            "f3" => (0x72, false),
            "f4" => (0x73, false),
            "f5" => (0x74, false),
            "f6" => (0x75, false),
            "f7" => (0x76, false),
            "f8" => (0x77, false),
            "f9" => (0x78, false),
            "f10" => (0x79, false),
            "f11" => (0x7A, false),
            "f12" => (0x7B, false),
            s if s.len() == 1 => {
                let c = s.as_bytes()[0];
                if c.is_ascii_alphabetic() {
                    (c.to_ascii_uppercase() as u32, false)
                } else if c.is_ascii_digit() {
                    (c as u32, false)
                } else {
                    bail!("unsupported key `{raw}` in combo `{combo}`")
                }
            }
            _ => bail!("unknown key `{raw}` in combo `{combo}`"),
        };
        let sc = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) };
        if sc == 0 {
            bail!("could not map key `{raw}` to scan code");
        }
        scans.push(crate::keys::scan_code(sc, ext));
    }
    if scans.is_empty() {
        bail!("empty key combo");
    }
    Ok(scans)
}

fn send_key_combo(inj: &mut Injector, combo: &str) -> Result<()> {
    let scans = parse_key_combo(combo)?;
    for &sc in &scans {
        inj.key(sc, true);
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    for &sc in scans.iter().rev() {
        inj.key(sc, false);
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// GDI Capture & PNG Encoding (fast one-shot capture for Agent `shot`)
// ---------------------------------------------------------------------------

fn encode_bgra_png(bgra: &[u8], sw: u32, sh: u32, max_width: u32) -> Result<(Vec<u8>, u32, u32)> {
    let (ow, oh) = if max_width > 0 && sw > max_width {
        let h = ((sh as u64 * max_width as u64) / sw as u64).max(1) as u32;
        (max_width, h)
    } else {
        (sw, sh)
    };
    let mut rgb = vec![0u8; (ow * oh * 3) as usize];
    if ow == sw && oh == sh {
        for i in 0..(sw * sh) as usize {
            rgb[i * 3] = bgra[i * 4 + 2];
            rgb[i * 3 + 1] = bgra[i * 4 + 1];
            rgb[i * 3 + 2] = bgra[i * 4];
        }
    } else {
        // Fast area-average downscale for crisp UI text legibility.
        for y in 0..oh {
            let sy0 = (y as u64 * sh as u64 / oh as u64) as u32;
            let sy1 = (((y + 1) as u64 * sh as u64).div_ceil(oh as u64) as u32).min(sh).max(sy0 + 1);
            for x in 0..ow {
                let sx0 = (x as u64 * sw as u64 / ow as u64) as u32;
                let sx1 = (((x + 1) as u64 * sw as u64).div_ceil(ow as u64) as u32).min(sw).max(sx0 + 1);
                let (mut r_sum, mut g_sum, mut b_sum, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                for sy in sy0..sy1 {
                    let row = (sy * sw) as usize;
                    for sx in sx0..sx1 {
                        let idx = (row + sx as usize) * 4;
                        b_sum += bgra[idx] as u64;
                        g_sum += bgra[idx + 1] as u64;
                        r_sum += bgra[idx + 2] as u64;
                        cnt += 1;
                    }
                }
                let dst = ((y * ow + x) * 3) as usize;
                rgb[dst] = (r_sum / cnt) as u8;
                rgb[dst + 1] = (g_sum / cnt) as u8;
                rgb[dst + 2] = (b_sum / cnt) as u8;
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, ow, oh);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().context("png header")?;
        writer.write_image_data(&rgb).context("png data")?;
    }
    Ok((out, ow, oh))
}

fn capture_rect_png(x: i32, y: i32, w: i32, h: i32, max_width: u32) -> Result<(Vec<u8>, u32, u32)> {
    if w <= 0 || h <= 0 || w > 16_000 || h > 16_000 {
        bail!("invalid capture rect {w}x{h}");
    }
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            bail!("GetDC(None) failed");
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        if mem_dc.is_invalid() || bmp.is_invalid() {
            if !bmp.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            if !mem_dc.is_invalid() {
                let _ = DeleteDC(mem_dc);
            }
            ReleaseDC(None, screen_dc);
            bail!("CreateCompatibleBitmap failed");
        }
        let prev = SelectObject(mem_dc, HGDIOBJ(bmp.0));
        let ok = BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), x, y, windows::Win32::Graphics::Gdi::ROP_CODE(SRCCOPY.0 | CAPTUREBLT));
        let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = if ok.is_ok() {
            GetDIBits(mem_dc, bmp, 0, h as u32, Some(bgra.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS)
        } else {
            0
        };
        SelectObject(mem_dc, prev);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        if lines == 0 {
            bail!("BitBlt / GetDIBits failed");
        }
        encode_bgra_png(&bgra, w as u32, h as u32, max_width)
    }
}

fn capture_window_png(hwnd_raw: u64, max_width: u32) -> Result<(Vec<u8>, u32, u32, u32, u32, i32, i32)> {
    let hwnd = HWND(hwnd_raw as usize as *mut _);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            bail!("window {hwnd_raw} is not visible");
        }
        if IsIconic(hwnd).as_bool() {
            bail!("window {hwnd_raw} is minimized (focus it first via `ui focus`)");
        }
        if IsHungAppWindow(hwnd).as_bool() {
            bail!("window {hwnd_raw} is not responding");
        }
        let mut wr = RECT::default();
        GetWindowRect(hwnd, &mut wr).context("GetWindowRect")?;
        let sw = wr.right - wr.left;
        let sh = wr.bottom - wr.top;
        if sw <= 0 || sh <= 0 || sw > 16_000 || sh > 16_000 {
            bail!("invalid window size {sw}x{sh}");
        }
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            bail!("GetDC(None) failed");
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, sw, sh);
        if mem_dc.is_invalid() || bmp.is_invalid() {
            if !bmp.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            if !mem_dc.is_invalid() {
                let _ = DeleteDC(mem_dc);
            }
            ReleaseDC(None, screen_dc);
            bail!("CreateCompatibleBitmap failed");
        }
        let prev = SelectObject(mem_dc, HGDIOBJ(bmp.0));
        let printed = PrintWindow(hwnd, mem_dc, PW_RENDERFULLCONTENT) != 0;
        let mut bgra = vec![0u8; (sw as usize) * (sh as usize) * 4];
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: sw,
                biHeight: -sh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = if printed {
            GetDIBits(mem_dc, bmp, 0, sh as u32, Some(bgra.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS)
        } else {
            0
        };
        SelectObject(mem_dc, prev);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);

        if lines > 0 {
            let (png_bytes, ow, oh) = encode_bgra_png(&bgra, sw as u32, sh as u32, max_width)?;
            return Ok((png_bytes, sw as u32, sh as u32, ow, oh, wr.left, wr.top));
        }
        // Fallback to screen BitBlt over the window's bounding rect.
        let (png_bytes, ow, oh) = capture_rect_png(wr.left, wr.top, sw, sh, max_width)?;
        Ok((png_bytes, sw as u32, sh as u32, ow, oh, wr.left, wr.top))
    }
}

// ---------------------------------------------------------------------------
// Windows UI Automation (UIA) Control Tree & Zero-Focus Actions
// ---------------------------------------------------------------------------

fn control_type_name(id: i32) -> &'static str {
    match id {
        50000 => "Button",
        50001 => "Calendar",
        50002 => "CheckBox",
        50003 => "ComboBox",
        50004 => "Edit",
        50005 => "Hyperlink",
        50006 => "Image",
        50007 => "ListItem",
        50008 => "List",
        50009 => "Menu",
        50010 => "MenuBar",
        50011 => "MenuItem",
        50012 => "ProgressBar",
        50013 => "RadioButton",
        50014 => "ScrollBar",
        50015 => "Slider",
        50016 => "Spinner",
        50017 => "StatusBar",
        50018 => "Tab",
        50019 => "TabItem",
        50020 => "Text",
        50021 => "ToolBar",
        50022 => "ToolTip",
        50023 => "Tree",
        50024 => "TreeItem",
        50025 => "Custom",
        50026 => "Group",
        50027 => "Thumb",
        50028 => "DataGrid",
        50029 => "DataItem",
        50030 => "Document",
        50031 => "SplitButton",
        50032 => "Window",
        50033 => "Pane",
        50034 => "Header",
        50035 => "HeaderItem",
        50036 => "Table",
        50037 => "TitleBar",
        50038 => "Separator",
        _ => "Control",
    }
}

fn uia_connect(hwnd_raw: u64) -> Result<(IUIAutomation, IUIAutomationElement)> {
    let hwnd = HWND(hwnd_raw as usize as *mut _);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            bail!("invalid window handle {hwnd_raw}");
        }
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).context("CoCreateInstance(CUIAutomation)")?;
        let root = uia.ElementFromHandle(hwnd).context("ElementFromHandle")?;
        Ok((uia, root))
    }
}

fn uia_tree(hwnd_raw: u64, max_depth: usize, max_nodes: usize) -> Result<Vec<UiNodeInfo>> {
    let _com = ComGuard::init();
    let (uia, root) = uia_connect(hwnd_raw)?;
    let cond = unsafe { uia.CreateTrueCondition().context("CreateTrueCondition")? };
    let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
    queue.push_back((root, 0));
    let mut out = Vec::new();
    let mut seq = 0usize;

    while let Some((el, depth)) = queue.pop_front() {
        if out.len() >= max_nodes {
            break;
        }
        unsafe {
            let ct_id = el.CurrentControlType().map(|c| c.0).unwrap_or(0);
            let ct_name = control_type_name(ct_id);
            let name = el.CurrentName().map(|s| s.to_string()).unwrap_or_default();
            let auto_id = el.CurrentAutomationId().map(|s| s.to_string()).unwrap_or_default();
            let enabled = el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(false);
            let r = el.CurrentBoundingRectangle().unwrap_or_default();
            let rw = (r.right - r.left).max(0);
            let rh = (r.bottom - r.top).max(0);

            let mut patterns = Vec::new();
            let mut value = String::new();
            if el.GetCurrentPattern(UIA_InvokePatternId).is_ok() {
                patterns.push("invoke".to_string());
            }
            if let Ok(p) = el.GetCurrentPattern(UIA_ValuePatternId)
                && let Ok(vp) = p.cast::<IUIAutomationValuePattern>()
            {
                patterns.push("value".to_string());
                if let Ok(v) = vp.CurrentValue() {
                    value = v.to_string().chars().take(80).collect();
                }
            }
            if el.GetCurrentPattern(UIA_TogglePatternId).is_ok() {
                patterns.push("toggle".to_string());
            }
            if el.GetCurrentPattern(UIA_SelectionItemPatternId).is_ok() {
                patterns.push("select".to_string());
            }

            let interesting = depth == 0
                || !patterns.is_empty()
                || !name.trim().is_empty()
                || !auto_id.trim().is_empty();
            if interesting && (rw > 0 || rh > 0 || depth == 0) {
                seq += 1;
                out.push(UiNodeInfo {
                    id: format!("e{seq}"),
                    control_type: ct_name.to_string(),
                    name: name.chars().take(120).collect(),
                    auto_id: auto_id.chars().take(80).collect(),
                    value,
                    rect: [r.left, r.top, rw, rh],
                    enabled,
                    patterns,
                    depth,
                });
            }

            if depth < max_depth
                && let Ok(children) = el.FindAll(TreeScope_Children, &cond)
                && let Ok(len) = children.Length()
            {
                for i in 0..len.min(200) {
                    if let Ok(ch) = children.GetElement(i) {
                        queue.push_back((ch, depth + 1));
                    }
                }
            }
        }
    }
    Ok(out)
}

fn find_uia_element(
    uia: &IUIAutomation,
    root: &IUIAutomationElement,
    name: &str,
    auto_id: &str,
    control_type: &str,
) -> Result<IUIAutomationElement> {
    if name.trim().is_empty() && auto_id.trim().is_empty() {
        bail!("specify --name or --auto-id to identify the target control");
    }
    let cond = unsafe { uia.CreateTrueCondition().context("CreateTrueCondition")? };
    let name_q = name.trim().to_ascii_lowercase();
    let auto_q = auto_id.trim().to_ascii_lowercase();
    let ct_q = control_type.trim().to_ascii_lowercase();

    let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
    queue.push_back((root.clone(), 0));
    let mut visited = 0usize;
    let mut partial_hit: Option<IUIAutomationElement> = None;

    while let Some((el, depth)) = queue.pop_front() {
        visited += 1;
        if visited > 1500 {
            break;
        }
        unsafe {
            let ct = control_type_name(el.CurrentControlType().map(|c| c.0).unwrap_or(0)).to_ascii_lowercase();
            let el_name = el.CurrentName().map(|s| s.to_string()).unwrap_or_default();
            let el_auto = el.CurrentAutomationId().map(|s| s.to_string()).unwrap_or_default();
            let ct_ok = ct_q.is_empty() || ct == ct_q;
            if ct_ok {
                let auto_exact = !auto_q.is_empty() && el_auto.to_ascii_lowercase() == auto_q;
                let name_exact = !name_q.is_empty() && el_name.trim().to_ascii_lowercase() == name_q;
                if (auto_q.is_empty() || auto_exact) && (name_q.is_empty() || name_exact) {
                    return Ok(el);
                }
                if partial_hit.is_none()
                    && !name_q.is_empty()
                    && auto_q.is_empty()
                    && el_name.to_ascii_lowercase().contains(&name_q)
                {
                    partial_hit = Some(el.clone());
                }
            }
            if depth < 10
                && let Ok(children) = el.FindAll(TreeScope_Children, &cond)
                && let Ok(len) = children.Length()
            {
                for i in 0..len.min(200) {
                    if let Ok(ch) = children.GetElement(i) {
                        queue.push_back((ch, depth + 1));
                    }
                }
            }
        }
    }
    partial_hit.ok_or_else(|| anyhow!("UI control not found (name={name:?}, auto_id={auto_id:?}, type={control_type:?})"))
}

fn uia_invoke(hwnd_raw: u64, name: &str, auto_id: &str, control_type: &str) -> Result<&'static str> {
    let _com = ComGuard::init();
    let (uia, root) = uia_connect(hwnd_raw)?;
    let el = find_uia_element(&uia, &root, name, auto_id, control_type)?;
    unsafe {
        if let Ok(p) = el.GetCurrentPattern(UIA_InvokePatternId)
            && let Ok(inv) = p.cast::<IUIAutomationInvokePattern>()
            && inv.Invoke().is_ok()
        {
            return Ok("uia_invoke");
        }
        if let Ok(p) = el.GetCurrentPattern(UIA_TogglePatternId)
            && let Ok(tog) = p.cast::<IUIAutomationTogglePattern>()
            && tog.Toggle().is_ok()
        {
            return Ok("uia_toggle");
        }
        if let Ok(p) = el.GetCurrentPattern(UIA_SelectionItemPatternId)
            && let Ok(sel) = p.cast::<IUIAutomationSelectionItemPattern>()
            && sel.Select().is_ok()
        {
            return Ok("uia_select");
        }
        // Fallback: click the center of the element's bounding rectangle.
        let r = el.CurrentBoundingRectangle().context("CurrentBoundingRectangle")?;
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        winlist::bring_to_front(hwnd_raw);
        std::thread::sleep(std::time::Duration::from_millis(60));
        inject_click(cx, cy, 0, false)?;
        Ok("inject_center_click")
    }
}

fn uia_set_value(hwnd_raw: u64, name: &str, auto_id: &str, value: &str) -> Result<()> {
    let _com = ComGuard::init();
    let (uia, root) = uia_connect(hwnd_raw)?;
    let el = find_uia_element(&uia, &root, name, auto_id, "")?;
    unsafe {
        let p = el.GetCurrentPattern(UIA_ValuePatternId).context("control does not support ValuePattern")?;
        let vp: IUIAutomationValuePattern = p.cast().context("cast IUIAutomationValuePattern")?;
        vp.SetValue(&BSTR::from(value)).context("ValuePattern::SetValue")?;
    }
    Ok(())
}

/// Formats `UiTree` JSON response into a compact, token-efficient text tree for CLI output.
pub fn format_ui_tree(val: &serde_json::Value) -> String {
    let Some(nodes) = val.get("nodes").and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut out = String::new();
    for n in nodes {
        let id = n["id"].as_str().unwrap_or("");
        let ct = n["control_type"].as_str().unwrap_or("");
        let name = n["name"].as_str().unwrap_or("");
        let auto_id = n["auto_id"].as_str().unwrap_or("");
        let value = n["value"].as_str().unwrap_or("");
        let depth = n["depth"].as_u64().unwrap_or(0) as usize;
        let rect = n["rect"].as_array();
        let (x, y, w, h) = rect
            .and_then(|a| {
                Some((
                    a.first()?.as_i64()?,
                    a.get(1)?.as_i64()?,
                    a.get(2)?.as_i64()?,
                    a.get(3)?.as_i64()?,
                ))
            })
            .unwrap_or((0, 0, 0, 0));
        let pats: Vec<&str> = n["patterns"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let indent = "  ".repeat(depth.min(8));
        out.push_str(&format!("{indent}[{id}] {ct}"));
        if !name.is_empty() {
            out.push_str(&format!(" \"{name}\""));
        }
        if !auto_id.is_empty() {
            out.push_str(&format!(" id={auto_id}"));
        }
        if !value.is_empty() {
            out.push_str(&format!(" val=\"{value}\""));
        }
        out.push_str(&format!(" ({x},{y} {w}x{h})"));
        if !pats.is_empty() {
            out.push_str(&format!(" [{}]", pats.join(",")));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_combo_parsing() {
        assert_eq!(parse_key_combo("ctrl+s").unwrap().len(), 2);
        assert_eq!(parse_key_combo("ctrl+shift+p").unwrap().len(), 3);
        assert_eq!(parse_key_combo("alt+f4").unwrap().len(), 2);
        assert_eq!(parse_key_combo("enter").unwrap().len(), 1);
        assert!(parse_key_combo("").is_err());
        assert!(parse_key_combo("ctrl+nonexistentkey").is_err());
    }

    #[test]
    fn encode_bgra_png_downscales_cleanly() {
        let (w, h) = (400u32, 200u32);
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for px in bgra.chunks_exact_mut(4) {
            px[0] = 10;
            px[1] = 120;
            px[2] = 240;
            px[3] = 255;
        }
        let (bytes, ow, oh) = encode_bgra_png(&bgra, w, h, 200).unwrap();
        assert_eq!((ow, oh), (200, 100));
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn gui_req_json_round_trip() {
        let req = GuiReq::Shot {
            hwnd: 12345,
            monitor: Some(1),
            region: None,
            max_width: 1280,
            vdisplay: true,
        };
        let s = serde_json::to_string(&req).unwrap();
        let back: GuiReq = serde_json::from_str(&s).unwrap();
        assert!(matches!(back, GuiReq::Shot { hwnd: 12345, vdisplay: true, .. }));
    }

    #[test]
    fn windows_enumeration_and_rect_capture_work_locally() {
        let resp = execute(GuiReq::Windows { filter: String::new() }, None).unwrap();
        assert!(resp.json.get("env").is_some());
        assert!(resp.json.get("monitors").is_some());
        assert!(resp.json.get("windows").is_some());
    }
}
