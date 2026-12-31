//! Display, virtual-display, More (`···`), and No-Display popup layouts and painting.

use windows::Win32::{
    Foundation::{COLORREF, POINT, RECT},
    Graphics::Gdi::HFONT,
};

use super::{mac_host, *};
use crate::{
    gdi::{Canvas, rect, rgb},
    i18n::tr,
    proto::{VDRIVER_FAILED, VDRIVER_INSTALLED, VDRIVER_INSTALLING},
    quality, theme,
    viewer_menu::{self, NoDisplayButton, VDISP_HZ_PRESETS, VDISP_RES_PRESETS},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MonFont {
    Regular,
    Bold,
    Small,
    Tiny,
}

#[derive(Clone, Copy)]
pub(super) struct PopupFonts {
    pub(super) regular: HFONT,
    pub(super) bold: HFONT,
    pub(super) small: HFONT,
    pub(super) tiny: HFONT,
}

impl PopupFonts {
    pub(super) fn from_canvas(c: &mut Canvas, px: &dyn Fn(i32) -> i32) -> Self {
        Self {
            regular: c.font(px(13), false),
            bold: c.font_weight(px(14), 600),
            small: c.font(px(12), false),
            tiny: c.font(px(11), false),
        }
    }

    fn pick(self, mf: MonFont) -> HFONT {
        match mf {
            MonFont::Regular => self.regular,
            MonFont::Bold => self.bold,
            MonFont::Small => self.small,
            MonFont::Tiny => self.tiny,
        }
    }
}

/// A red error banner with a dismiss `×` button at the top of a popup menu.
pub(super) fn error_banner(
    elems: &mut Vec<MonElem>,
    px: &dyn Fn(i32) -> i32,
    pal: &Pal,
    pad: i32,
    w: i32,
    y: &mut i32,
    err: &str,
) {
    let bh = px(26);
    let dismiss_w = px(22);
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
        r: rect(w - pad - dismiss_w - px(4), *y + px(2), w - pad - px(6), *y + bh - px(2)),
        radius: px(6),
        text: "×".into(),
        action: MonAction::DismissErr,
        style: BtnStyle::Danger,
        active: false,
        disabled: false,
        font: MonFont::Small,
    });
    *y += bh + px(6);
}

/// `‹  title` back header at the top of a popup sub-view, followed by a separator line.
#[allow(clippy::too_many_arguments)]
pub(super) fn sub_header(
    elems: &mut Vec<MonElem>,
    px: &dyn Fn(i32) -> i32,
    pal: &Pal,
    pad: i32,
    w: i32,
    y: &mut i32,
    title: &str,
    back: MonAction,
) {
    let mh_h = px(26);
    let back_w = px(24);
    elems.push(MonElem::Button {
        r: rect(pad + px(4), *y + px(2), pad + px(4) + back_w, *y + mh_h - px(2)),
        radius: px(6),
        text: String::new(),
        action: back,
        style: BtnStyle::Row,
        active: false,
        disabled: false,
        font: MonFont::Bold,
    });
    elems.push(MonElem::Text {
        r: rect(pad + px(4), *y + px(1), pad + px(4) + back_w, *y + mh_h - px(3)),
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
    *y += mh_h + px(4);
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y: *y });
    *y += px(8);
}

/// A small grey section heading inside a sub-view.
pub(super) fn section_heading(
    elems: &mut Vec<MonElem>,
    px: &dyn Fn(i32) -> i32,
    pal: &Pal,
    pad: i32,
    w: i32,
    y: &mut i32,
    title: &str,
) {
    elems.push(MonElem::Text {
        r: rect(pad + px(10), *y, w - pad - px(10), *y + px(16)),
        text: title.into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    *y += px(20);
}

/// `label ……… [keys]`, with the keycap pill aligned to the right.
#[allow(clippy::too_many_arguments)]
pub(super) fn key_row(
    c: &Canvas,
    f_xs: HFONT,
    elems: &mut Vec<MonElem>,
    px: &dyn Fn(i32) -> i32,
    pal: &Pal,
    pad: i32,
    w: i32,
    y: i32,
    rh: i32,
    label: &str,
    keys: &str,
) {
    let pill_h = px(20);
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
        radius: px(6),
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BtnStyle {
    Row,
    Chip,
    Ghost,
    Primary,
    Danger,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActionIconKind {
    Popout,
    PullWindow,
    Privacy,
    GameMouse,
    ScrollArrows,
    Clipboard,
    Chevron,
    Checkmark,
    Terminal,
    /// Mac host: Force Quit.
    ForceQuit,
    // Mac-parity menu icons
    Key,
    Command,
    ShieldPlus,
    Lock,
    ShieldHalf,
    HelpCircle,
    Display,
    VirtualDisplay,
    Viewfinder,
    Pin,
    TextFormat,
    Route,
    Moon,
    Overlay,
    Unlock,
    Keyboard,
    Laptop,
    DownloadCircle,
    SpeakerSlash,
    Gauge,
    Sparkles,
    Speaker,
    Waveform,
    PlusCircle,
    Trash,
    Minimize,
    Disconnect,
}

pub(super) enum MonElem {
    Fill { r: RECT, radius: i32, fill: Option<u32>, outline: Option<(u32, i32)> },
    PlusIcon { cx: i32, cy: i32, half: i32, color: u32 },
    Line { l: i32, r: i32, y: i32 },
    Text { r: RECT, text: String, color: u32, center: bool, font: MonFont },
    Button {
        r: RECT,
        radius: i32,
        text: String,
        action: MonAction,
        style: BtnStyle,
        active: bool,
        disabled: bool,
        font: MonFont,
    },
    Input { r: RECT, text: String, field: CreateField },
}

pub(super) struct MonLayout {
    pub(super) size: (i32, i32),
    pub(super) elems: Vec<MonElem>,
}

pub(super) fn sync_mon_pref(st: &mut State) {
    let Some(dev) = quality::current_device_id() else { return };
    if st.mon_synced_dev == dev {
        return;
    }
    st.mon_synced_dev = dev.clone();
    let pref = quality::vdisp_pref(&dev);
    st.mon_preset = if pref.auto_mode { MonPreset::Follow } else { MonPreset::Custom };
    st.mon_w_buf = pref.custom_w.to_string();
    st.mon_h_buf = pref.custom_h.to_string();
    st.mon_hz_buf = pref.custom_hz.to_string();
}

pub(super) fn validate_mon_draft(st: &State) -> Result<Option<(u16, u16, u16)>, &'static str> {
    viewer_menu::parse_display_draft(
        st.mon_preset == MonPreset::Follow, &st.mon_w_buf, &st.mon_h_buf, &st.mon_hz_buf,
    )
}

#[allow(clippy::too_many_arguments)]
fn append_vd_create_panel(
    c: &Canvas,
    f_sm: HFONT,
    f_xs: HFONT,
    px: &dyn Fn(i32) -> i32,
    st: &State,
    pal: &Pal,
    w: i32,
    pad_x: i32,
    y: &mut i32,
    cancel_action: MonAction,
    elems: &mut Vec<MonElem>,
) {
    let row_l = pad_x + px(6);
    let lb_w = px(50);
    let lb_r = row_l + lb_w;
    let val_l = lb_r + px(6);
    let val_r = w - pad_x - px(6);
    let ch = px(26);
    let chip_r = ch / 2;

    // Row 1: 规格 (自动 + 分辨率·刷新率 | 自定义)
    *y += px(4);
    elems.push(MonElem::Text {
        r: rect(row_l, *y, lb_r, *y + ch),
        text: tr("规格", "Spec").into(),
        color: pal.text2,
        center: false,
        font: MonFont::Small,
    });
    let follow = quality::follow_vdisplay_spec();
    let auto_lbl = tr("自动", "Auto");
    let auto_spec = format!("{}×{} · {}Hz", follow.width, follow.height, follow.hz);
    let auto_lbl_w = c.text_width(auto_lbl, f_sm);
    let auto_spec_w = c.text_width(&auto_spec, f_xs);
    let auto_w = px(11) + auto_lbl_w + px(5) + auto_spec_w + px(11);
    let follow_on = st.mon_preset == MonPreset::Follow;
    elems.push(MonElem::Button {
        r: rect(val_l, *y, val_l + auto_w, *y + ch),
        radius: chip_r,
        text: String::new(),
        action: MonAction::SetPreset(MonPreset::Follow),
        style: BtnStyle::Chip,
        active: follow_on,
        disabled: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Text {
        r: rect(val_l + px(11), *y, val_l + px(11) + auto_lbl_w + 2, *y + ch),
        text: auto_lbl.into(),
        color: if follow_on { pal.chip_on_fg } else { pal.text },
        center: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Text {
        r: rect(val_l + px(11) + auto_lbl_w + px(5), *y, val_l + auto_w - px(8), *y + ch),
        text: auto_spec,
        color: if follow_on { pal.chip_on_sub } else { pal.text2 },
        center: false,
        font: MonFont::Tiny,
    });

    let cust_lbl = tr("自定义", "Custom");
    let cust_w = c.text_width(cust_lbl, f_sm) + px(20);
    let cx = val_l + auto_w + px(6);
    elems.push(MonElem::Button {
        r: rect(cx, *y, cx + cust_w, *y + ch),
        radius: chip_r,
        text: cust_lbl.into(),
        action: MonAction::SetPreset(MonPreset::Custom),
        style: BtnStyle::Chip,
        active: !follow_on,
        disabled: false,
        font: MonFont::Small,
    });
    *y += ch + px(4);

    let form_err = validate_mon_draft(st).err();
    let invalid = form_err.is_some();
    if !follow_on {
        let cur_w = st.mon_w_buf.trim().parse::<u16>().ok();
        let cur_h = st.mon_h_buf.trim().parse::<u16>().ok();
        let cur_hz = st.mon_hz_buf.trim().parse::<u16>().ok();

        // Row 2: 分辨率 presets
        *y += px(4);
        elems.push(MonElem::Text {
            r: rect(row_l, *y, lb_r, *y + ch),
            text: tr("分辨率", "Size").into(),
            color: pal.text2,
            center: false,
            font: MonFont::Small,
        });
        let mut rx = val_l;
        for &(pw, ph) in VDISP_RES_PRESETS {
            let lbl = format!("{pw}×{ph}");
            let cw = c.text_width(&lbl, f_sm) + px(20);
            if rx > val_l && rx + cw > val_r {
                rx = val_l;
                *y += ch + px(5);
            }
            elems.push(MonElem::Button {
                r: rect(rx, *y, rx + cw, *y + ch),
                radius: chip_r,
                text: lbl,
                action: MonAction::PickRes(pw, ph),
                style: BtnStyle::Chip,
                active: cur_w == Some(pw) && cur_h == Some(ph),
                disabled: false,
                font: MonFont::Small,
            });
            rx += cw + px(5);
        }
        *y += ch + px(5);

        // Row 3: [W] × [H]
        *y += px(4);
        let nw = px(64);
        let xw = px(18);
        elems.push(MonElem::Input {
            r: rect(val_l, *y, val_l + nw, *y + ch),
            text: st.mon_w_buf.clone(),
            field: CreateField::Width,
        });
        elems.push(MonElem::Text {
            r: rect(val_l + nw, *y, val_l + nw + xw, *y + ch),
            text: "×".into(),
            color: pal.text2,
            center: true,
            font: MonFont::Small,
        });
        elems.push(MonElem::Input {
            r: rect(val_l + nw + xw, *y, val_l + nw * 2 + xw, *y + ch),
            text: st.mon_h_buf.clone(),
            field: CreateField::Height,
        });
        *y += ch + px(4);

        // Row 4: 刷新率 presets
        *y += px(4);
        elems.push(MonElem::Text {
            r: rect(row_l, *y, lb_r, *y + ch),
            text: tr("刷新率", "Refresh").into(),
            color: pal.text2,
            center: false,
            font: MonFont::Small,
        });
        let mut hx = val_l;
        for &hz in VDISP_HZ_PRESETS {
            let lbl = hz.to_string();
            let cw = c.text_width(&lbl, f_sm) + px(20);
            if hx > val_l && hx + cw > val_r {
                hx = val_l;
                *y += ch + px(5);
            }
            elems.push(MonElem::Button {
                r: rect(hx, *y, hx + cw, *y + ch),
                radius: chip_r,
                text: lbl,
                action: MonAction::PickHz(hz),
                style: BtnStyle::Chip,
                active: cur_hz == Some(hz),
                disabled: false,
                font: MonFont::Small,
            });
            hx += cw + px(5);
        }
        *y += ch + px(5);

        // Row 5: [Hz] Hz
        *y += px(4);
        elems.push(MonElem::Input {
            r: rect(val_l, *y, val_l + nw, *y + ch),
            text: st.mon_hz_buf.clone(),
            field: CreateField::Hz,
        });
        elems.push(MonElem::Text {
            r: rect(val_l + nw + px(6), *y, val_l + nw + px(28), *y + ch),
            text: "Hz".into(),
            color: pal.text2,
            center: false,
            font: MonFont::Small,
        });
        *y += ch + px(4);

        // Row 6: live validation error
        if let Some(err) = form_err {
            elems.push(MonElem::Text {
                r: rect(val_l, *y, val_r, *y + px(16)),
                text: err.into(),
                color: pal.red_fg,
                center: false,
                font: MonFont::Tiny,
            });
        }
        *y += px(16);
    }

    // Bottom button row
    *y += px(8);
    let bh = px(28);
    let cancel_txt = tr("取消", "Cancel");
    let create_txt = tr("创建", "Create");
    let cancel_w = c.text_width(cancel_txt, f_sm) + px(24);
    let create_w = c.text_width(create_txt, f_sm) + px(28);
    let foot_r = val_r - cancel_w - px(8) - create_w - px(8);
    elems.push(MonElem::Text {
        r: rect(row_l, *y, foot_r, *y + bh),
        text: tr("断开 2 分钟后删除", "Removed 2 min after disconnect").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    elems.push(MonElem::Button {
        r: rect(val_r - create_w - px(8) - cancel_w, *y, val_r - create_w - px(8), *y + bh),
        radius: bh / 2,
        text: cancel_txt.into(),
        action: cancel_action,
        style: BtnStyle::Ghost,
        active: false,
        disabled: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Button {
        r: rect(val_r - create_w, *y, val_r, *y + bh),
        radius: bh / 2,
        text: create_txt.into(),
        action: MonAction::CreateSubmit,
        style: BtnStyle::Primary,
        active: false,
        disabled: invalid,
        font: MonFont::Small,
    });
    *y += bh + px(2);
}

pub(super) use viewer_menu::resolve_monitor_row;

pub(super) fn monitor_create_layout_with_dc(
    c: &Canvas,
    fonts: PopupFonts,
    px: &dyn Fn(i32) -> i32,
    st: &State,
    look: &Look,
    pal: &Pal,
) -> MonLayout {
    let (f_sm, f_xs) = (fonts.small, fonts.tiny);
    let pad = px(8);
    let w = px(376);
    let mut elems = Vec::new();
    let mut y = pad;

    if let Some(err) = look.vdisplay_error.as_ref() {
        error_banner(&mut elems, px, pal, pad, w, &mut y, err);
    }

    let back_header = |elems: &mut Vec<MonElem>, y: i32| {
        let mh_h = px(26);
        let back_w = px(24);
        elems.push(MonElem::Button {
            r: rect(pad + px(4), y + px(2), pad + px(4) + back_w, y + mh_h - px(2)),
            radius: px(6),
            text: String::new(),
            action: MonAction::BackToList,
            style: BtnStyle::Row,
            active: false,
            disabled: false,
            font: MonFont::Bold,
        });
        elems.push(MonElem::Text {
            r: rect(pad + px(4), y + px(1), pad + px(4) + back_w, y + mh_h - px(3)),
            text: "‹".into(),
            color: pal.text,
            center: true,
            font: MonFont::Bold,
        });
        elems.push(MonElem::Text {
            r: rect(pad + px(4) + back_w + px(4), y, w - pad - px(8), y + mh_h),
            text: tr("新建虚拟屏", "New virtual display").into(),
            color: pal.text2,
            center: false,
            font: MonFont::Small,
        });
        mh_h
    };

    match look.vdriver_status {
        VDRIVER_INSTALLED if look.input => {
            y += back_header(&mut elems, y) + px(2);
            append_vd_create_panel(c, f_sm, f_xs, px, st, pal, w, pad, &mut y, MonAction::BackToList, &mut elems);
        }
        VDRIVER_INSTALLING => {
            let mh_h = px(26);
            elems.push(MonElem::Text {
                r: rect(pad + px(8), y, w - pad - px(8), y + mh_h),
                text: tr("新建虚拟屏", "New virtual display").into(),
                color: pal.text3,
                center: false,
                font: MonFont::Small,
            });
            y += mh_h + px(4);
            elems.push(MonElem::Text {
                r: rect(pad + px(10), y, w - pad - px(10), y + px(22)),
                text: tr("正在远程安装虚拟屏驱动…", "Installing virtual display driver…").into(),
                color: pal.text,
                center: false,
                font: MonFont::Regular,
            });
            y += px(24);
            elems.push(MonElem::Text {
                r: rect(pad + px(10), y, w - pad - px(10), y + px(18)),
                text: tr("对方电脑上不会弹窗", "No prompt on remote PC").into(),
                color: pal.text3,
                center: false,
                font: MonFont::Tiny,
            });
            y += px(24);
        }
        _ => {
            y += back_header(&mut elems, y) + px(4);
            let hint = if look.vdriver_status == VDRIVER_FAILED && !look.vdriver_error.is_empty() {
                look.vdriver_error.clone()
            } else if look.host_mac {
                tr("对方 Mac 暂不支持虚拟屏", "Virtual displays are unavailable on this Mac").into()
            } else if look.vdriver_status == VDRIVER_FAILED {
                tr("虚拟屏驱动安装失败", "Virtual display driver install failed").into()
            } else {
                tr("对方未安装虚拟屏驱动", "Virtual display driver not installed").into()
            };
            elems.push(MonElem::Text {
                r: rect(pad + px(10), y, w - pad - px(10), y + px(22)),
                text: hint,
                color: if look.vdriver_status == VDRIVER_FAILED { pal.red_fg } else { pal.text },
                center: false,
                font: MonFont::Regular,
            });
            y += px(28);
            if look.host_mac {
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - px(10), y + px(22)),
                    text: tr("请检查 Mac 端虚拟屏支持状态后重试", "Check virtual display support on the Mac and retry").into(),
                    color: pal.text2,
                    center: false,
                    font: MonFont::Tiny,
                });
                y += px(26);
            } else if !look.host_linux {
                let btxt = if look.vdriver_status == VDRIVER_FAILED {
                    tr("重试安装", "Retry install")
                } else {
                    tr("远程安装", "Install driver")
                };
                let bw = c.text_width(btxt, f_sm) + px(26);
                let bh = px(28);
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - bw - px(16), y + bh),
                    text: tr("安装后即可新建虚拟屏", "Install to add virtual displays").into(),
                    color: pal.text2,
                    center: false,
                    font: MonFont::Tiny,
                });
                if look.input {
                    elems.push(MonElem::Button {
                        r: rect(w - pad - px(6) - bw, y, w - pad - px(6), y + bh),
                        radius: bh / 2,
                        text: btxt.into(),
                        action: MonAction::InstallDriver,
                        style: BtnStyle::Primary,
                        active: false,
                        disabled: false,
                        font: MonFont::Small,
                    });
                }
                y += bh + px(4);
            }
        }
    }
    MonLayout { size: (w, y + pad), elems }
}

pub(super) fn more_guide_layout_with_dc(
    c: &Canvas,
    fonts: PopupFonts,
    px: &dyn Fn(i32) -> i32,
    look: &Look,
    pal: &Pal,
) -> MonLayout {
    if look.host_mac {
        return mac_host::guide_layout(c, fonts, px, pal, look.swap_ctrl_cmd, look.keymap_count > 0);
    }
    more_guide_layout(c, fonts, px, pal)
}

fn more_guide_layout(c: &Canvas, fonts: PopupFonts, px: &dyn Fn(i32) -> i32, pal: &Pal) -> MonLayout {
    let (f_sm, f_xs) = (fonts.small, fonts.tiny);
    let pad = px(6);

    use crate::hotkeys::Action;
    let keys = crate::window::viewer_hotkeys();
    let label = |action| keys.get(action).map_or_else(|| tr("已禁用", "Disabled").to_owned(), |h| h.to_string());
    let shortcuts = [
        (tr("老板模式", "Boss mode"), label(Action::Boss)),
        (tr("全屏 / 退出全屏", "Toggle fullscreen"), label(Action::Fullscreen)),
        (tr("释放键鼠（切回本机）", "Release mouse & keyboard"), label(Action::Release)),
        (tr("切换游戏鼠标", "Toggle game mouse"), label(Action::GameMouse)),
        (tr("上一个标签页", "Previous tab"), label(Action::PrevTab)),
        (tr("下一个标签页", "Next tab"), label(Action::NextTab)),
        (tr("退出游戏鼠标", "Leave game mouse"), tr("长按 Esc", "Hold Esc").to_owned()),
        (tr("退出远程会话", "Close remote session"), label(Action::Quit)),
        (tr("切换远端显示器", "Switch remote display"), "Ctrl+Alt+Shift+←/→/1-9".to_owned()),
        (tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"), label(Action::Sas)),
    ];
    let tips: [&str; 2] = [
        tr("全屏：点击顶部白条展开工具栏，可左右拖动", "Fullscreen: click top pill to expand, drag to move"),
        tr("切回本机：窗口模式点窗外；释放后点画面恢复", "Switch back: click outside; click canvas to resume"),
    ];

    let mut need_w = px(324);
    for (label, key) in &shortcuts {
        let lw = c.text_width(label, f_sm);
        let kw = c.text_width(key, f_xs) + px(14);
        need_w = need_w.max(pad * 2 + px(16) + lw + px(16) + kw + px(8));
    }
    for tip in &tips {
        need_w = need_w.max(pad * 2 + px(24) + c.text_width(tip, f_xs));
    }
    let w = need_w.min(px(380));
    let mut elems = Vec::new();
    let mut y = pad;

    sub_header(&mut elems, px, pal, pad, w, &mut y, tr("使用指南", "User guide"), MonAction::MoreBackFromGuide);
    section_heading(&mut elems, px, pal, pad, w, &mut y, tr("常用快捷键", "Shortcuts"));

    let rh = px(28);
    for (label, key) in shortcuts {
        key_row(c, f_xs, &mut elems, px, pal, pad, w, y, rh, label, &key);
        y += rh;
    }

    y += px(4);
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += px(8);

    // Tips section
    elems.push(MonElem::Text {
        r: rect(pad + px(10), y, w - pad - px(10), y + px(16)),
        text: tr("操作提示", "Tips").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    y += px(18);
    for tip in tips {
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, w - pad - px(10), y + px(20)),
            text: format!("· {tip}"),
            color: pal.text2,
            center: false,
            font: MonFont::Tiny,
        });
        y += px(20);
    }

    MonLayout { size: (w, y + pad), elems }
}

pub(super) fn no_display_card_layout_with_dc(
    c: &Canvas,
    fonts: PopupFonts,
    px: &dyn Fn(i32) -> i32,
    st: &State,
    look: &Look,
    pal: &Pal,
) -> MonLayout {
    let (f, f_sm, f_xs) = (fonts.regular, fonts.small, fonts.tiny);

    let card = viewer_menu::no_display_card(
        look.host_os(), crate::window::detached(), look.input, look.vdriver_status, &look.monitor_list, &look.vdriver_error,
    );
    if card.button == Some(NoDisplayButton::Create) && st.no_disp_create_open {
        let w = px(440);
        let pad_x = px(16);
        let mut elems = Vec::new();
        let mut y = px(18);
        elems.push(MonElem::Text {
            r: rect(pad_x + px(6), y, w - pad_x - px(6), y + px(22)),
            text: tr("对方没有显示器，新建一块虚拟屏", "Remote PC has no display — create one").into(),
            color: pal.text,
            center: false,
            font: MonFont::Bold,
        });
        y += px(28);
        if let Some(err) = &look.vdisplay_error {
            elems.push(MonElem::Text {
                r: rect(pad_x + px(6), y, w - pad_x - px(6), y + px(18)),
                text: err.clone(),
                color: pal.red_fg,
                center: false,
                font: MonFont::Tiny,
            });
            y += px(20);
        }
        append_vd_create_panel(
            c,
            f_sm,
            f_xs,
            px,
            st,
            pal,
            w,
            pad_x,
            &mut y,
            MonAction::CancelNoDisplayCreate,
            &mut elems,
        );
        return MonLayout { size: (w, y + px(14)), elems };
    }

    // Centered hint card
    let w = px(352);
    let pad = px(22);
    let mut elems = Vec::new();
    let mut y = pad;

    elems.push(MonElem::Text {
        r: rect(pad, y, w - pad, y + px(22)),
        text: card.title.into(),
        color: pal.text,
        center: true,
        font: MonFont::Bold,
    });
    y += px(26);
    elems.push(MonElem::Text {
        r: rect(pad, y, w - pad, y + px(18)),
        text: card.detail.into(),
        color: if look.vdriver_status == VDRIVER_FAILED { pal.red_fg } else { pal.text2 },
        center: true,
        font: MonFont::Small,
    });
    y += px(22);

    if let Some(err) = &look.vdisplay_error {
        elems.push(MonElem::Text {
            r: rect(pad, y, w - pad, y + px(18)),
            text: err.clone(),
            color: pal.red_fg,
            center: true,
            font: MonFont::Tiny,
        });
        y += px(20);
    }

    if let Some(button) = card.button {
        let btxt = button.label();
        let action = match button {
            NoDisplayButton::Create => MonAction::OpenNoDisplayCreate,
            NoDisplayButton::Install | NoDisplayButton::Retry => MonAction::InstallDriver,
        };
        y += px(10);
        let bh = px(32);
        let is_add = matches!(action, MonAction::OpenNoDisplayCreate);
        let txt_w = c.text_width(btxt, f);
        let plus_span = if is_add { px(14) } else { 0 };
        let content_w = plus_span + txt_w;
        let bw = (content_w + px(34)).min(w - pad * 2);
        let bl = (w - bw) / 2;
        elems.push(MonElem::Button {
            r: rect(bl, y, bl + bw, y + bh),
            radius: bh / 2,
            text: if is_add { String::new() } else { btxt.into() },
            action,
            style: BtnStyle::Primary,
            active: false,
            disabled: false,
            font: MonFont::Regular,
        });
        if is_add {
            let start_x = bl + (bw - content_w) / 2;
            elems.push(MonElem::PlusIcon {
                cx: start_x + px(4),
                cy: y + bh / 2,
                half: px(4),
                color: 0xffffff,
            });
            elems.push(MonElem::Text {
                r: rect(start_x + plus_span, y, bl + bw - px(8), y + bh),
                text: btxt.into(),
                color: 0xffffff,
                center: false,
                font: MonFont::Regular,
            });
        }
        y += bh;
    }

    MonLayout { size: (w, y + pad), elems }
}

fn paint_display_glyph(c: &Canvas, ox: f32, oy: f32, s: f32, sw: f32, is_virtual: bool, col: COLORREF, alpha: f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let pt = |x: f32, y: f32| (ox + x * s, oy + y * s);
    let seg = |a: (f32, f32), b: (f32, f32)| c.aa_segment(pt(a.0, a.1), pt(b.0, b.1), sw, col, alpha);
    if !is_virtual {
        c.aa_round_rect_stroke([ox + 1.4 * s, oy + 2.0 * s, ox + 12.6 * s, oy + 9.2 * s], 1.6 * s, sw, col, alpha);
        seg((7.0, 9.2), (7.0, 11.4));
        seg((4.6, 11.4), (9.4, 11.4));
    } else {
        let arc = |x: f32, y: f32, r: f32, start: f32, sweep: f32| {
            c.aa_arc(ox + x * s, oy + y * s, r * s, start, sweep, sw, col, alpha);
        };
        arc(3.4, 4.3, 1.8, PI, FRAC_PI_2);
        arc(10.6, 4.3, 1.8, -FRAC_PI_2, FRAC_PI_2);
        arc(10.6, 9.7, 1.8, 0.0, FRAC_PI_2);
        arc(3.4, 9.7, 1.8, FRAC_PI_2, FRAC_PI_2);
        seg((5.8, 2.5), (8.2, 2.5));
        seg((5.8, 11.5), (8.2, 11.5));
        seg((1.6, 6.65), (1.6, 7.35));
        seg((12.4, 6.65), (12.4, 7.35));
    }
}

pub(super) fn paint_display_icon(
    c: &Canvas, cx: f32, cy: f32, size: f32, is_virtual: bool, col: COLORREF, alpha: f32,
) {
    c.flush();
    let s = size / 14.0;
    let sw = (1.35 * s).max(1.0);
    paint_display_glyph(c, cx - 7.0 * s, cy - 7.0 * s, s, sw, is_virtual, col, alpha);
}

pub(super) fn paint_action_icon(c: &Canvas, px: &dyn Fn(i32) -> i32, cx: i32, cy: i32, kind: ActionIconKind, color: u32) {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};

    c.flush();
    let s = px(16) as f32 / 16.0;
    let (ox, oy) = (cx as f32 - 7.0 * s, cy as f32 - 7.0 * s);
    let pt = |x: f32, y: f32| (ox + x * s, oy + y * s);
    let sw = 1.35 * s;
    let col = rgb(color);

    let seg = |a: (f32, f32), b: (f32, f32)| c.aa_segment(pt(a.0, a.1), pt(b.0, b.1), sw, col, 1.0);
    let poly = |pts: &[(f32, f32)]| {
        let mut buf = [(0.0f32, 0.0f32); 16];
        let n = pts.len().min(buf.len());
        for (dst, &(x, y)) in buf[..n].iter_mut().zip(pts.iter()) {
            *dst = pt(x, y);
        }
        c.aa_polyline(&buf[..n], sw, col, 1.0);
    };
    let ring = |x: f32, y: f32, r: f32| c.aa_circle_ring(ox + x * s, oy + y * s, r * s, sw, col, 1.0);
    let disc = |x: f32, y: f32, r: f32| c.aa_disc(ox + x * s, oy + y * s, r * s, col, 1.0);
    let arc = |x: f32, y: f32, r: f32, start: f32, sweep: f32| {
        c.aa_arc(ox + x * s, oy + y * s, r * s, start, sweep, sw, col, 1.0);
    };
    let rrect = |l: f32, t: f32, r: f32, b: f32, rad: f32| {
        c.aa_round_rect_stroke([ox + l * s, oy + t * s, ox + r * s, oy + b * s], rad * s, sw, col, 1.0);
    };
    let rfill = |l: f32, t: f32, r: f32, b: f32, rad: f32| {
        c.aa_round_rect_fill([ox + l * s, oy + t * s, ox + r * s, oy + b * s], rad * s, col, 1.0);
    };
    let quad = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)| {
        c.aa_quad(pt(p0.0, p0.1), pt(p1.0, p1.1), pt(p2.0, p2.1), sw, col, 1.0);
    };

    match kind {
        ActionIconKind::Popout => {
            // Apple SF Symbols `arrow.up.forward.square` with clean corner gap.
            seg((5.7, 2.7), (3.6, 2.7));
            arc(3.6, 4.4, 1.7, -FRAC_PI_2, -FRAC_PI_2);
            seg((1.9, 4.4), (1.9, 10.4));
            arc(3.6, 10.4, 1.7, PI, -FRAC_PI_2);
            seg((3.6, 12.1), (9.6, 12.1));
            arc(9.6, 10.4, 1.7, FRAC_PI_2, -FRAC_PI_2);
            seg((11.3, 10.4), (11.3, 8.3));
            poly(&[(8.4, 2.0), (12.0, 2.0), (12.0, 5.6)]);
            seg((6.6, 7.4), (11.7, 2.3));
        }
        ActionIconKind::PullWindow => {
            // Compact rounded window box with title bar and pull-in arrow.
            rrect(1.6, 2.2, 12.4, 11.8, 1.8);
            seg((1.6, 4.9), (12.4, 4.9));
            seg((9.1, 6.7), (5.2, 9.8));
            poly(&[(5.2, 7.2), (5.2, 9.8), (7.8, 9.8)]);
        }
        ActionIconKind::Privacy => {
            // Apple SF Symbols `eye.slash` proportions.
            quad((1.4, 7.0), (7.0, 1.8), (12.6, 7.0));
            quad((1.4, 7.0), (7.0, 12.2), (12.6, 7.0));
            ring(7.0, 7.0, 1.65);
            seg((2.3, 2.3), (11.7, 11.7));
        }
        ActionIconKind::ScrollArrows => {
            // Vertical up/down scroll arrows (`arrow.up.arrow.down`).
            seg((4.5, 11.5), (4.5, 2.5));
            poly(&[(2.3, 4.7), (4.5, 2.5), (6.7, 4.7)]);
            seg((9.5, 2.5), (9.5, 11.5));
            poly(&[(7.3, 9.3), (9.5, 11.5), (11.7, 9.3)]);
        }
        ActionIconKind::Clipboard => {
            poly(&[(4.6, 3.0), (2.4, 3.0), (2.4, 12.5), (11.6, 12.5), (11.6, 3.0), (9.4, 3.0)]);
            rrect(4.6, 1.4, 9.4, 4.4, 0.9);
        }
        ActionIconKind::Chevron => {
            poly(&[(5.3, 3.3), (8.9, 7.0), (5.3, 10.7)]);
        }
        ActionIconKind::Checkmark => {
            poly(&[(2.4, 7.4), (5.4, 10.4), (11.6, 3.6)]);
        }
        ActionIconKind::GameMouse => {
            // Smooth capsule mouse outline with scroll wheel (`computermouse`).
            rrect(3.4, 1.6, 10.6, 12.4, 3.6);
            seg((7.0, 3.7), (7.0, 5.9));
        }
        ActionIconKind::Terminal => {
            // Rounded terminal >_ glyph.
            rrect(1.4, 2.3, 12.6, 11.7, 1.8);
            poly(&[(3.8, 5.2), (6.1, 7.0), (3.8, 8.8)]);
            seg((7.1, 8.9), (10.2, 8.9));
        }
        ActionIconKind::ForceQuit => {
            // Stop octagon with cross (`xmark.octagon`).
            poly(&[
                (4.7, 1.4), (9.3, 1.4), (12.6, 4.7), (12.6, 9.3),
                (9.3, 12.6), (4.7, 12.6), (1.4, 9.3), (1.4, 4.7), (4.7, 1.4),
            ]);
            seg((5.0, 5.0), (9.0, 9.0));
            seg((9.0, 5.0), (5.0, 9.0));
        }
        ActionIconKind::Key => {
            // Horizontal key (`key.horizontal`) with true circular bow.
            ring(4.3, 7.0, 2.25);
            seg((6.55, 7.0), (12.3, 7.0));
            seg((9.9, 7.0), (9.9, 9.2));
            seg((11.9, 7.0), (11.9, 8.7));
        }
        ActionIconKind::Command => {
            // Mac `⌘` command symbol (`command`) with smooth rounded corner loops.
            let csw = 1.26 * s;
            let cseg = |a: (f32, f32), b: (f32, f32)| c.aa_segment(pt(a.0, a.1), pt(b.0, b.1), csw, col, 1.0);
            let carc = |x: f32, y: f32, r: f32, start: f32, sweep: f32| {
                c.aa_arc(ox + x * s, oy + y * s, r * s, start, sweep, csw, col, 1.0);
            };
            cseg((5.2, 3.55), (5.2, 10.45));
            cseg((8.8, 3.55), (8.8, 10.45));
            cseg((3.55, 5.2), (10.45, 5.2));
            cseg((3.55, 8.8), (10.45, 8.8));
            carc(3.55, 3.55, 1.65, FRAC_PI_2, 1.5 * PI);
            carc(10.45, 3.55, 1.65, PI, 1.5 * PI);
            carc(10.45, 10.45, 1.65, -FRAC_PI_2, 1.5 * PI);
            carc(3.55, 10.45, 1.65, 0.0, 1.5 * PI);
        }
        ActionIconKind::ShieldPlus => {
            // Curved shield with `+` inside.
            poly(&[(2.4, 3.4), (7.0, 1.7), (11.6, 3.4)]);
            quad((2.4, 3.4), (2.4, 9.2), (7.0, 12.4));
            quad((11.6, 3.4), (11.6, 9.2), (7.0, 12.4));
            seg((7.0, 4.9), (7.0, 8.9));
            seg((5.0, 6.9), (9.0, 6.9));
        }
        ActionIconKind::Lock => {
            // Padlock (`lock`) with semicircular shackle and rounded body.
            arc(7.0, 4.4, 2.2, PI, PI);
            seg((4.8, 4.4), (4.8, 6.2));
            seg((9.2, 4.4), (9.2, 6.2));
            rrect(2.9, 6.2, 11.1, 12.1, 1.6);
            seg((7.0, 8.4), (7.0, 9.9));
        }
        ActionIconKind::ShieldHalf => {
            // Curved shield with left-half fill (`shield.lefthalf.filled`).
            poly(&[(2.4, 3.4), (7.0, 1.7), (11.6, 3.4)]);
            quad((2.4, 3.4), (2.4, 9.2), (7.0, 12.4));
            quad((11.6, 3.4), (11.6, 9.2), (7.0, 12.4));
            seg((7.0, 2.0), (7.0, 12.1));
            seg((4.8, 3.8), (4.8, 9.5));
            seg((5.9, 3.1), (5.9, 10.6));
        }
        ActionIconKind::HelpCircle => {
            // Circle with `?` (`questionmark.circle`).
            ring(7.0, 7.0, 5.35);
            arc(7.0, 5.4, 1.55, PI * 1.08, PI * 1.38);
            seg((7.0, 7.0), (7.0, 8.1));
            disc(7.0, 9.95, 0.78);
        }
        ActionIconKind::Display => paint_display_glyph(c, ox, oy, s, sw, false, col, 1.0),
        ActionIconKind::VirtualDisplay => paint_display_glyph(c, ox, oy, s, sw, true, col, 1.0),
        ActionIconKind::Viewfinder => {
            // Four rounded corner brackets (`viewfinder`).
            arc(3.6, 3.6, 1.8, PI, FRAC_PI_2);
            seg((3.6, 1.8), (4.9, 1.8));
            seg((1.8, 3.6), (1.8, 4.9));
            arc(10.4, 3.6, 1.8, -FRAC_PI_2, FRAC_PI_2);
            seg((9.1, 1.8), (10.4, 1.8));
            seg((12.2, 3.6), (12.2, 4.9));
            arc(10.4, 10.4, 1.8, 0.0, FRAC_PI_2);
            seg((12.2, 9.1), (12.2, 10.4));
            seg((9.1, 12.2), (10.4, 12.2));
            arc(3.6, 10.4, 1.8, FRAC_PI_2, FRAC_PI_2);
            seg((3.6, 12.2), (4.9, 12.2));
            seg((1.8, 9.1), (1.8, 10.4));
        }
        ActionIconKind::Pin => {
            // Diagonal pin (`pin`) for Remember Scale.
            seg((7.8, 2.0), (12.0, 6.2));
            poly(&[(8.6, 2.8), (5.7, 5.7), (4.0, 6.1), (7.9, 10.0), (8.3, 8.3), (11.2, 5.4)]);
            seg((5.9, 8.1), (2.2, 11.8));
        }
        ActionIconKind::TextFormat => {
            // Crisp 'A' glyph (`textformat`) for Sharp Text (4:4:4).
            poly(&[(3.0, 11.6), (7.0, 2.4), (11.0, 11.6)]);
            seg((4.5, 8.5), (9.5, 8.5));
        }
        ActionIconKind::Route => {
            // Branching arrow (`arrow.triangle.branch`) with smooth curve.
            seg((3.6, 2.3), (3.6, 11.7));
            quad((3.6, 8.8), (4.2, 5.6), (7.2, 5.6));
            seg((7.2, 5.6), (10.6, 5.6));
            poly(&[(8.6, 3.7), (10.6, 5.6), (8.6, 7.5)]);
        }
        ActionIconKind::Moon => {
            // Crescent moon (`moon`) from two exact intersecting circular arcs.
            let (ocx, ocy, r_out) = (7.0f32, 7.0f32, 5.0f32);
            let (icx, icy, r_in) = (10.4f32, 5.8f32, 4.2f32);
            let (dx, dy) = (icx - ocx, icy - ocy);
            let d = dx.hypot(dy);
            let phi = dy.atan2(dx);
            let alpha = ((r_out * r_out + d * d - r_in * r_in) / (2.0 * r_out * d)).acos();
            let t1 = phi - alpha;
            let t2 = phi + alpha;
            let p1 = (ocx + r_out * t1.cos(), ocy + r_out * t1.sin());
            let p2 = (ocx + r_out * t2.cos(), ocy + r_out * t2.sin());
            let it1 = (p1.1 - icy).atan2(p1.0 - icx);
            let it2 = (p2.1 - icy).atan2(p2.0 - icx);
            let in_sweep = (it1 - it2).rem_euclid(TAU);
            arc(ocx, ocy, r_out, t2, TAU - 2.0 * alpha);
            arc(icx, icy, r_in, it2, in_sweep);
        }
        ActionIconKind::Overlay => {
            // Outer rounded rectangle with filled inset (`rectangle.inset.filled`).
            rrect(1.5, 2.5, 12.5, 11.5, 1.8);
            rfill(3.7, 4.7, 10.3, 9.3, 1.0);
        }
        ActionIconKind::Unlock => {
            // Open padlock (`lock.open`) with raised open shackle and rounded body.
            arc(7.0, 4.0, 2.2, PI, PI * 0.80);
            seg((4.8, 4.0), (4.8, 6.2));
            rrect(2.9, 6.2, 11.1, 12.1, 1.6);
            seg((7.0, 8.4), (7.0, 9.9));
        }
        ActionIconKind::Keyboard => {
            // Compact rounded keyboard (`keyboard`).
            rrect(1.4, 3.3, 12.6, 10.7, 1.7);
            seg((3.5, 5.7), (4.5, 5.7));
            seg((6.5, 5.7), (7.5, 5.7));
            seg((9.5, 5.7), (10.5, 5.7));
            seg((4.2, 8.3), (9.8, 8.3));
        }
        ActionIconKind::Laptop => {
            // Laptop (`laptopcomputer`) with rounded display bezel.
            rrect(2.5, 2.6, 11.5, 9.2, 1.3);
            seg((1.2, 11.1), (12.8, 11.1));
        }
        ActionIconKind::DownloadCircle => {
            // Circle with down arrow (`arrow.down.circle`).
            ring(7.0, 7.0, 5.35);
            seg((7.0, 4.1), (7.0, 9.5));
            poly(&[(4.8, 7.4), (7.0, 9.6), (9.2, 7.4)]);
        }
        ActionIconKind::SpeakerSlash => {
            // Speaker cone with diagonal slash (`speaker.slash`).
            poly(&[(2.1, 5.4), (4.4, 5.4), (7.4, 2.9), (7.4, 11.1), (4.4, 8.6), (2.1, 8.6), (2.1, 5.4)]);
            seg((2.1, 2.1), (11.9, 11.9));
        }
        ActionIconKind::Gauge => {
            // Circular gauge dial with needle and pivot (`gauge.with.needle`).
            arc(7.0, 7.8, 5.1, PI * 0.82, PI * 1.36);
            seg((7.0, 8.6), (9.8, 5.3));
            disc(7.0, 8.6, 1.0);
        }
        ActionIconKind::Sparkles => {
            // SF Symbols `sparkles`: crisp 4-point concave star + delicate accent star.
            quad((6.0, 3.1), (6.45, 7.15), (10.5, 7.6));
            quad((10.5, 7.6), (6.45, 8.05), (6.0, 12.1));
            quad((6.0, 12.1), (5.55, 8.05), (1.5, 7.6));
            quad((1.5, 7.6), (5.55, 7.15), (6.0, 3.1));
            let ssw = 1.15 * s;
            c.aa_segment(pt(10.8, 1.6), pt(10.8, 4.8), ssw, col, 1.0);
            c.aa_segment(pt(9.2, 3.2), pt(12.4, 3.2), ssw, col, 1.0);
        }
        ActionIconKind::Speaker => {
            // Speaker cone with true circular sound waves (`speaker.wave.2`).
            poly(&[(1.7, 5.4), (4.0, 5.4), (7.0, 2.9), (7.0, 11.1), (4.0, 8.6), (1.7, 8.6), (1.7, 5.4)]);
            arc(7.0, 7.0, 2.65, -0.24 * PI, 0.48 * PI);
            arc(7.0, 7.0, 4.85, -0.28 * PI, 0.56 * PI);
        }
        ActionIconKind::Waveform => {
            // Vertical pill bars (`waveform`).
            seg((2.2, 6.0), (2.2, 8.0));
            seg((4.6, 4.0), (4.6, 10.0));
            seg((7.0, 2.0), (7.0, 12.0));
            seg((9.4, 4.2), (9.4, 9.8));
            seg((11.8, 5.8), (11.8, 8.2));
        }
        ActionIconKind::PlusCircle => {
            // Circle with `+` (`plus.circle`).
            ring(7.0, 7.0, 5.35);
            seg((7.0, 4.4), (7.0, 9.6));
            seg((4.4, 7.0), (9.6, 7.0));
        }
        ActionIconKind::Trash => {
            // Crisp SF-Symbols-style outline trash can (`trash`).
            seg((2.0, 3.9), (12.0, 3.9));
            poly(&[(5.2, 3.9), (5.2, 1.9), (8.8, 1.9), (8.8, 3.9)]);
            poly(&[(3.2, 3.9), (3.6, 11.4), (4.4, 12.2), (9.6, 12.2), (10.4, 11.4), (10.8, 3.9)]);
            let rib_w = 0.95 * s;
            c.aa_segment(pt(5.7, 6.1), pt(5.7, 9.9), rib_w, col, 1.0);
            c.aa_segment(pt(8.3, 6.1), pt(8.3, 9.9), rib_w, col, 1.0);
        }
        ActionIconKind::Minimize => {
            // Crisp SF-Symbols-style `minus.square` with pixel-snapped inner bar.
            rrect(1.8, 1.8, 12.2, 12.2, 2.2);
            let bar_h = (1.5 * s).round().max(2.0);
            let top = (cy as f32 - bar_h * 0.5).round();
            let l = (ox + 4.3 * s).round();
            let r = (ox + 9.7 * s).round();
            c.aa_round_rect_fill([l, top, r, top + bar_h], bar_h * 0.5, col, 1.0);
        }
        ActionIconKind::Disconnect => {
            poly(&[(6.5, 2.2), (2.8, 2.2), (2.8, 11.8), (6.5, 11.8)]);
            seg((6.2, 7.0), (11.5, 7.0));
            poly(&[(9.2, 4.5), (11.6, 7.0), (9.2, 9.5)]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_mon_layout_with_fonts(
    c: &Canvas,
    m: &MonLayout,
    at: POINT,
    px: &dyn Fn(i32) -> i32,
    fonts: PopupFonts,
    st: &State,
    pal: &Pal,
    hits_out: &mut Vec<(MonAction, RECT)>,
) {
    let pick_font = |mf: MonFont| fonts.pick(mf);
    let f_sm = fonts.small;
    let (dx, dy) = (at.x, at.y);
    let glass = st.pop_gpu_glass;
    for elem in &m.elems {
        match elem {
            MonElem::Fill { r: er, radius, fill, outline } => {
                if glass {
                    let fa = if *fill == Some(pal.hover) {
                        if theme::viewer_light() { (0x000000, 0.045) } else { (0xffffff, 0.075) }
                    } else if *fill == Some(pal.red_tint) {
                        if theme::viewer_light() { (0xe0352b, 0.13) } else { (0xff453a, 0.20) }
                    } else {
                        (fill.unwrap_or(0), 0.72)
                    };
                    let oa = outline.map(|(col, w)| (rgb(col), 0.55, w));
                    c.round_alpha(
                        &moved(er, dx, dy),
                        *radius,
                        fill.map(|_| (rgb(fa.0), fa.1)),
                        oa,
                    );
                } else {
                    c.round(&moved(er, dx, dy), *radius, fill.map(rgb), outline.map(|(col, w)| (rgb(col), w)));
                }
            }
            MonElem::PlusIcon { cx, cy, half, color } => {
                let (x, y, h) = ((dx + cx) as f32, (dy + cy) as f32, *half as f32);
                let sw = (px(16) as f32 / 16.0) * 1.6;
                c.lines(&[(x - h, y), (x + h, y)], sw, rgb(*color));
                c.lines(&[(x, y - h), (x, y + h)], sw, rgb(*color));
            }
            MonElem::Line { l, r: lr, y } => {
                if glass {
                    c.fill_alpha(&rect(dx + l, dy + y, dx + lr, dy + y + 1), rgb(pal.glass_sep.0), pal.glass_sep.1);
                } else {
                    c.fill(&rect(dx + l, dy + y, dx + lr, dy + y + 1), rgb(pal.sep));
                }
            }
            MonElem::Text { r: tr_, text, color, center, font } => {
                let col = if glass {
                    if *color == pal.text2 {
                        if theme::viewer_light() { 0x3b3f4a } else { 0xcad0dc }
                    } else if *color == pal.text3 {
                        if theme::viewer_light() { 0x5c606c } else { 0x9ea5b4 }
                    } else {
                        *color
                    }
                } else {
                    *color
                };
                c.text(&moved(tr_, dx, dy), text, pick_font(*font), rgb(col), *center);
            }
            MonElem::Button { r: br, radius, text, action, style, active, disabled, font } => {
                let dr = moved(br, dx, dy);
                let idx = hits_out.len();
                let hot = !*disabled && st.mon_hover == Some(idx);
                let down = hot && st.mon_pressed == Some(idx);
                let text_col = if glass {
                    match style {
                        BtnStyle::Row => {
                            if hot {
                                c.round_alpha(&dr, *radius, Some((rgb(pal.glass_hover.0), pal.glass_hover.1)), None);
                            }
                            pal.text
                        }
                        BtnStyle::Chip => {
                            if *active {
                                let bg = match (hot, down) {
                                    (_, true) => pal.chip_on_down,
                                    (true, false) => pal.chip_on_hover,
                                    _ => pal.chip_on,
                                };
                                c.round_alpha(&dr, *radius, Some((rgb(bg), 0.94)), None);
                                pal.chip_on_fg
                            } else {
                                let (col, a) = if hot { pal.glass_chip_hover } else { pal.glass_chip_bg };
                                c.round_alpha(&dr, *radius, Some((rgb(col), a)), None);
                                pal.text
                            }
                        }
                        BtnStyle::Ghost => {
                            if hot {
                                c.round_alpha(&dr, *radius, Some((rgb(pal.glass_hover.0), pal.glass_hover.1)), None);
                            }
                            if hot { pal.text } else { pal.text2 }
                        }
                        BtnStyle::Primary => {
                            if *disabled {
                                c.round_alpha(&dr, *radius, Some((rgb(pal.primary), 0.35)), None);
                                pal.text2
                            } else {
                                let bg = match (hot, down) {
                                    (_, true) => pal.primary_down,
                                    (true, false) => pal.primary_hover,
                                    _ => pal.primary,
                                };
                                c.round_alpha(&dr, *radius, Some((rgb(bg), 0.95)), None);
                                0xffffff
                            }
                        }
                        BtnStyle::Danger => {
                            let (col, a) = match (hot, down) {
                                (_, true) => pal.glass_disc_down,
                                (true, false) => pal.glass_disc_hover,
                                _ => pal.glass_disc_bg,
                            };
                            c.round_alpha(&dr, *radius, Some((rgb(col), a)), None);
                            if hot { 0xffffff } else { pal.red_fg }
                        }
                    }
                } else {
                    let (fill, tc): (Option<u32>, u32) = match style {
                        BtnStyle::Row => (if hot { Some(pal.hover) } else { None }, pal.text),
                        BtnStyle::Chip => {
                            let bg = match (*active, hot, down) {
                                (true, _, true) => pal.chip_on_down,
                                (true, true, _) => pal.chip_on_hover,
                                (true, false, _) => pal.chip_on,
                                (false, true, _) => pal.chip_hover,
                                (false, false, _) => pal.chip_bg,
                            };
                            (Some(bg), if *active { pal.chip_on_fg } else { pal.text })
                        }
                        BtnStyle::Ghost => {
                            let bg = if hot { Some(pal.hover) } else { None };
                            let tc = if hot { pal.text } else { pal.text2 };
                            (bg, tc)
                        }
                        BtnStyle::Primary => {
                            if *disabled {
                                (Some(mix(pal.pop_bg, pal.primary, 0.40)), mix(pal.pop_bg, 0xffffff, 0.45))
                            } else {
                                let bg = match (hot, down) {
                                    (_, true) => pal.primary_down,
                                    (true, false) => pal.primary_hover,
                                    _ => pal.primary,
                                };
                                (Some(bg), 0xffffff)
                            }
                        }
                        BtnStyle::Danger => {
                            let bg = match (hot, down) {
                                (_, true) => pal.danger_down,
                                (true, false) => pal.danger_hover,
                                _ => pal.danger_bg,
                            };
                            (Some(bg), pal.red_fg)
                        }
                    };
                    if fill.is_some() {
                        let outline = if matches!(style, BtnStyle::Chip) && !*active {
                            Some((rgb(pal.chip_edge), 1))
                        } else {
                            None
                        };
                        c.round(&dr, *radius, fill.map(rgb), outline);
                    }
                    tc
                };
                if !text.is_empty() {
                    c.text(&dr, text, pick_font(*font), rgb(text_col), true);
                }
                if !*disabled {
                    hits_out.push((action.clone(), dr));
                }
            }
            MonElem::Input { r: ir, text, field } => {
                let dr = moved(ir, dx, dy);
                let focused = st.mon_field == Some(*field);
                if glass {
                    let (bg, bga) = if focused { pal.glass_input_focus } else { pal.glass_input_bg };
                    let rim = if focused { (rgb(pal.primary), 0.90, 1) } else { (rgb(pal.glass_input_edge.0), pal.glass_input_edge.1, 1) };
                    if focused {
                        c.round_alpha(&rect(dr.left - 2, dr.top - 2, dr.right + 2, dr.bottom + 2), px(10), None, Some((rgb(pal.primary), 0.25, 2)));
                    }
                    c.round_alpha(&dr, px(8), Some((rgb(bg), bga)), Some(rim));
                } else {
                    let bg = if focused { pal.input_focus } else { pal.input_bg };
                    let outline = if focused { (pal.primary, 1) } else { (pal.input_edge, 1) };
                    if focused {
                        c.round(
                            &rect(dr.left - 2, dr.top - 2, dr.right + 2, dr.bottom + 2),
                            px(10),
                            None,
                            Some((rgb(mix(pal.pop_bg, pal.primary, 0.25)), 2)),
                        );
                    }
                    c.round(&dr, px(8), Some(rgb(bg)), Some((rgb(outline.0), outline.1)));
                }
                let shown = if focused { format!("{text}|") } else { text.clone() };
                c.text(&dr, &shown, f_sm, rgb(pal.text), true);
                hits_out.push((MonAction::FocusField(*field), dr));
            }
        }
    }
}
