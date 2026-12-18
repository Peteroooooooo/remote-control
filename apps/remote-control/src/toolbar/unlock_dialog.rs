//! Native Win32 modal password dialog for setting/updating a Mac lock-screen password.
//!
//! Plaintext password buffers are wrapped in `Zeroizing`, cleared from the Win32 `EDIT`
//! control immediately after reading, and never logged (not even their lengths).

use std::ptr::null_mut;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            COLOR_BTNFACE, CreateFontW, DEFAULT_CHARSET, DeleteObject, HBRUSH, HFONT,
            OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, FF_DONTCARE,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{EnableWindow, SetFocus},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use zeroize::Zeroizing;

use crate::{
    gdi,
    i18n::tr,
    log,
    proto::{MAX_UNLOCK_PASSWORD_BYTES, Msg},
    quality, window,
};

const DIALOG_CLASS: PCWSTR = w!("remote-control-mac-unlock-dialog");
const IDC_EDIT: isize = 1001;
const EM_SETLIMITTEXT: u32 = 0x00C5;
const ES_PASSWORD: u32 = 0x0020;
const ES_AUTOHSCROLL: u32 = 0x0080;
const BS_PUSHBUTTON: u32 = 0x0000;
const BS_DEFPUSHBUTTON: u32 = 0x0001;
const SS_LEFT: u32 = 0x0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PasswordValidationError {
    Empty,
    TooLong,
    InvalidChar,
}

/// Validates a Mac lock-screen password: non-empty, <= `MAX_UNLOCK_PASSWORD_BYTES`,
/// and printable ASCII (`0x20..=0x7E`) only.
pub(super) fn validate_unlock_password(password: &str) -> Result<(), PasswordValidationError> {
    if password.is_empty() {
        return Err(PasswordValidationError::Empty);
    }
    if password.len() > MAX_UNLOCK_PASSWORD_BYTES {
        return Err(PasswordValidationError::TooLong);
    }
    if !password.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return Err(PasswordValidationError::InvalidChar);
    }
    Ok(())
}

struct DialogState {
    edit: HWND,
    result: Option<Zeroizing<String>>,
    done: bool,
}

struct FontGuard(HFONT);

impl Drop for FontGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}

struct DialogStateGuard(*mut DialogState);

impl DialogStateGuard {
    fn into_box(mut self) -> Box<DialogState> {
        let ptr = std::mem::replace(&mut self.0, std::ptr::null_mut());
        unsafe { Box::from_raw(ptr) }
    }
}

impl Drop for DialogStateGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                drop(Box::from_raw(self.0));
            }
        }
    }
}

struct DialogWindowGuard {
    hwnd: HWND,
    edit: HWND,
}

impl Drop for DialogWindowGuard {
    fn drop(&mut self) {
        clear_edit_control(self.edit);
        if !self.hwnd.is_invalid() {
            unsafe {
                if IsWindow(Some(self.hwnd)).as_bool() {
                    SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }
}

struct OwnerEnableGuard {
    owner: HWND,
    active: bool,
}

impl Drop for OwnerEnableGuard {
    fn drop(&mut self) {
        if self.active && !self.owner.is_invalid() {
            unsafe {
                if IsWindow(Some(self.owner)).as_bool() {
                    let _ = EnableWindow(self.owner, true);
                    let _ = SetForegroundWindow(self.owner);
                }
            }
        }
    }
}

/// Opens the native Win32 password dialog, saves the password via DPAPI vault,
/// and when `enable_auto_unlock` is true, enables auto-unlock for the current peer
/// and immediately sends `Msg::UnlockMac` if the Mac host is currently locked.
pub(super) fn prompt_and_save_unlock_password(owner: HWND, enable_auto_unlock: bool) {
    if window::is_closed()
        || window::close_requested()
        || !window::input()
        || !quality::host_mac()
        || !window::privacy_allowed()
        || !crate::vault::supported()
    {
        return;
    }
    let Some(peer_id) = quality::current_device_id() else {
        return;
    };
    let epoch = crate::view::session_epoch();

    window::release_remote_keys();
    window::release_mouse_capture();

    let has_existing = crate::vault::has_password(&peer_id);
    let Some(mut pw) = prompt_password_modal(owner, has_existing, epoch) else {
        return;
    };

    if crate::view::session_epoch() != epoch
        || window::is_closed()
        || window::close_requested()
        || !window::input()
        || !quality::host_mac()
        || !window::privacy_allowed()
        || quality::current_device_id().as_deref() != Some(peer_id.as_str())
    {
        drop(pw);
        return;
    }

    if let Err(e) = crate::vault::set_password(&peer_id, &pw) {
        drop(pw);
        log!("mac unlock: failed to save password to vault: {e:#}");
        show_error_box(
            owner,
            tr("保存密码失败", "Failed to Save Password"),
            tr(
                "无法通过 Windows DPAPI 保存密码，请检查本机用户凭据存储后重试。",
                "Could not save the password with Windows DPAPI. Please check your local user storage and try again.",
            ),
        );
        return;
    }

    super::invalidate_unlock_cache();

    if enable_auto_unlock {
        if !quality::set_auto_unlock_for(&peer_id, true) {
            drop(pw);
            log!("mac unlock: failed to persist auto-unlock preference");
            quality::set_unlock_status_text(Some(
                tr("自动解锁设置未能保存到磁盘", "Failed to save auto-unlock setting").into(),
            ));
            show_error_box(
                owner,
                tr("保存设置失败", "Failed to Save Setting"),
                tr(
                    "密码已加密保存，但自动解锁偏好未能写入磁盘，请检查配置目录权限后重试。",
                    "The password was saved, but the auto-unlock preference could not be saved to disk. Check config permissions and try again.",
                ),
            );
            super::refresh();
            return;
        }
        if crate::view::session_epoch() != epoch
            || window::is_closed()
            || window::close_requested()
        {
            drop(pw);
            return;
        }
        if crate::view::host_locked() && quality::host_mac() && quality::can_unlock() {
            quality::set_unlock_status_text(Some(
                tr("正在自动解锁 Mac…", "Unlocking Mac automatically…").into(),
            ));
            if !window::try_send_ctrl(Msg::UnlockMac {
                password: std::mem::take(&mut *pw),
            }) {
                quality::set_unlock_status_text(None);
            }
        } else {
            quality::set_unlock_status_text(None);
        }
    } else {
        quality::set_unlock_status_text(None);
    }
    drop(pw);
    super::refresh();
}

pub(super) fn show_error_box(parent: HWND, title: &str, msg: &str) {
    if window::is_closed() || window::close_requested() {
        return;
    }
    let parent_opt =
        (!parent.is_invalid() && unsafe { IsWindow(Some(parent)).as_bool() }).then_some(parent);
    unsafe {
        MessageBoxW(
            parent_opt,
            &HSTRING::from(msg),
            &HSTRING::from(title),
            MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
        );
    }
}

fn create_ui_font(px: &dyn Fn(i32) -> i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px(14),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Microsoft YaHei UI"),
        )
    }
}

fn clear_edit_control(edit: HWND) {
    if !edit.is_invalid() {
        unsafe {
            if IsWindow(Some(edit)).as_bool() {
                let _ = SetWindowTextW(edit, w!(""));
            }
        }
    }
}

fn read_edit_password(edit: HWND) -> Zeroizing<String> {
    unsafe {
        let len = GetWindowTextLengthW(edit);
        if len <= 0 {
            return Zeroizing::new(String::new());
        }
        let mut buf = Zeroizing::new(vec![0u16; (len as usize) + 1]);
        let copied = GetWindowTextW(edit, &mut buf) as usize;
        let text = Zeroizing::new(String::from_utf16_lossy(&buf[..copied]));
        drop(buf);
        text
    }
}

fn prompt_password_modal(owner: HWND, has_existing: bool, epoch: u64) -> Option<Zeroizing<String>> {
    if window::is_closed() || window::close_requested() || crate::view::session_epoch() != epoch {
        return None;
    }
    unsafe {
        let inst = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(dialog_wndproc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as *mut _),
            lpszClassName: DIALOG_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let owner_valid = !owner.is_invalid() && IsWindow(Some(owner)).as_bool();
        let px = gdi::scale(owner);
        let client_w = px(420);
        let client_h = px(176);

        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let ex_style = WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE;
        let mut wr = RECT { left: 0, top: 0, right: client_w, bottom: client_h };
        let _ = AdjustWindowRectEx(&mut wr, style, false, ex_style);
        let win_w = wr.right - wr.left;
        let win_h = wr.bottom - wr.top;

        let (x, y) = if owner_valid {
            let mut or = RECT::default();
            if GetWindowRect(owner, &mut or).is_ok() {
                (
                    or.left + ((or.right - or.left) - win_w) / 2,
                    or.top + ((or.bottom - or.top) - win_h) / 2,
                )
            } else {
                (CW_USEDEFAULT, CW_USEDEFAULT)
            }
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT)
        };

        // Drop order is reverse of declaration: owner_guard -> dlg_guard -> state_guard -> font_guard.
        // Raw ownership avoids `Box` `noalias` UB across Win32 callbacks and guarantees
        // `GWLP_USERDATA` is cleared and the dialog destroyed before `DialogState` or `HFONT` drop.
        let font_guard = FontGuard(create_ui_font(&px));
        let state_ptr = Box::into_raw(Box::new(DialogState {
            edit: HWND::default(),
            result: None,
            done: false,
        }));
        let state_guard = DialogStateGuard(state_ptr);

        let title = if has_existing {
            tr("修改 Mac 锁屏密码", "Change Mac Lock-Screen Password")
        } else {
            tr("设置 Mac 锁屏密码", "Set Mac Lock-Screen Password")
        };

        let dlg = CreateWindowExW(
            ex_style,
            DIALOG_CLASS,
            &HSTRING::from(title),
            style,
            x,
            y,
            win_w,
            win_h,
            owner_valid.then_some(owner),
            None,
            Some(inst.into()),
            Some(state_ptr as *const _),
        )
        .ok()?;
        let mut dlg_guard = DialogWindowGuard { hwnd: dlg, edit: HWND::default() };

        let pad = px(18);
        let inner_w = client_w - pad * 2;

        let desc = tr(
            "密码将通过 Windows DPAPI 仅加密保存在本机，仅支持已登录后锁屏的 ASCII 密码。",
            "Password is encrypted locally with Windows DPAPI. Only printable ASCII passwords for a signed-in lock screen are supported.",
        );
        let lbl = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            &HSTRING::from(desc),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT),
            pad,
            px(16),
            inner_w,
            px(44),
            Some(dlg),
            None,
            Some(inst.into()),
            None,
        )
        .ok()?;

        let edit = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_PASSWORD | ES_AUTOHSCROLL),
            pad,
            px(68),
            inner_w,
            px(28),
            Some(dlg),
            Some(HMENU(IDC_EDIT as *mut _)),
            Some(inst.into()),
            None,
        )
        .ok()?;
        dlg_guard.edit = edit;
        std::ptr::addr_of_mut!((*state_ptr).edit).write(edit);

        let btn_w = px(88);
        let btn_h = px(30);
        let btn_y = client_h - pad - btn_h;
        let cancel_x = client_w - pad - btn_w;
        let ok_x = cancel_x - px(10) - btn_w;

        let ok_btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            &HSTRING::from(tr("保存", "Save")),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON),
            ok_x,
            btn_y,
            btn_w,
            btn_h,
            Some(dlg),
            Some(HMENU(IDOK.0 as isize as *mut _)),
            Some(inst.into()),
            None,
        )
        .ok()?;

        let cancel_btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            &HSTRING::from(tr("取消", "Cancel")),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON),
            cancel_x,
            btn_y,
            btn_w,
            btn_h,
            Some(dlg),
            Some(HMENU(IDCANCEL.0 as isize as *mut _)),
            Some(inst.into()),
            None,
        )
        .ok()?;

        if !font_guard.0.is_invalid() {
            let font_wp = WPARAM(font_guard.0.0 as usize);
            for ctrl in [lbl, edit, ok_btn, cancel_btn] {
                let _ = SendMessageW(ctrl, WM_SETFONT, Some(font_wp), Some(LPARAM(1)));
            }
        }
        let _ = SendMessageW(
            edit,
            EM_SETLIMITTEXT,
            Some(WPARAM(MAX_UNLOCK_PASSWORD_BYTES)),
            Some(LPARAM(0)),
        );

        if owner_valid {
            let _ = EnableWindow(owner, false);
        }
        let owner_guard = OwnerEnableGuard { owner, active: owner_valid };
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = SetForegroundWindow(dlg);
        let _ = SetFocus(Some(edit));

        let mut msg = MSG::default();
        let mut quit_code: Option<i32> = None;
        while !std::ptr::addr_of!((*state_ptr).done).read()
            && !window::is_closed()
            && !window::close_requested()
            && crate::view::session_epoch() == epoch
        {
            let ret = GetMessageW(&mut msg, None, 0, 0);
            if ret.0 <= 0 {
                if ret.0 == 0 {
                    quit_code = Some(msg.wParam.0 as i32);
                }
                break;
            }
            if window::is_closed()
                || window::close_requested()
                || crate::view::session_epoch() != epoch
            {
                if msg.hwnd != dlg && !IsChild(dlg, msg.hwnd).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                break;
            }
            if !IsDialogMessageW(dlg, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        drop(owner_guard);
        drop(dlg_guard);
        let mut state = state_guard.into_box();
        let result = if !window::is_closed()
            && !window::close_requested()
            && crate::view::session_epoch() == epoch
        {
            state.result.take()
        } else {
            None
        };
        drop(state);
        drop(font_guard);

        if let Some(code) = quit_code {
            PostQuitMessage(code);
        }

        result
    }
}

unsafe extern "system" fn dialog_wndproc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }

        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        // Never hold `&mut DialogState` across `MessageBoxW` or `DestroyWindow`:
        // both synchronously re-enter `dialog_wndproc` on this thread.
        let edit = (*ptr).edit;

        match msg {
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as i32;
                if id == IDOK.0 {
                    let pw = read_edit_password(edit);
                    match validate_unlock_password(&pw) {
                        Ok(()) => {
                            clear_edit_control(edit);
                            (*ptr).result = Some(pw);
                            (*ptr).done = true;
                            let _ = DestroyWindow(hwnd);
                        }
                        Err(PasswordValidationError::Empty) => {
                            drop(pw);
                            show_error_box(
                                hwnd,
                                tr("密码无效", "Invalid Password"),
                                tr("密码不能为空。", "Password cannot be empty."),
                            );
                            if IsWindow(Some(edit)).as_bool() {
                                let _ = SetFocus(Some(edit));
                            }
                        }
                        Err(PasswordValidationError::TooLong | PasswordValidationError::InvalidChar) => {
                            drop(pw);
                            show_error_box(
                                hwnd,
                                tr("密码无效", "Invalid Password"),
                                tr(
                                    "仅支持不超过 256 字节的可打印 ASCII 密码。",
                                    "Only printable ASCII passwords up to 256 bytes are supported.",
                                ),
                            );
                            if IsWindow(Some(edit)).as_bool() {
                                let _ = SetFocus(Some(edit));
                            }
                        }
                    }
                    LRESULT(0)
                } else if id == IDCANCEL.0 {
                    clear_edit_control(edit);
                    (*ptr).done = true;
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                } else {
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
            }
            WM_CLOSE => {
                clear_edit_control(edit);
                (*ptr).done = true;
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, null_mut::<DialogState>() as isize);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
