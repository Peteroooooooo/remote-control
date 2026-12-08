//! macOS: the host's windows for the viewer's window list (phones show it as
//! a task switcher), from the window server (`CGWindowListCopyWindowInfo`).
//! A window's "hwnd" is its CoreGraphics window number. Titles need the
//! screen recording permission, which capturing needs anyway. Raising and
//! moving windows go through the Accessibility API.

#![allow(dead_code, non_upper_case_globals)]

use std::ffi::c_void;

use objc2::{AnyThread, rc::autoreleasepool};
use objc2_app_kit::{NSApplicationActivationOptions, NSBitmapImageFileType, NSBitmapImageRep, NSRunningApplication};
use objc2_foundation::NSDictionary;

use crate::{
    macmedia::{
        CFArrayGetCount, CFArrayGetValueAtIndex, CFDictionaryGetValue, CFDictionaryRef, CFNumberGetValue, CFRelease,
        CFStringRef, CFTypeRef, Cf, cf_str, kCFNumberFloat64Type, kCFNumberSInt64Type, string_of,
    },
    macsys::{self, CGPoint, CGRect, CGSize, Rect},
    proto::{MonitorDesc, WindowDesc},
};

const kCGWindowListOptionOnScreenOnly: u32 = 1 << 0;
const kCGWindowListExcludeDesktopElements: u32 = 1 << 4;
const kCGWindowListOptionIncludingWindow: u32 = 1 << 3;
const kCGNullWindowID: u32 = 0;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGWindowNumber: CFStringRef;
    static kCGWindowOwnerPID: CFStringRef;
    static kCGWindowOwnerName: CFStringRef;
    static kCGWindowName: CFStringRef;
    static kCGWindowLayer: CFStringRef;
    static kCGWindowBounds: CFStringRef;
    static kCGWindowAlpha: CFStringRef;
    static kCGWindowIsOnscreen: CFStringRef;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut CGRect) -> bool;
}

type AXUIElementRef = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(e: AXUIElementRef, attr: CFStringRef, out: *mut CFTypeRef) -> i32;
    fn AXUIElementSetAttributeValue(e: AXUIElementRef, attr: CFStringRef, value: CFTypeRef) -> i32;
    fn AXUIElementPerformAction(e: AXUIElementRef, action: CFStringRef) -> i32;
    fn AXValueCreate(ty: u32, value: *const c_void) -> CFTypeRef;
    fn AXValueGetValue(v: CFTypeRef, ty: u32, out: *mut c_void) -> bool;
}

const kAXValueCGPointType: u32 = 1;
const kAXValueCGSizeType: u32 = 2;

struct Info {
    id: u32,
    pid: i32,
    owner: String,
    title: String,
    layer: i64,
    alpha: f64,
    frame: CGRect,
}

fn number(d: CFDictionaryRef, key: CFStringRef) -> Option<i64> {
    let v = unsafe { CFDictionaryGetValue(d, key) };
    if v.is_null() {
        return None;
    }
    let mut n = 0i64;
    unsafe { CFNumberGetValue(v, kCFNumberSInt64Type, &mut n as *mut i64 as *mut c_void) }.then_some(n)
}

fn float(d: CFDictionaryRef, key: CFStringRef) -> Option<f64> {
    let v = unsafe { CFDictionaryGetValue(d, key) };
    if v.is_null() {
        return None;
    }
    let mut n = 0f64;
    unsafe { CFNumberGetValue(v, kCFNumberFloat64Type, &mut n as *mut f64 as *mut c_void) }.then_some(n)
}

/// On-screen windows, front to back.
fn windows(only: Option<u32>) -> Vec<Info> {
    let mut out = Vec::new();
    unsafe {
        let arr = match only {
            Some(id) => CGWindowListCopyWindowInfo(kCGWindowListOptionIncludingWindow, id),
            None => CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID),
        };
        if arr.is_null() {
            return out;
        }
        for i in 0..CFArrayGetCount(arr) {
            let d = CFArrayGetValueAtIndex(arr, i);
            let mut frame = CGRect::default();
            let b = CFDictionaryGetValue(d, kCGWindowBounds);
            if b.is_null() || !CGRectMakeWithDictionaryRepresentation(b, &mut frame) {
                continue;
            }
            out.push(Info {
                id: number(d, kCGWindowNumber).unwrap_or(0) as u32,
                pid: number(d, kCGWindowOwnerPID).unwrap_or(0) as i32,
                owner: string_of(CFDictionaryGetValue(d, kCGWindowOwnerName)).unwrap_or_default(),
                title: string_of(CFDictionaryGetValue(d, kCGWindowName)).unwrap_or_default(),
                layer: number(d, kCGWindowLayer).unwrap_or(0),
                alpha: float(d, kCGWindowAlpha).unwrap_or(1.0),
                frame,
            });
        }
        CFRelease(arr);
    }
    out
}

/// Ordinary app windows: layer 0, visible, not tiny, not ours.
fn is_app_window(w: &Info) -> bool {
    w.layer == 0
        && w.alpha > 0.01
        && w.frame.size.width >= 64.0
        && w.frame.size.height >= 48.0
        && w.pid as u32 != std::process::id()
        && !matches!(w.owner.as_str(), "Window Server" | "Dock" | "Control Center" | "Notification Center")
}

fn bundle_id(pid: i32) -> Option<String> {
    autoreleasepool(|_| {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        app.bundleIdentifier().map(|s| s.to_string())
    })
}

/// The display (index in `monitors`) a window's centre is on.
fn monitor_of(frame: &CGRect, monitors: &[MonitorDesc]) -> (u8, Rect) {
    let (cx, cy) = (frame.origin.x + frame.size.width / 2.0, frame.origin.y + frame.size.height / 2.0);
    let rects: Vec<Rect> = monitors
        .iter()
        .map(|m| m.name.parse::<u32>().map(macsys::display_bounds).unwrap_or_default())
        .collect();
    let idx = rects
        .iter()
        .position(|r| cx >= r.left as f64 && cx < r.right as f64 && cy >= r.top as f64 && cy < r.bottom as f64)
        .unwrap_or(0);
    (idx as u8, rects.get(idx).copied().unwrap_or_default())
}

fn norm(v: f64, origin: i32, len: i32) -> u16 {
    if len <= 0 {
        return 0;
    }
    (((v - origin as f64) / len as f64) * 65535.0).round().clamp(0.0, 65535.0) as u16
}

pub fn enumerate(monitors: &[MonitorDesc]) -> Vec<WindowDesc> {
    windows(None)
        .into_iter()
        .filter(is_app_window)
        .map(|w| {
            let (monitor, r) = monitor_of(&w.frame, monitors);
            let f = &w.frame;
            WindowDesc {
                hwnd: w.id as u64,
                app_key: bundle_id(w.pid).unwrap_or_else(|| w.owner.clone()),
                app_name: w.owner.clone(),
                title: if w.title.is_empty() { w.owner.clone() } else { w.title.clone() },
                monitor,
                minimized: false,
                rx: norm(f.origin.x, r.left, r.width()),
                ry: norm(f.origin.y, r.top, r.height()),
                rw: ((f.size.width / r.width().max(1) as f64) * 65535.0).round().clamp(0.0, 65535.0) as u16,
                rh: ((f.size.height / r.height().max(1) as f64) * 65535.0).round().clamp(0.0, 65535.0) as u16,
            }
        })
        .collect()
}

/// A window's frame on the desktop, in points: (x, y, width, height).
pub fn window_frame(hwnd: u64) -> Option<(i32, i32, i32, i32)> {
    let w = windows(Some(hwnd as u32)).into_iter().find(|w| w.id as u64 == hwnd)?;
    let f = w.frame;
    Some((f.origin.x.round() as i32, f.origin.y.round() as i32, f.size.width.round() as i32, f.size.height.round() as i32))
}

pub fn is_window_capturable(hwnd: u64) -> bool {
    windows(None).iter().any(|w| w.id as u64 == hwnd && is_app_window(w))
}

/// The window's place on the desktop (for input), if it is still there.
pub fn window_rect_matching_size(hwnd: u64, _cap_w: u32, _cap_h: u32) -> Option<Rect> {
    let (x, y, w, h) = window_frame(hwnd)?;
    Some(Rect { left: x, top: y, right: x + w, bottom: y + h })
}

/// The Accessibility element of the window with this frame, of app `pid`.
fn ax_window(pid: i32, frame: &CGRect, title: &str) -> Option<Cf> {
    unsafe {
        let app = Cf(AXUIElementCreateApplication(pid));
        if app.is_null() {
            return None;
        }
        let mut list: CFTypeRef = std::ptr::null();
        let attr = cf_str("AXWindows");
        if AXUIElementCopyAttributeValue(app.ptr(), attr.ptr(), &mut list) != 0 || list.is_null() {
            return None;
        }
        let list = Cf(list);
        let pos_attr = cf_str("AXPosition");
        let size_attr = cf_str("AXSize");
        let title_attr = cf_str("AXTitle");
        let mut best = None;
        for i in 0..CFArrayGetCount(list.ptr()) {
            let w = CFArrayGetValueAtIndex(list.ptr(), i);
            let mut p = CGPoint::default();
            let mut s = CGSize::default();
            let mut v: CFTypeRef = std::ptr::null();
            if AXUIElementCopyAttributeValue(w, pos_attr.ptr(), &mut v) == 0 && !v.is_null() {
                AXValueGetValue(v, kAXValueCGPointType, &mut p as *mut CGPoint as *mut c_void);
                CFRelease(v);
            }
            let mut v: CFTypeRef = std::ptr::null();
            if AXUIElementCopyAttributeValue(w, size_attr.ptr(), &mut v) == 0 && !v.is_null() {
                AXValueGetValue(v, kAXValueCGSizeType, &mut s as *mut CGSize as *mut c_void);
                CFRelease(v);
            }
            let same = (p.x - frame.origin.x).abs() < 2.0
                && (p.y - frame.origin.y).abs() < 2.0
                && (s.width - frame.size.width).abs() < 2.0
                && (s.height - frame.size.height).abs() < 2.0;
            if same {
                return Some(Cf::retain(w));
            }
            let mut t: CFTypeRef = std::ptr::null();
            if best.is_none() && AXUIElementCopyAttributeValue(w, title_attr.ptr(), &mut t) == 0 && !t.is_null() {
                if string_of(t).is_some_and(|s| !s.is_empty() && s == title) {
                    best = Some(Cf::retain(w));
                }
                CFRelease(t);
            }
        }
        best
    }
}

pub fn bring_to_front(hwnd: u64) -> bool {
    let Some(w) = windows(Some(hwnd as u32)).into_iter().find(|w| w.id as u64 == hwnd) else {
        return false;
    };
    let activated = autoreleasepool(|_| {
        NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid)
            .is_some_and(|app| app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows))
    });
    if let Some(ax) = ax_window(w.pid, &w.frame, &w.title) {
        let raise = cf_str("AXRaise");
        unsafe { AXUIElementPerformAction(ax.ptr(), raise.ptr()) };
    }
    activated
}

/// Brings the window forward; the display it is on.
pub fn focus_window_only(hwnd: u64, monitors: &[MonitorDesc]) -> Option<u8> {
    let w = windows(Some(hwnd as u32)).into_iter().find(|w| w.id as u64 == hwnd)?;
    bring_to_front(hwnd);
    Some(monitor_of(&w.frame, monitors).0)
}

/// Moves the window to another display, keeping its place on it.
pub fn move_window_to_monitor(hwnd: u64, monitor_idx: u8, monitors: &[MonitorDesc]) -> bool {
    let Some(w) = windows(Some(hwnd as u32)).into_iter().find(|w| w.id as u64 == hwnd) else {
        return false;
    };
    let Some(dest) = monitors.get(monitor_idx as usize).and_then(|m| m.name.parse::<u32>().ok()).map(macsys::display_bounds) else {
        return false;
    };
    let (_, src) = monitor_of(&w.frame, monitors);
    let fx = if src.width() > 0 { (w.frame.origin.x - src.left as f64) / src.width() as f64 } else { 0.0 };
    let fy = if src.height() > 0 { (w.frame.origin.y - src.top as f64) / src.height() as f64 } else { 0.0 };
    let p = CGPoint {
        x: dest.left as f64 + fx.clamp(0.0, 0.9) * dest.width() as f64,
        y: dest.top as f64 + fy.clamp(0.0, 0.9) * dest.height() as f64,
    };
    let Some(ax) = ax_window(w.pid, &w.frame, &w.title) else { return false };
    unsafe {
        let v = AXValueCreate(kAXValueCGPointType, &p as *const CGPoint as *const c_void);
        if v.is_null() {
            return false;
        }
        let v = Cf(v);
        let attr = cf_str("AXPosition");
        AXUIElementSetAttributeValue(ax.ptr(), attr.ptr(), v.ptr()) == 0
    }
}

/// The app's icon as a 64x64 PNG.
pub fn extract_app_icon_png(hwnd: u64) -> Option<Vec<u8>> {
    let w = windows(Some(hwnd as u32)).into_iter().find(|w| w.id as u64 == hwnd)?;
    autoreleasepool(|_| unsafe {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid)?;
        let icon = app.icon()?;
        let mut rect = objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(64.0, 64.0));
        let cg = icon.CGImageForProposedRect_context_hints(&mut rect, None, None)?;
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
        let props = NSDictionary::new();
        let png = rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)?;
        Some(png.to_vec())
    })
}

/// Window thumbnails are not sent from a Mac yet.
pub fn capture_window_thumb_png(_hwnd: u64) -> Option<Vec<u8>> {
    None
}
