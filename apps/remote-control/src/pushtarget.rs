//! Where a file dropped on the viewer lands on this computer: the folder
//! under the drop point, like Explorer's own copy and paste.
//!
//! The viewer sends the point in this computer's virtual-screen pixels (the
//! stream it shows mapped back through the display it streamed). `resolve`
//! looks at the window there: the desktop (and a folder icon on it) saves to
//! the desktop or that folder; an Explorer window saves to the folder it
//! shows; anything else (or an unknown point) saves to the desktop.
//!
//! Shell COM is used (`IShellWindows`) because an Explorer window's folder is
//! not in its title bar. The call runs off the reactor and follows the input
//! desktop first, as the input thread does.

use std::{ffi::c_void, path::PathBuf};

use windows::{
    Win32::{
        Foundation::{HWND, POINT},
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4},
        },
        UI::{
            Accessibility::{CUIAutomation, IUIAutomation, UIA_ListItemControlTypeId},
            Shell::{
                FOLDERID_Desktop, IWebBrowser, IWebBrowser2, IWebBrowserApp, IShellWindows, KF_FLAG_DEFAULT,
                SHGetKnownFolderPath, ShellWindows,
            },
            WindowsAndMessaging::{GA_ROOT, GetAncestor, GetClassNameW, WindowFromPoint},
        },
    },
    core::Interface,
};

use crate::{log, term_proc};

/// The folder for a drop at `point` (this computer's virtual-screen pixels).
/// `None`, or no filesystem folder under the point, means the desktop.
pub fn resolve(point: Option<(i32, i32)>, service: bool) -> PathBuf {
    let desktop = desktop_folder(service);
    let Some((x, y)) = point else {
        return desktop;
    };
    match folder_at(x, y, &desktop) {
        Some(p) if p.is_dir() => p,
        _ => desktop,
    }
}

/// The Explorer window's folder, the desktop, or a folder icon on it.
fn folder_at(x: i32, y: i32, desktop: &std::path::Path) -> Option<PathBuf> {
    // The input thread re-attaches per command; a blocking thread here owns
    // no windows, so the switch is allowed. Plain hosts do not follow.
    let _ = crate::desktop::follow();
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let found = unsafe { folder_at_inner(x, y, desktop) };
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    found
}

unsafe fn folder_at_inner(x: i32, y: i32, desktop: &std::path::Path) -> Option<PathBuf> {
    let under = unsafe { WindowFromPoint(POINT { x, y }) };
    if under.is_invalid() {
        return None;
    }
    let top = unsafe { GetAncestor(under, GA_ROOT) };
    if top.is_invalid() {
        return None;
    }
    let class = class_name(top);
    if class == "CabinetWClass" || class == "ExploreWClass" {
        let folder = explorer_folder(top).filter(|p| p.is_dir())?;
        // A subfolder item under the point wins over the window's folder.
        return item_folder(x, y, &folder).or(Some(folder));
    }
    if class == "Progman" || class == "WorkerW" {
        if let Some(folder) = item_folder(x, y, desktop) {
            return Some(folder);
        }
        return Some(desktop.to_path_buf());
    }
    None
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The folder item under the point, named by UI Automation. No
/// `LVM_HITTEST`/`LVM_GETITEMTEXTW` here: those take pointers and Explorer
/// would read them in its own process, which crashes it.
fn item_folder(x: i32, y: i32, parent: &std::path::Path) -> Option<PathBuf> {
    unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).ok()?;
        let element = uia.ElementFromPoint(POINT { x, y }).ok()?;
        if element.CurrentControlType().ok()? != UIA_ListItemControlTypeId {
            return None;
        }
        let name = element.CurrentName().ok()?.to_string();
        if name.is_empty() {
            return None;
        }
        let folder = parent.join(name);
        folder.is_dir().then_some(folder)
    }
}

/// The folder an Explorer window shows, from the shell window collection.
fn explorer_folder(top: HWND) -> Option<PathBuf> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let count = windows.Count().ok()?;
        for i in 0..count {
            let index = variant_i4(i);
            let Ok(disp) = windows.Item(&index) else {
                continue;
            };
            let Ok(web) = disp.cast::<IWebBrowser2>() else {
                continue;
            };
            let Ok(app) = web.cast::<IWebBrowserApp>() else {
                continue;
            };
            let Ok(hwnd) = app.HWND() else {
                continue;
            };
            if HWND(hwnd.0 as *mut c_void) != top {
                continue;
            }
            let Ok(browser) = web.cast::<IWebBrowser>() else {
                continue;
            };
            let Ok(url) = browser.LocationURL() else {
                continue;
            };
            return url_path(&url.to_string()).filter(|p| p.is_dir());
        }
    }
    None
}

/// `file:///C:/资料/` → `C:\资料`; Explorer percent-encodes UTF-8, which
/// `PathCreateFromUrlW` would decode as ANSI bytes, so do it here.
fn url_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost/").unwrap_or(rest);
    let rest = String::from_utf8_lossy(&percent_decode(rest)).replace('/', "\\");
    let path = if let Some(local) = rest.strip_prefix('\\') {
        if !local.as_bytes().get(1).is_some_and(|&c| c == b':') {
            return None;
        }
        local.to_string()
    } else if rest.contains('\\') {
        format!("\\\\{rest}")
    } else {
        return None;
    };
    // Explorer's folder URLs end with a slash; a drive root keeps its own.
    let path = if path.len() > 3 && path.ends_with('\\') {
        path[..path.len() - 1].to_string()
    } else {
        path
    };
    Some(PathBuf::from(path))
}

fn percent_decode(s: &str) -> Vec<u8> {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(hi), Some(lo)) = (b.get(i + 1).and_then(|c| hex(*c)), b.get(i + 2).and_then(|c| hex(*c)))
        {
            out.push(hi * 16 + lo);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn variant_i4(v: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: v },
            }),
        },
    }
}

/// The console user's desktop folder (the service writes as its user).
pub fn desktop_folder(service: bool) -> PathBuf {
    let found = term_proc::as_user(service, || unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    })
    .ok()
    .flatten();
    found
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop")))
        .unwrap_or_else(|| {
            log!("pushtarget: no desktop folder found; using the temp folder");
            std::env::temp_dir()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_url_becomes_a_windows_path() {
        assert_eq!(url_path("file:///C:/Users/x/Desktop/").unwrap(), PathBuf::from(r"C:\Users\x\Desktop"));
        assert_eq!(url_path("file:///D:/%E8%B5%84%E6%96%99/").unwrap(), PathBuf::from(r"D:\资料"));
        assert_eq!(url_path("file://server/share/dir/").unwrap(), PathBuf::from(r"\\server\share\dir"));
        assert!(url_path("shell:Home").is_none());
    }

    #[test]
    fn the_desktop_folder_is_a_folder() {
        assert!(desktop_folder(false).is_dir());
    }
}
