use super::*;
use crate::hotkeys::{Action, LocalPassthrough, PassthroughError};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordTarget {
    Action(Action),
    LocalPassthrough,
}

#[derive(Clone, Copy)]
pub(super) struct HotkeyRecording {
    target: RecordTarget,
    boss_was_registered: bool,
}

impl HotkeyRecording {
    fn restore_boss(self) -> bool {
        self.boss_was_registered || self.target == RecordTarget::Action(Action::Boss)
    }
}

fn action_short_name(action: Action) -> &'static str {
    match action {
        #[cfg(windows)]
        Action::Boss => tr("老板键", "Boss mode"),
        #[cfg(not(windows))]
        Action::Boss => tr("最小化 / 恢复本机窗口", "Minimize / restore local windows"),
        Action::Fullscreen => tr("进入 / 退出全屏", "Toggle fullscreen"),
        Action::Release => tr("释放键鼠焦点", "Release input"),
        Action::Sas => tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"),
        Action::Quit => tr("退出远程会话", "Quit session"),
        Action::GameMouse => tr("切换游戏鼠标", "Toggle game mouse"),
        Action::PrevTab => tr("上一个标签页", "Previous tab"),
        Action::NextTab => tr("下一个标签页", "Next tab"),
    }
}

fn passthrough_err_msg(err: PassthroughError) -> String {
    match err {
        PassthroughError::Unsupported => tr("不支持该快捷键", "Shortcut is not supported").into(),
        PassthroughError::Duplicate => tr("该快捷键已在列表中", "Shortcut is already in the list").into(),
        PassthroughError::Full => tr("本机快捷键数量已达上限", "Maximum number of local hotkeys reached").into(),
        PassthroughError::Conflict(act) => {
            let name = action_short_name(act);
            if is_en() {
                format!("Conflicts with \"{name}\"")
            } else {
                format!("与「{name}」冲突")
            }
        }
    }
}

impl App {
    pub(super) fn cancel_hotkey_recording(&mut self) {
        if let Some(recording) = self.recording.take() {
            host::record_hotkey(false);
            if recording.restore_boss()
                && let Some(keys) = self.hotkeys
                && let Err(e) = super::super::tray::set_boss_key(keys.get(Action::Boss))
            {
                self.toast(Tone::Err, format!("{e:#}"));
            }
        }
    }

    fn hotkey_settings(&mut self, ui: &mut egui::Ui) {
        use crate::hotkeys::{Hotkey, Hotkeys};
        ui.add_space(22.0);
        set_head(ui, tr("快捷键", "Keyboard shortcuts"), None);
        if self.hotkeys.is_none()
            && (!self.hotkeys_load_failed || ui.button(tr("重新读取快捷键", "Retry loading shortcuts")).clicked())
        {
            match self.b.hotkeys() {
                Ok(keys) => self.hotkeys = Some(keys),
                Err(e) => {
                    self.hotkeys_load_failed = true;
                    self.toast(Tone::Err, format!("{e:#}"));
                }
            }
        }
        let Some(keys) = self.hotkeys else { return };
        if self.local_passthrough.is_none() && !self.local_passthrough_load_failed {
            match self.b.local_passthrough() {
                Ok(lp) => self.local_passthrough = Some(lp),
                Err(e) => {
                    self.local_passthrough_load_failed = true;
                    self.toast(Tone::Err, format!("{e:#}"));
                }
            }
        }
        let mut update = None;
        let mut update_lp: Option<LocalPassthrough> = None;
        if let Some(recording) = self.recording
            && let Some((vk, mods)) = host::recorded_hotkey()
        {
            if (vk, mods) == (0x1b, 0) {
                self.cancel_hotkey_recording();
            } else {
                match recording.target {
                    RecordTarget::Action(action) => {
                        if mods == 0 && matches!(vk, 0x08 | 0x2e) {
                            update = Some(keys.with(action, None).expect("disabling cannot create a conflict"));
                        } else {
                            match Hotkey::from_vk(vk, mods).and_then(|key| keys.with(action, Some(key))) {
                                Ok(next) => {
                                    if self.local_passthrough.is_some_and(|lp| lp.validate_against(next).is_err()) {
                                        self.toast(Tone::Err, tr("与「本机快捷键」冲突", "Conflicts with a local hotkey"));
                                    } else {
                                        update = Some(next);
                                    }
                                }
                                Err(e) => self.toast(Tone::Err, e.to_owned()),
                            }
                        }
                    }
                    RecordTarget::LocalPassthrough => {
                        if let Some(lp) = self.local_passthrough {
                            match lp.add(vk, mods, keys) {
                                Ok(next) => update_lp = Some(next),
                                Err(e) => self.toast(Tone::Err, passthrough_err_msg(e)),
                            }
                        }
                    }
                }
            }
        }
        let boss_summary = keys.get(Action::Boss).map_or_else(|| tr("已禁用", "Off").to_owned(), |h| h.label());
        let fs_summary = keys.get(Action::Fullscreen).map_or_else(|| tr("已禁用", "Off").to_owned(), |h| h.label());
        #[cfg(not(windows))]
        let summary = format!("{} {boss_summary} · {} {fs_summary}", tr("最小化", "Minimize"), tr("全屏", "Fullscreen"));
        #[cfg(windows)]
        let summary = if is_en() {
            format!("Boss {boss_summary} · Fullscreen {fs_summary}")
        } else {
            format!("老板键 {boss_summary} · 全屏 {fs_summary}")
        };
        let open = self.hotkeys_open;
        let lp_open = self.passthrough_open && self.local_passthrough.is_some();
        let current_rec = self.recording.map(|r| r.target);
        let lp = self.local_passthrough;
        let recording_lp = current_rec == Some(RecordTarget::LocalPassthrough);
        let mut toggle_open = false;
        let mut toggle_lp_open = false;
        let mut start_record: Option<RecordTarget> = None;
        let mut cancel_record = false;
        let mut retry_lp = false;
        let mut remove_lp: Option<Hotkey> = None;
        let mut clear_lp = false;
        group(ui, |ui| {
            let c = pal();
            let open_lbl = tr("自定义", "Customize");
            let close_lbl = tr("收起", "Hide");
            let toggle_min_w = {
                let w1 = ui.painter().layout_no_wrap(open_lbl.into(), font(12.0), Color32::PLACEHOLDER).size().x;
                let w2 = ui.painter().layout_no_wrap(close_lbl.into(), font(12.0), Color32::PLACEHOLDER).size().x;
                w1.max(w2) + 36.0
            };
            Item::new(Lead::Icon(ic::KEYBOARD), tr("软件快捷键", "App shortcuts"))
                .desc(&summary)
                .first(true)
                .right_width(120.0)
                .show(ui, |ui| {
                    let (toggle_label, toggle_icon) = if open {
                        (close_lbl, ic::CHEVRON_UP)
                    } else {
                        (open_lbl, ic::CHEVRON_DOWN)
                    };
                    if Btn::new(toggle_label).trail_icon(toggle_icon).min_width(toggle_min_w).height(28.0).show(ui).clicked() {
                        toggle_open = true;
                    }
                });
            reveal(ui, Id::new("hotkeys-drawer"), open, 0.0, |ui| {
                let top = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, c.sep));
                Frame::NONE.inner_margin(Margin { left: 48, right: 20, top: 6, bottom: 10 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let actions = Action::ALL.into_iter().filter(|a| a.supported_on_current_platform());
                    for (i, action) in actions.enumerate() {
                        let label = match action {
                            #[cfg(windows)]
                            Action::Boss => tr("老板键（全局）", "Boss mode (global)"),
                            #[cfg(not(windows))]
                            Action::Boss if current_rec.is_none() && keys.get(action).is_some()
                                && !super::super::tray::boss_registered() =>
                                tr("最小化窗口（全局键不可用）", "Minimize (global unavailable)"),
                            #[cfg(not(windows))]
                            Action::Boss => tr("最小化 / 恢复本机窗口（全局）", "Minimize / restore local windows (global)"),
                            other => action_short_name(other),
                        };
                        let binding = keys.get(action);
                        let recording = current_rec == Some(RecordTarget::Action(action));
                        let (row_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                        if i > 0 {
                            ui.painter().hline(row_rect.x_range(), row_rect.top(), Stroke::new(1.0, c.sep));
                        }
                        ui.painter().text(
                            row_rect.left_center(),
                            Align2::LEFT_CENTER,
                            label,
                            font(13.0),
                            c.text,
                        );
                        ui.scope_builder(
                            UiBuilder::new().max_rect(row_rect).layout(Layout::right_to_left(Align::Center)),
                            |ui| {
                                if recording {
                                    if Btn::new(tr("按下组合键…", "Press shortcut…"))
                                        .look(Look::Primary)
                                        .height(26.0)
                                        .show(ui)
                                        .clicked()
                                    {
                                        cancel_record = true;
                                    }
                                } else {
                                    let text = binding.map_or_else(
                                        || tr("未设置", "Disabled").to_owned(),
                                        |h| h.label(),
                                    );
                                    let btn = if binding.is_some() {
                                        Btn::new(&text)
                                    } else {
                                        Btn::new(&text).look(Look::Ghost)
                                    };
                                    if btn.height(26.0).show(ui).clicked() {
                                        start_record = Some(RecordTarget::Action(action));
                                    }
                                }
                            },
                        );
                    }
                    ui.add_space(6.0);
                    let (foot_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                    let hint = if matches!(current_rec, Some(RecordTarget::Action(_))) {
                        if cfg!(target_os = "macos") {
                            tr("按组合键保存 · ⌫ 禁用 · Esc 取消", "Press keys to save · Delete disables · Esc cancels")
                        } else {
                            tr("按组合键保存 · Backspace 禁用 · Esc 取消", "Press keys to save · Backspace disables · Esc cancels")
                        }
                    } else if cfg!(target_os = "macos") {
                        tr("点击按键修改 · 录键时按 ⌫ 可禁用", "Click a key to change · Delete disables while recording")
                    } else {
                        tr("点击按键修改 · 录键时按 Backspace 可禁用", "Click a key to change · Backspace disables while recording")
                    };
                    ui.painter().text(foot_rect.left_center(), Align2::LEFT_CENTER, hint, font(12.0), c.text2);
                    if !keys.is_default() {
                        ui.scope_builder(
                            UiBuilder::new().max_rect(foot_rect).layout(Layout::right_to_left(Align::Center)),
                            |ui| {
                                if Btn::new(tr("恢复默认", "Reset defaults"))
                                    .look(Look::Ghost)
                                    .height(26.0)
                                    .enabled(current_rec.is_none())
                                    .show(ui)
                                    .clicked()
                                {
                                    update = Some(Hotkeys::default());
                                }
                            },
                        );
                    }
                });
            });
            let lp_summary = match lp {
                Some(lp) if !lp.is_empty() => {
                    let keys: Vec<Hotkey> = lp.keys().collect();
                    let shown: Vec<String> = keys.iter().take(4).map(|hk| hk.label()).collect();
                    let head = shown.join(" · ");
                    if keys.len() > 4 {
                        if is_en() {
                            format!("{head} · +{} more", keys.len() - 4)
                        } else {
                            format!("{head} · 等 {} 个", keys.len())
                        }
                    } else {
                        head
                    }
                }
                _ => tr("远控时由本机处理，不发往远端", "Handled locally during remote control, not sent to host").to_owned(),
            };
            Item::new(Lead::Icon(ic::DESKTOP), tr("本机快捷键", "Local hotkeys"))
                .desc(&lp_summary)
                .first(false)
                .right_width(120.0)
                .show(ui, |ui| {
                    if lp.is_none() {
                        if Btn::new(tr("重试", "Retry")).height(28.0).show(ui).clicked() {
                            retry_lp = true;
                        }
                    } else {
                        let (toggle_label, toggle_icon) = if lp_open {
                            (close_lbl, ic::CHEVRON_UP)
                        } else {
                            (open_lbl, ic::CHEVRON_DOWN)
                        };
                        if Btn::new(toggle_label).trail_icon(toggle_icon).min_width(toggle_min_w).height(28.0).show(ui).clicked() {
                            toggle_lp_open = true;
                        }
                    }
                });
            reveal(ui, Id::new("passthrough-drawer"), lp_open, 0.0, |ui| {
                if let Some(lp) = lp {
                    let top = ui.cursor().top();
                    ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, c.sep));
                    Frame::NONE.inner_margin(Margin { left: 48, right: 20, top: 8, bottom: 10 }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for hk in lp.keys() {
                                let text = format!("{}  ×", hk.label());
                                if Btn::new(&text).height(26.0).show(ui).clicked() {
                                    remove_lp = Some(hk);
                                }
                            }
                            if recording_lp {
                                if Btn::new(tr("按下快捷键…", "Press shortcut…"))
                                    .look(Look::Primary)
                                    .height(26.0)
                                    .show(ui)
                                    .clicked()
                                {
                                    cancel_record = true;
                                }
                            } else if Btn::new(tr("+ 添加", "+ Add")).height(26.0).show(ui).clicked() {
                                start_record = Some(RecordTarget::LocalPassthrough);
                            }
                        });
                        ui.add_space(6.0);
                        let (foot_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                        let hint = if recording_lp {
                            tr("按任意单键或组合键保存 · Esc 取消", "Press any key or shortcut to save · Esc cancels")
                        } else if lp.is_empty() {
                            tr("远控时由本机处理，不发往远端 · 支持任意单键与组合键", "Handled locally during remote control · single keys or combos")
                        } else {
                            tr("点击按键可移除 · 支持任意单键与组合键", "Click a shortcut to remove · single keys or combos")
                        };
                        ui.painter().text(foot_rect.left_center(), Align2::LEFT_CENTER, hint, font(12.0), c.text2);
                        if !lp.is_empty() {
                            ui.scope_builder(
                                UiBuilder::new().max_rect(foot_rect).layout(Layout::right_to_left(Align::Center)),
                                |ui| {
                                    if Btn::new(tr("清空", "Clear"))
                                        .look(Look::Ghost)
                                        .height(26.0)
                                        .enabled(current_rec.is_none())
                                        .show(ui)
                                        .clicked()
                                    {
                                        clear_lp = true;
                                    }
                                },
                            );
                        }
                    });
                }
            });
        });
        if retry_lp {
            self.local_passthrough_load_failed = false;
        }
        if toggle_open {
            self.hotkeys_open = !self.hotkeys_open;
            if !self.hotkeys_open && matches!(self.recording.map(|r| r.target), Some(RecordTarget::Action(_))) {
                self.cancel_hotkey_recording();
            }
        }
        if toggle_lp_open {
            self.passthrough_open = !self.passthrough_open;
            if !self.passthrough_open && matches!(self.recording.map(|r| r.target), Some(RecordTarget::LocalPassthrough)) {
                self.cancel_hotkey_recording();
            }
        }
        if cancel_record {
            self.cancel_hotkey_recording();
        } else if let Some(target) = start_record {
            if let Some(recording) = &mut self.recording {
                recording.target = target;
                #[cfg(windows)]
                host::set_record_bare_mod(target == RecordTarget::LocalPassthrough);
            } else {
                #[cfg(not(windows))]
                let boss_was_registered = super::super::tray::boss_registered();
                // The Windows binding lives on the tray thread. Reapplying the
                // current key is idempotent and detects a startup conflict.
                #[cfg(windows)]
                let boss_was_registered = keys.get(Action::Boss).is_some_and(|key| {
                    if let Err(e) = super::super::tray::set_boss_key(Some(key)) {
                        crate::log!("lobby: global shortcut unavailable before recording: {e:#}");
                        return false;
                    }
                    true
                });
                match super::super::tray::set_boss_key(None) {
                    Ok(()) => {
                        self.recording = Some(HotkeyRecording { target, boss_was_registered });
                        host::record_hotkey(true);
                        #[cfg(windows)]
                        host::set_record_bare_mod(target == RecordTarget::LocalPassthrough);
                    }
                    Err(e) => self.toast(Tone::Err, format!("{e:#}")),
                }
            }
        }
        if let Some(hk) = remove_lp
            && let Some(lp) = self.local_passthrough
        {
            update_lp = Some(lp.remove(hk));
        }
        if clear_lp {
            update_lp = Some(LocalPassthrough::EMPTY);
        }
        if let Some(next) = update {
            let recording = self.recording.take();
            if recording.is_some() { host::record_hotkey(false); }
            match self.b.set_hotkeys(keys, next) {
                Ok(()) => self.hotkeys = Some(next),
                Err(e) => {
                    self.toast(Tone::Err, format!("{e:#}"));
                    if recording.is_some_and(HotkeyRecording::restore_boss)
                        && let Err(e) = super::super::tray::set_boss_key(keys.get(Action::Boss))
                    {
                        self.toast(Tone::Err, format!("{e:#}"));
                    }
                }
            }
        }
        if let Some(next) = update_lp {
            self.cancel_hotkey_recording();
            match self.b.set_local_passthrough(next) {
                Ok(()) => self.local_passthrough = Some(next),
                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
            }
        }
    }
}

#[test]
fn cancel_recording_restores_only_owned_or_edited_boss_key() {
    let mut recording = HotkeyRecording { target: RecordTarget::Action(Action::Fullscreen), boss_was_registered: false };
    assert!(!recording.restore_boss());
    recording.target = RecordTarget::Action(Action::Boss);
    assert!(recording.restore_boss());
    recording.target = RecordTarget::LocalPassthrough;
    assert!(!recording.restore_boss());
    recording.target = RecordTarget::Action(Action::Release);
    assert!(!recording.restore_boss());
    recording.boss_was_registered = true;
    assert!(recording.restore_boss());
}

impl App {
    pub(super) fn settings(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        // The page spaces its parts itself (the demo's margins); put back at the end.
        let spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        if !self.host_only && self.deploy_opts.advanced_open {
            self.advanced_deploy(ui, snap);
            ui.spacing_mut().item_spacing = spacing;
            return;
        }
        set_title(ui, tr("设置", "Settings"));
        let b = self.b.clone();

        set_head(ui, tr("本机", "This Device"), None);
        let self_hi = self.settings_highlight(ui.ctx(), SettingsTarget::SelfName);
        let focus_name = std::mem::take(&mut self.focus_name);
        let mut open_trans_settings = false;
        let mut theme_toast: Option<String> = None;
        let theme_diy_open = &mut self.theme_diy_open;
        let theme_save_due = &mut self.theme_save_due;
        let show_trans_row = theme::has_backdrop() && !theme::transparency_enabled();
        let self_resp = group_highlighted(ui, self_hi, |ui| {
            let name = &mut self.name;
            let saved = &mut self.saved;
            let mut name_row = Item::new(Lead::Icon(ic::RENAME), tr("设备名称", "Device Name"));
            if snap.me.is_empty() {
                name_row = name_row.desc(tr("其他设备看到的本机名称", "Name shown to other devices"));
            } else {
                name_row.device_id = Some(&snap.me);
            }
            let copy_id = name_row
                .first(true)
                .right_width(276.0)
                .show(ui, |ui| {
                    let hint = RichText::new(&snap.name).color(pal().text3);
                    let edit = TextEdit::singleline(name).hint_text(hint);
                    let e = set_field(ui, edit, vec2(200.0, 32.0), 12, font(14.0), true);
                    if !e.has_focus() && !e.lost_focus() {
                        name.clone_from(&snap.set_name);
                    }
                    if focus_name {
                        // Jumped to from the side pane: ready to type over.
                        e.request_focus();
                        set_select_all(ui.ctx(), e.id, name.chars().count());
                    }
                    if e.lost_focus() {
                        let cleaned = name.replace(['\t', '\r', '\n'], " ");
                        let trimmed = cleaned.trim().to_string();
                        if trimmed != *name {
                            *name = trimmed.clone();
                        }
                        if trimmed != snap.set_name {
                            b.act(&format!("set-name\t{trimmed}"));
                            *saved = Some(Instant::now());
                        }
                    }
                    // `.saved`: pops in (.4s spring) and is gone after 1.8s.
                    if let Some(t) = saved.map(|t| t.elapsed().as_secs_f32()).filter(|t| *t < 1.8) {
                        ui.ctx().request_repaint();
                        let k = W_SPRING.at(t / 0.4);
                        let text = tr("✓ 已保存", "✓ Saved");
                        let g = ui.painter().layout_no_wrap(text.to_string(), font(12.0 * (0.9 + 0.1 * k)), pal().green);
                        let full = ui.painter().layout_no_wrap(text.to_string(), font(12.0), pal().green).size();
                        let (rect, _) = ui.allocate_exact_size(full, Sense::hover());
                        let at = rect.center() + vec2(0.0, -6.0 * (1.0 - k)) - g.size() / 2.0;
                        ui.painter().galley(at, g, pal().green.gamma_multiply(k.clamp(0.0, 1.0)));
                    }
                });
            if copy_id.is_some_and(|r| r.clicked()) {
                ui.ctx().copy_text(snap.me.clone());
                theme_toast = Some(tr("已复制本机设备 ID", "Device ID copied").into());
            }
            if !self.host_only {
                let title = tr("在标签页中打开新连接", "Open new connections in tabs");
                let mut tabs = b.open_new_connections_in_tabs();
                Item::new(Lead::Icon(ic::DESKTOP), title)
                    .desc(tr(
                        "连接另一台电脑时使用新标签页；关闭后使用独立窗口",
                        "Use a new tab when connecting to another PC. Turn off to use a separate window.",
                    ))
                    .show(ui, |ui| {
                        if switch(ui, &mut tabs, true, title).changed() {
                            b.set_open_new_connections_in_tabs(tabs);
                        }
                    });
            }
            let cur_lang = i18n::pref();
            Item::new(Lead::Icon(ic::GLOBE), tr("语言", "Language"))
                .desc(tr(
                    "界面显示语言（默认跟随系统语言）",
                    "Interface language (Auto follows system language)",
                ))
                .right_width(276.0)
                .show(ui, |ui| {
                    let prefs = [LangPref::En, LangPref::Zh, LangPref::Auto];
                    let labels = ["English", "简体中文", tr("跟随系统", "Auto")];
                    let on = prefs.iter().position(|p| *p == cur_lang).unwrap_or(2);
                    if let Some(i) = set_seg(ui, &labels, on) {
                        b.set_language(prefs[i]);
                    }
                });
            let cur_theme = theme::pref();
            Item::new(Lead::Icon(ic::THEME), tr("主题", "Theme"))
                .desc(tr(
                    "界面外观（默认跟随系统主题）",
                    "Interface appearance (Auto follows system theme)",
                ))
                .right_width(220.0)
                .show(ui, |ui| {
                    let prefs = [ThemePref::Light, ThemePref::Dark, ThemePref::Auto];
                    let labels = [tr("浅色", "Light"), tr("深色", "Dark"), tr("跟随系统", "Auto")];
                    let on = prefs.iter().position(|p| *p == cur_theme).unwrap_or(2);
                    if let Some(i) = set_seg(ui, &labels, on) {
                        b.set_theme(prefs[i]);
                        ui.ctx().request_repaint();
                    }
                });
            let cur_axes = theme::axes();
            let preset_name = theme::PRESETS
                .iter()
                .find(|p| cur_axes.matches_preset(p))
                .map(|p| if is_en() { p.en } else { p.zh });
            let ambient_desc = match preset_name {
                Some(name) if is_en() => format!("{name} · ambient glass tint and accent"),
                Some(name) => format!("当前：{name} · 为毛玻璃添加柔和色彩与动效"),
                None if is_en() => format!("Custom ({}°) · expand 6-axis tuner", cur_axes.hue),
                None => format!("自定义（色相 {}°）· 展开 6 根自由轴微调", cur_axes.hue),
            };
            Item::new(Lead::Icon(ic::BRUSH), tr("氛围配色", "Ambient Color"))
                .desc(&ambient_desc)
                .right_width(280.0)
                .show(ui, |ui| {
                    let open_lbl = tr("自定义", "Customize");
                    let close_lbl = tr("收起", "Hide");
                    let toggle_min_w = {
                        let w1 = ui.painter().layout_no_wrap(open_lbl.into(), font(12.0), Color32::PLACEHOLDER).size().x;
                        let w2 = ui.painter().layout_no_wrap(close_lbl.into(), font(12.0), Color32::PLACEHOLDER).size().x;
                        // Match Btn::height(28.0) metrics: trail_icon (11 + 5) + horizontal padding (2 * 10).
                        w1.max(w2) + 36.0
                    };
                    let (toggle_label, toggle_icon) = if *theme_diy_open {
                        (close_lbl, ic::CHEVRON_UP)
                    } else {
                        (open_lbl, ic::CHEVRON_DOWN)
                    };
                    if Btn::new(toggle_label).trail_icon(toggle_icon).min_width(toggle_min_w).height(28.0).show(ui).clicked() {
                        *theme_diy_open = !*theme_diy_open;
                    }
                    ui.add_space(4.0);
                    if let Some(picked) = theme_swatch_strip(ui, cur_axes) {
                        *theme_save_due = None;
                        b.set_theme_axes(theme::ThemeAxes { translucency: cur_axes.translucency, ..picked });
                        ui.ctx().request_repaint();
                    }
                });
            if *theme_diy_open
                && let Some(action) = theme_diy_drawer(ui, cur_axes, !show_trans_row)
            {
                match action {
                    ThemeDiyAction::Drag(next) => {
                        theme::set_axes(next);
                        *theme_save_due = Some((next, Instant::now()));
                        ui.ctx().request_repaint();
                    }
                    ThemeDiyAction::Save(next, msg) => {
                        *theme_save_due = None;
                        b.set_theme_axes(next);
                        ui.ctx().request_repaint();
                        if let Some(m) = msg {
                            theme_toast = Some(m);
                        }
                    }
                    ThemeDiyAction::CopyCode(code) => {
                        ui.ctx().copy_text(code);
                        theme_toast = Some(
                            tr("已复制主题码，粘贴到任意位置即可应用", "Theme code copied — paste anywhere to apply").into(),
                        );
                    }
                }
            }
            if show_trans_row {
                let (trans_title, trans_desc) = if cfg!(target_os = "macos") {
                    (
                        tr("已开启「减弱透明度」", "Reduce Transparency Enabled"),
                        tr(
                            "macOS 已开启「减弱透明度」，当前以纯色显示；关闭后将实时切换为毛玻璃",
                            "macOS \"Reduce transparency\" is on, showing a solid surface; turning it off switches to glass live",
                        ),
                    )
                } else {
                    (
                        tr("透明效果未开启", "Transparency Effects Off"),
                        tr(
                            "Windows 已关闭「透明效果」，当前以纯色显示；开启后将实时切换为毛玻璃",
                            "Windows \"Transparency effects\" is off, showing a solid surface; turning it on switches to glass live",
                        ),
                    )
                };
                Item::new(Lead::Icon(ic::INFO), trans_title)
                    .desc(trans_desc)
                    .right_width(150.0)
                    .show(ui, |ui| {
                        if Btn::new(tr("打开系统设置", "Open Settings")).show(ui).clicked() {
                            open_trans_settings = true;
                        }
                    });
            }
        });
        if let Some(msg) = theme_toast {
            self.toast(Tone::Ok, msg);
        }
        if open_trans_settings {
            self.open_transparency_settings();
        }
        if self.scroll_to_settings == Some(SettingsTarget::SelfName) {
            self.scroll_to_settings = None;
            ui.scroll_to_rect(self_resp.rect, Some(Align::Center));
        }

        #[cfg(target_os = "macos")]
        self.mac_permission_settings(ui);

        if !backend::PREVIEW {
            ui.add_space(22.0);
            set_head(ui, tr("文件传输", "File transfer"), None);
            group(ui, |ui| {
                let custom = !snap.file_save_dir.is_empty();
                let path = if custom { snap.file_save_dir.as_str() } else { tr("下载 / RemoteControl", "Downloads / RemoteControl") };
                Item::new(Lead::Icon(ic::FOLDER), tr("文件默认保存位置", "Default download folder"))
                    .desc(path)
                    .first(true)
                    .right_width(200.0)
                    .show(ui, |ui| {
                        if Btn::new(tr("更改", "Change")).enabled(self.file_picker.is_none()).show(ui).clicked() {
                            self.file_picker = Some((None, card_files::start_picker(ui, true)));
                        }
                        if Btn::new(tr("恢复默认", "Reset")).look(Look::Ghost).enabled(custom).show(ui).clicked() {
                            b.act("set-file-save-dir\t");
                        }
                    });
            });
        }
        if !backend::PREVIEW { self.hotkey_settings(ui); }
        ui.add_space(22.0);
        set_head(ui, tr("网络与发现", "Network & Discovery"), None);
        let net_hi = self.settings_highlight(ui.ctx(), SettingsTarget::NetCheck);
        let (check_running, check_fixing, check_report, check_collapsed) = self.net_check.snapshot();
        let mut start_check = false;
        let mut toggle_collapse = false;
        let mut pending_action: Option<crate::doctor::FixAction> = None;
        let mut copy_report_text: Option<String> = None;
        let net_resp = group_highlighted(ui, net_hi, |ui| {
            let mut public = snap.public;
            let public_title = tr("公网辅助连接", "Public Relay Assist");
            Item::new(Lead::Icon(ic::GLOBE), public_title)
                .desc(tr(
                    "跨网建连时协助发现和交换地址，不中转桌面音视频",
                    "Helps devices find each other and exchange addresses for P2P; never relays desktop video or audio",
                ))
                .first(true)
                .show(ui, |ui| {
                    if switch(ui, &mut public, true, public_title).changed() {
                        b.act(&format!("set\tpublic\t{}", public as u8));
                    }
                });
            let mut lan = snap.lan;
            let lan_title = tr("局域网发现", "LAN Discovery");
            Item::new(Lead::Icon(ic::WIFI), lan_title)
                .desc(tr("允许与同一局域网的陌生设备自动互相发现", "Allow automatic mutual discovery with new devices on the same LAN"))
                .show(ui, |ui| {
                    if switch(ui, &mut lan, true, lan_title).changed() {
                        b.act(&format!("set\tlan\t{}", lan as u8));
                    }
                });
            let check_desc: String = if let Some(what) = &check_fixing {
                if is_en() {
                    format!("Applying fix: {what}…")
                } else {
                    format!("正在执行修复：{what}…")
                }
            } else if check_running {
                tr(
                    "正在检测 NAT 穿透条件、IPv6、代理/TUN、防火墙与中转…",
                    "Testing NAT hole-punching, IPv6, proxy/TUN, firewall & relays…",
                )
                .into()
            } else if let Some(rep) = check_report.as_ref().filter(|_| check_collapsed) {
                if rep.summary.is_empty() {
                    rep.headline.clone()
                } else {
                    format!("{} · {}", rep.headline, rep.summary)
                }
            } else {
                tr(
                    "检测 NAT 穿透条件、IPv6、代理/TUN、防火墙与中转状态，并提供修复建议",
                    "Check NAT P2P, IPv6, proxy/TUN, firewall & relays with guided fixes",
                )
                .into()
            };
            let lead = if check_running || check_fixing.is_some() {
                Lead::Spin
            } else {
                Lead::Pulse
            };
            Item::new(lead, tr("网络检测", "Network Check"))
                .desc(&check_desc)
                .right_width(210.0)
                .show(ui, |ui| {
                    if check_fixing.is_some() {
                        Btn::new(tr("修复中…", "Fixing…")).enabled(false).show(ui);
                    } else if check_running {
                        Btn::new(tr("检测中…", "Checking…")).enabled(false).show(ui);
                    } else if check_report.is_some() {
                        let lbl = if check_collapsed { tr("展开", "Expand") } else { tr("收起", "Collapse") };
                        if Btn::new(lbl).look(Look::Ghost).show(ui).clicked() {
                            toggle_collapse = true;
                        }
                        if Btn::new(tr("重新检测", "Re-test")).show(ui).clicked() {
                            start_check = true;
                        }
                    } else if Btn::new(tr("开始检测", "Run Check")).show(ui).clicked() {
                        start_check = true;
                    }
                });

            if let Some(rep) = &check_report {
                let busy = check_running || check_fixing.is_some();
                reveal(ui, Id::new("net-check-panel"), !check_collapsed, 0.0, |ui| {
                    self.net_check_panel(ui, rep, busy, &mut pending_action, &mut copy_report_text);
                });
            }
        });
        if toggle_collapse {
            self.net_check.toggle_collapsed();
        }
        if self.scroll_to_settings == Some(SettingsTarget::NetCheck) {
            self.scroll_to_settings = None;
            ui.scroll_to_rect(net_resp.rect, Some(Align::Center));
        }
        if start_check {
            self.start_net_check(ui.ctx(), snap, None, None);
        }
        if let Some(text) = copy_report_text {
            ui.ctx().copy_text(text);
            self.toast(Tone::Ok, tr("诊断报告已复制", "Diagnostic report copied"));
        }
        if let Some(act) = pending_action {
            self.handle_doctor_action(ui.ctx(), snap, act);
        }

        ui.add_space(22.0);
        self.relays(ui, snap);

        ui.add_space(22.0);
        let other = self.b.service_other();
        let missing = self.b.service_missing();
        // Windows runs a service; Linux and macOS start the lobby at login.
        let windows = cfg!(windows);
        let head = if windows { tr("后台服务", "Background Service") } else { tr("后台运行", "Background") };
        set_head(ui, head, None);
        group(ui, |ui| {
            if windows {
                let installed = b.service_installed();
                let busy = b.busy();
                let (title, desc) = match (installed, snap.service) {
                    _ if b.retired() => (
                        tr("旧版大厅", "Previous lobby version"),
                        tr("请重新打开已安装的新版程序，不要从备份切换服务", "Reopen the installed app instead of using this backup"),
                    ),
                    (true, true) if missing => (
                        tr("运行中（原程序已被重命名或移动）", "Running (original executable renamed or moved)"),
                        tr("点击「切换至此版本」以更新后台服务路径", "Click \"Use This Version\" to update the background service path"),
                    ),
                    (true, true) if other => (
                        tr("运行中（程序路径不一致）", "Running (different executable path)"),
                        tr("点击「切换至此版本」以使用当前版本", "Click \"Use This Version\" to switch to this executable"),
                    ),
                    (true, true) => (
                        tr("运行中", "Running"),
                        tr("关闭窗口后仍保持在线", "Keeps this PC online after closing the window"),
                    ),
                    (true, false) if missing => (
                        tr("已安装（原程序路径无效）", "Installed (original executable not found)"),
                        tr("原程序可能已被重命名或移动，点击「切换至此版本」恢复", "The original executable may have been renamed or moved — click \"Use This Version\" to restore"),
                    ),
                    (true, false) if other => (
                        tr("已安装（未运行，程序路径不一致）", "Installed (not running, different path)"),
                        tr("点击「切换至此版本」以使用当前版本", "Click \"Use This Version\" to switch to this executable"),
                    ),
                    (true, false) => (
                        tr("已安装（未运行）", "Installed (not running)"),
                        tr("安装后支持开机自启并允许锁屏界面控制（需管理员权限）", "Enables online at boot & lock-screen control (requires admin)"),
                    ),
                    _ => (
                        tr("未安装", "Not installed"),
                        tr("安装后支持开机自启并允许锁屏界面控制（需管理员权限）", "Enables online at boot & lock-screen control (requires admin)"),
                    ),
                };
                Item::new(Lead::Icon(ic::SERVICE), title).desc(desc).first(true).right_width(280.0).show(ui, |ui| {
                    if b.retired() { return; }
                    if let Some(what) = &busy {
                        let label = if what.contains("卸载") || what.to_ascii_lowercase().contains("uninstall") {
                            tr("卸载中…", "Uninstalling…")
                        } else {
                            tr("安装中…", "Installing…")
                        };
                        Btn::new(label).busy().enabled(false).show(ui);
                    } else if !installed {
                        if Btn::new(tr("安装", "Install")).icon(ic::SHIELD).look(Look::Primary).show(ui).clicked() {
                            b.service(true);
                        }
                    } else {
                        if installed && other && Btn::new(tr("切换至此版本", "Use This Version")).icon(ic::SHIELD).look(Look::Primary).show(ui).clicked() {
                            b.service(true);
                        }
                        if Btn::new(tr("卸载", "Uninstall")).icon(ic::SHIELD).show(ui).clicked() {
                            b.service(false);
                        }
                    }
                });
            }
            #[cfg(not(linux_desktop))]
            {
                let on = !windows || snap.service;
                for (key, icon, title, desc, value) in [
                    (
                        "boot",
                        ic::POWER,
                        if windows { tr("开机自启", "Start with Windows") } else { tr("登录后自动上线", "Start at Login") },
                        if cfg!(target_os = "macos") {
                            tr("登录后在菜单栏后台保持在线，意外退出会自动重启", "Stays online in the menu bar after you log in; restarts if it crashes")
                        } else {
                            tr("系统启动后自动在后台保持在线", "Stay online in the background after Windows starts")
                        },
                        snap.boot,
                    ),
                    (
                        "lock",
                        ic::LOCK,
                        tr("允许锁屏控制", "Allow Lock Screen Control"),
                        tr("仅允许「我的设备」在锁屏状态下免确认连入", "Auto-accept connections from \"My Devices\" only"),
                        snap.lock,
                    ),
                    (
                        "awake",
                        ic::BOLT,
                        tr("接通电源时阻止睡眠", "Keep Awake on AC Power"),
                        if cfg!(target_os = "macos") {
                            tr("保持在线，显示器仍按系统设置熄屏、锁屏", "Stays online; the display still sleeps and the screen still locks")
                        } else {
                            tr("保持在线，显示器仍按系统设置熄屏", "Stay online while allowing the display to turn off")
                        },
                        snap.awake,
                    ),
                ] {
                    let mut v = if on { value } else { false };
                    let shown_desc = if on { desc } else { tr("安装后台服务后可用", "Available after installing the background service") };
                    Item::new(Lead::Icon(icon), title)
                        .desc(shown_desc)
                        .first(!windows && key == "boot")
                        .enabled(on)
                        .show(ui, |ui| {
                            if switch(ui, &mut v, on, title).changed() {
                                b.act(&format!("set\t{key}\t{}", v as u8));
                            }
                        });
                }
            }
            #[cfg(linux_desktop)]
            {
                let mut boot = snap.boot;
                let boot_title = tr("登录后自动上线", "Start at Login");
                let boot_info = Item::new(Lead::Icon(ic::POWER), boot_title)
                    .desc(tr(
                        "登录桌面后自动在后台保持在线（点击 ? 查看开机/重启无人值守设置步骤）",
                        "Stays online in the background after you sign in (click ? for unattended reboot setup)",
                    ))
                    .first(true)
                    .title_info(
                        self.linux_reboot_help_open,
                        tr("开机 / 重启后自动上线设置说明", "How to stay online after reboot"),
                    )
                    .show(ui, |ui| {
                        if switch(ui, &mut boot, true, boot_title).changed() {
                            b.act(&format!("set\tboot\t{}", boot as u8));
                        }
                    });
                if boot_info.is_some_and(|r| r.clicked()) {
                    self.linux_reboot_help_open = !self.linux_reboot_help_open;
                }

                reveal(ui, Id::new("linux-reboot-help"), self.linux_reboot_help_open, 0.0, |ui| {
                    let help_body = tr(
                        "Linux 无法在重启后的系统登录界面直接远控；如需开机/重启后无人值守连入，请按以下 3 步设置：\n1. 在系统设置中开启「自动登录」（例：Ubuntu → 设置 → 系统 → 用户 → 自动登录）\n2. 开启本页的「登录后自动上线」与「允许锁屏控制」，并安装「远程解锁助手」\n3. 建议开启下方「登录后自动锁屏」，避免开机自动进桌面后屏幕直接暴露",
                        "Linux cannot accept remote control on the pre-login screen after a reboot. For unattended access after restart:\n1. Enable \"Automatic Login\" in OS settings (e.g. Ubuntu: Settings → System → Users → Automatic Login)\n2. Turn on \"Start at Login\" and \"Allow Lock Screen Control\" here, then install \"Remote Unlock Helper\"\n3. Turn on \"Lock Screen on Auto-Start\" below so the desktop locks right after auto-login",
                    );
                    if set_band(
                        ui,
                        help_body,
                        pal().text2,
                        tr(
                            "远程解锁助手只负责解开已登录桌面的锁屏，不会替系统自动登录；Wayland 首次需本机授权共享",
                            "Unlock Helper only unlocks a signed-in desktop — it does not log you in. Wayland needs one local share grant.",
                        ),
                        tr("收起", "Hide"),
                    ) {
                        self.linux_reboot_help_open = false;
                    }
                });

                reveal(ui, Id::new("linux-boot-lock-sub"), snap.boot || snap.boot_lock, 0.0, |ui| {
                    let mut boot_lock = snap.boot_lock;
                    let bl_title = tr("登录后自动锁屏", "Lock Screen on Auto-Start");
                    Item::new(Lead::Icon(ic::LOCK), bl_title)
                        .sub()
                        .desc(tr(
                            "搭配系统「自动登录」使用：开机自动进桌面后立即锁屏，防旁人查看",
                            "Use with OS Automatic Login: locks the desktop right after auto-login",
                        ))
                        .enabled(snap.boot)
                        .show(ui, |ui| {
                            if switch(ui, &mut boot_lock, snap.boot, bl_title).changed() {
                                b.act(&format!("set\tboot-lock\t{}", boot_lock as u8));
                            }
                        });
                });

                let mut lock = snap.lock;
                let lock_title = tr("允许锁屏控制", "Allow Lock Screen Control");
                Item::new(Lead::Icon(ic::LOCK), lock_title)
                    .desc(tr(
                        "已登录桌面锁屏时，允许「我的设备」免确认连入（不含重启后的系统登录界面）",
                        "Allow \"My Devices\" to connect without confirmation while a signed-in desktop is locked (excludes the pre-login screen)",
                    ))
                    .show(ui, |ui| {
                        if switch(ui, &mut lock, true, lock_title).changed() {
                            b.act(&format!("set\tlock\t{}", lock as u8));
                        }
                    });

                let installed = b.unlock_helper_installed();
                let busy = b.unlock_helper_busy();
                reveal(ui, Id::new("linux-unlock-helper-sub"), snap.lock || installed || busy, 0.0, |ui| {
                    Item::new(Lead::Icon(ic::SHIELD), tr("远程解锁助手", "Remote Unlock Helper"))
                        .sub()
                        .desc(if installed {
                            tr(
                                "已安装。锁屏连入时可远程输密解锁已登录桌面（Wayland 首次需本机授权）",
                                "Installed. Unlocks a locked signed-in desktop remotely (Wayland needs one local grant)",
                            )
                        } else {
                            tr(
                                "未安装。Linux 锁屏无法远程输密，安装后可在连入时解锁已登录桌面",
                                "Not installed. Required on Linux to unlock a locked signed-in desktop remotely",
                            )
                        })
                        .show(ui, |ui| {
                            if busy {
                                let lbl = if installed { tr("卸载中…", "Uninstalling…") } else { tr("安装中…", "Installing…") };
                                Btn::new(lbl).busy().enabled(false).show(ui);
                            } else if installed {
                                if Btn::new(tr("卸载", "Uninstall")).icon(ic::SHIELD).show(ui).clicked() {
                                    b.toggle_unlock_helper(false);
                                }
                            } else if Btn::new(tr("安装", "Install")).icon(ic::SHIELD).look(Look::Primary).show(ui).clicked() {
                                b.toggle_unlock_helper(true);
                            }
                        });
                });
            }
            #[cfg(linux_desktop)]
            if let Some(mut enabled) = snap.root_desktop {
                let title = tr("允许 root 桌面被控", "Allow remote access to the root desktop");
                Item::new(Lead::Icon(ic::SHIELD), title)
                    .desc(tr(
                        "开启后可远程访问当前 root 桌面，「我的设备」可直接免确认连入。关闭后立即断开当前远程桌面。",
                        "Allow remote access to the current root desktop; \"My Devices\" can connect unattended. Turning this off ends the current desktop session.",
                    ))
                    .show(ui, |ui| {
                        if switch(ui, &mut enabled, true, title).changed() {
                            b.act(&format!("set\troot-desktop\t{}", enabled as u8));
                        }
                    });
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                let title = tr("连接时唤醒屏幕", "Wake display on connect");
                let mut wake = snap.wake_display_on_connect;
                Item::new(Lead::Icon(ic::DESKTOP), title)
                    .desc(tr(
                        "远程连入时自动点亮休眠中的显示器，避免黑屏无法捕获",
                        "Automatically wake a sleeping display when a remote session connects",
                    ))
                    .show(ui, |ui| {
                        if switch(ui, &mut wake, true, title).changed() {
                            b.set_wake_display_on_connect(wake);
                        }
                    });
            }
            #[cfg(target_os = "macos")]
            {
                Item::new(Lead::Icon(ic::DESKTOP), tr("恢复显示布局", "Restore display layout"))
                    .desc(tr(
                        "隐私屏未能退出时重试。恢复会断开远程桌面，并在需要时先锁定这台 Mac。",
                        "Retry an incomplete privacy screen exit. Recovery disconnects remote desktops and locks this Mac first if required.",
                    ))
                    .show(ui, |ui| {
                        if Btn::new(tr("恢复", "Restore")).enabled(!b.vdisplay_busy()).show(ui).clicked() {
                            b.recover_local_layout();
                        }
                    });
            }
        });

        ui.add_space(22.0);
        let title = format!("Remote Control v{}", crate::update::APP_VERSION);
        #[cfg(target_os = "linux")]
        {
            let desc = tr(
                "Linux 版通过系统包管理器或 GitHub Releases 更新",
                "Update Linux builds via your package manager or GitHub Releases",
            );
            let mut open_repo = false;
            set_head_with(ui, tr("关于", "About"), None, 0.0, |ui| {
                if set_head_link(ui, "GitHub", crate::update::GITHUB_URL).clicked() {
                    open_repo = true;
                }
            });
            if open_repo && let Err(e) = crate::doctor::open_shell_target(crate::update::GITHUB_URL) {
                self.toast(Tone::Warn, format!("{e:#}"));
            }
            group(ui, |ui| {
                Item::new(Lead::Icon(ic::INFO), &title).desc(desc).first(true).show(ui, |_| {});
            });
        }
        #[cfg(not(target_os = "linux"))]
        {
        let phase = self.self_update.snapshot();
        let controlling_others = !self.b.sessions().is_empty();
        let being_controlled = snap.hosting.is_some();
        let desc = match &phase {
            UpdatePhase::Idle => tr("仅支持手动检查更新，不在后台自动弹窗", "Check for updates manually; never prompts in background").to_string(),
            UpdatePhase::Checking => tr("正在检查更新…", "Checking for updates…").to_string(),
            UpdatePhase::UpToDate(channel) => {
                let current_pre = crate::update::is_prerelease(crate::update::APP_VERSION);
                match (channel, current_pre) {
                    (crate::update::UpdateChannel::Stable, true) => {
                        tr("当前为预览版，暂无更新的正式版", "On pre-release; no newer stable").to_string()
                    }
                    (crate::update::UpdateChannel::Stable, false) => {
                        tr("已是最新正式版", "Up to date (stable)").to_string()
                    }
                    (crate::update::UpdateChannel::Prerelease, true) => {
                        tr("已是最新预览版", "Up to date (pre-release)").to_string()
                    }
                    (crate::update::UpdateChannel::Prerelease, false) => {
                        tr("已是最新版本", "Up to date").to_string()
                    }
                }
            }
            UpdatePhase::Available(m) => {
                let next = m.version.trim().trim_start_matches('v');
                let pre = crate::update::is_prerelease(next);
                let note = m.notes.lines().next().map(str::trim).unwrap_or("");
                let head = if is_en() {
                    if pre { format!("Pre-release available v{next}") } else { format!("Stable available v{next}") }
                } else if pre {
                    format!("发现新预览版 v{next}")
                } else {
                    format!("发现新正式版 v{next}")
                };
                if note.is_empty() { head } else { format!("{head} · {note}") }
            }
            UpdatePhase::ManualAvailable { version, notes, .. } => {
                let v = version.trim().trim_start_matches('v');
                let pre = crate::update::is_prerelease(v);
                let mut msg = if is_en() {
                    let head = if pre { format!("Pre-release available v{v}") } else { format!("Stable available v{v}") };
                    format!("{head}. This release has no macOS update manifest; download it manually from Releases.")
                } else {
                    let head = if pre { format!("发现新预览版 v{v}") } else { format!("发现新正式版 v{v}") };
                    format!("{head}，当前发布尚未提供 macOS 更新清单，请前往发布页手动下载。")
                };
                if let Some(note) = notes.lines().next().map(str::trim).filter(|s| !s.is_empty()) {
                    msg.push(' '); msg.push_str(note);
                }
                msg
            }
            UpdatePhase::DownloadedPackage { version, path } => {
                let guide = if is_en() {
                    format!("Downloaded and verified v{version}. Unzip the package and drag Remote Control.app into Applications to replace the old version.")
                } else {
                    format!("v{version} 安装包已下载并校验。请解压后将 Remote Control.app 拖入「应用程序」替换旧版。")
                };
                format!("{guide}\n{}", path.display())
            }
            UpdatePhase::Downloading { version, done, total } => match total.filter(|&t| t > 0) {
                Some(t) => {
                    let pct = done.saturating_mul(100) / t;
                    if is_en() {
                        format!("Downloading v{version} · {pct}% ({:.1} / {:.1} MB)", *done as f64 / 1e6, t as f64 / 1e6)
                    } else {
                        format!("正在下载 v{version} · {pct}%（{:.1} / {:.1} MB）", *done as f64 / 1e6, t as f64 / 1e6)
                    }
                }
                None => {
                    if is_en() {
                        format!("Downloading v{version} ({:.1} MB)…", *done as f64 / 1e6)
                    } else {
                        format!("正在下载 v{version}（{:.1} MB）…", *done as f64 / 1e6)
                    }
                }
            },
            UpdatePhase::ReadyToApply(..) => tr("正在应用更新并重启…", "Applying update and restarting…").to_string(),
            UpdatePhase::Error(e) => {
                if is_en() {
                    format!("Update failed: {e}")
                } else {
                    format!("更新失败：{e}")
                }
            }
        };
        let mut open_repo = false;
        set_head_with(ui, tr("关于", "About"), None, 0.0, |ui| {
            if set_head_link(ui, "GitHub", crate::update::GITHUB_URL).clicked() {
                open_repo = true;
            }
        });
        if open_repo && let Err(e) = crate::doctor::open_shell_target(crate::update::GITHUB_URL) {
            self.toast(Tone::Warn, format!("{e:#}"));
        }
        let mut trigger_check: Option<crate::update::UpdateChannel> = None;
        let cur_channel = self.update_channel;
        group(ui, |ui| {
            let mut split_check = |ui: &mut egui::Ui, label: &str| {
                let (clicked, picked) = update_split_button(ui, label, cur_channel);
                if let Some(ch) = picked {
                    trigger_check = Some(ch);
                } else if clicked {
                    trigger_check = Some(cur_channel);
                }
            };
            Item::new(Lead::Icon(ic::INFO), &title).desc(&desc).right_width(320.0).first(true).show(ui, |ui| match &phase {
                UpdatePhase::Idle => {
                    split_check(ui, tr("检查更新", "Check for Updates"));
                }
                UpdatePhase::Checking => {
                    Btn::new(tr("检查中…", "Checking…")).enabled(false).show(ui);
                }
                UpdatePhase::UpToDate(_) => {
                    split_check(ui, tr("重新检查", "Check Again"));
                }
                UpdatePhase::Available(m) => {
                    split_check(ui, tr("重新检查", "Recheck"));
                    if !crate::update::can_apply_in_place_cached() {
                        if Btn::new(tr("下载安装包", "Download Package")).look(Look::Primary).show(ui).clicked() {
                            self.self_update.start_download(ui.ctx(), m.clone());
                        }
                    } else if Btn::new(tr("立即更新", "Update Now")).look(Look::Primary).show(ui).clicked() {
                        if controlling_others {
                            self.toast(
                                Tone::Warn,
                                tr("当前正在远控其他设备，请先关闭远控窗口后再更新", "Close active viewer windows before updating"),
                            );
                        } else {
                            let svc = self.b.service_installed() && !self.b.service_other();
                            if being_controlled
                                && let Err(e) = crate::update::can_apply_unattended(svc)
                            {
                                self.toast(Tone::Warn, format!("{e:#}"));
                            } else {
                                if being_controlled {
                                    self.toast(
                                        Tone::Info,
                                        tr("正在下载更新，完成后将短暂断开并自动重连", "Downloading update; remote session will reconnect automatically"),
                                    );
                                }
                                self.self_update.start_download(ui.ctx(), m.clone());
                            }
                        }
                    }
                }
                UpdatePhase::ManualAvailable { release_url, .. } => {
                    split_check(ui, tr("重新检查", "Recheck"));
                    if Btn::new(tr("打开发布页", "Open Releases")).look(Look::Primary).show(ui).clicked()
                        && let Err(e) = crate::doctor::open_shell_target(release_url)
                    { self.toast(Tone::Warn, format!("{e:#}")); }
                }
                UpdatePhase::DownloadedPackage { path, .. } => {
                    split_check(ui, tr("重新检查", "Recheck"));
                    if cfg!(target_os = "macos")
                        && Btn::new(tr("在访达中显示", "Show in Finder")).look(Look::Primary).show(ui).clicked()
                    {
                        match std::process::Command::new("/usr/bin/open").arg("-R").arg("--").arg(path).spawn() {
                            Ok(mut child) => {
                                std::thread::spawn(move || { let _ = child.wait(); });
                            }
                            Err(e) => self.toast(Tone::Warn, format!("{e:#}")),
                        }
                    }
                }
                UpdatePhase::Downloading { .. } if !crate::update::can_apply_in_place_cached() => {
                    Btn::new(tr("下载中…", "Downloading…")).enabled(false).show(ui);
                }
                UpdatePhase::Downloading { .. } | UpdatePhase::ReadyToApply(..) => {
                    Btn::new(tr("更新中…", "Updating…")).enabled(false).show(ui);
                }
                UpdatePhase::Error(_) => {
                    if !crate::update::can_apply_in_place_cached() && Btn::new(tr("打开发布页", "Open Releases")).show(ui).clicked() {
                        let url = format!("{}/releases/latest", crate::update::GITHUB_URL);
                        if let Err(e) = crate::doctor::open_shell_target(&url) { self.toast(Tone::Warn, format!("{e:#}")); }
                    }
                    split_check(ui, tr("重试", "Retry"));
                }
            });
        });
        if let Some(ch) = trigger_check {
            self.update_channel = ch;
            self.self_update.start_check(ui.ctx(), ch);
        }
        }
        if !self.host_only {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if Btn::new(tr("高级 · 批量部署与运维 ›", "Advanced · Batch Deploy & Ops ›"))
                    .look(Look::Ghost)
                    .show(ui)
                    .clicked()
                {
                    self.deploy_opts.advanced_open = true;
                    self.page_anim = Some(std::time::Instant::now());
                }
            });
        }
        ui.spacing_mut().item_spacing = spacing;
    }

    fn fetch_batch_code(&mut self, snap: &Snap, force_new: bool) -> Option<String> {
        if super::backend::PREVIEW {
            self.b.preview_only();
            return None;
        }
        let Some(ttl) = self.deploy_opts.parsed_ttl() else {
            self.toast(Tone::Err, tr("有效期需为 1–720 小时", "TTL must be 1–720 hours"));
            return None;
        };
        let Some(max_devices) = self.deploy_opts.parsed_max_devices() else {
            self.toast(Tone::Err, tr("设备上限需为 1–5000", "Device limit must be 1–5000"));
            return None;
        };
        let reply = if !force_new {
            match self.b.request("batch-code-current") {
                Ok(code) if !code.trim().is_empty() => Ok(code),
                Err(e) if e.to_string().contains("no active batch code") => {
                    self.b.request(&format!("batch-code\t{ttl}\t{max_devices}"))
                }
                other => other,
            }
        } else {
            self.b.request(&format!("batch-code\t{ttl}\t{max_devices}"))
        };
        let Ok(raw) = reply else {
            self.toast(Tone::Err, tr("未能获取批量注册码，请检查后台服务是否在线且已更新", "Could not get a batch code; check that the service is online and up to date"));
            return None;
        };
        let code = raw.trim();
        if !rc_ident::batch_code::BatchCode::decode(code).is_ok_and(|c| c.controller.to_string() == snap.me) {
            self.toast(Tone::Err, tr("未收到本机的有效批量注册码", "No valid batch code for this controller"));
            return None;
        }
        Some(code.to_owned())
    }

    fn advanced_deploy(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        use crate::deploy::DeployTarget;
        self.deploy_opts.init_from_snap(snap);

        ui.horizontal(|ui| {
            if Btn::new(tr("← 返回设置", "← Back to Settings")).look(Look::Ghost).show(ui).clicked() {
                self.deploy_opts.advanced_open = false;
                self.page_anim = Some(std::time::Instant::now());
            }
        });
        ui.add_space(6.0);
        set_title(ui, tr("高级 · 批量部署与运维", "Advanced · Batch Deploy & Ops"));

        // 1. 批量注册码
        set_head(
            ui,
            tr("批量注册码", "Batch Enrollment Code"),
            Some(tr("单向免确认入组；撤销仅拦截后续新机，不影响已入组设备", "One-way unattended enrollment; revoking keeps enrolled devices")),
        );
        group(ui, |ui| {
            let status_desc = if let Some(batch) = &snap.batch {
                let remaining = LabelTime::remaining(batch.remaining_secs, self.snapshot_at.elapsed(), false).display(ui.ctx());
                let rem = if remaining == 0 {
                    tr("已过期", "expired").to_string()
                } else if remaining >= 3600 {
                    if is_en() { format!("{}h left", remaining / 3600) } else { format!("剩余 {} 小时", remaining / 3600) }
                } else {
                    let mins = (remaining / 60).max(1);
                    if is_en() { format!("{mins}m left") } else { format!("剩余 {mins} 分钟") }
                };
                if is_en() {
                    format!("Enrolled {}/{} ({}){}", batch.enrolled, batch.max_devices, rem, if batch.usable { "" } else { " — inactive" })
                } else {
                    format!("已注册 {}/{} 台（{}）{}", batch.enrolled, batch.max_devices, rem, if batch.usable { "" } else { " — 已失效" })
                }
            } else {
                tr("当前无生效批量码；点右侧生成，或在复制/导出时按下方额度自动签发", "No active batch code; generate now or mint automatically on Copy/Export").to_string()
            };
            let has_batch = snap.batch.is_some();
            let mut gen_new = false;
            let mut do_revoke = false;
            Item::new(Lead::Icon(ic::SHIELD), tr("当前状态", "Current Status"))
                .desc(&status_desc)
                .first(true)
                .show(ui, |ui| {
                    let lbl = if has_batch { tr("重新生成", "Regenerate") } else { tr("生成注册码", "Generate") };
                    if Btn::new(lbl).look(Look::Primary).show(ui).clicked() {
                        gen_new = true;
                    }
                    if has_batch && Btn::new(tr("撤销", "Revoke")).show(ui).clicked() {
                        do_revoke = true;
                    }
                });
            if do_revoke {
                if super::backend::PREVIEW {
                    self.b.preview_only();
                } else {
                    match self.b.request("batch-revoke") {
                        Ok(reply) if reply.is_empty() => {
                            self.toast(Tone::Ok, tr("已撤销批量注册码（已注册设备不受影响）", "Batch code revoked (enrolled devices kept)"));
                        }
                        _ => self.toast(Tone::Err, tr("撤销失败，请检查后台服务版本和连接", "Revocation failed; check the service version and connection")),
                    }
                }
            }
            if gen_new && self.fetch_batch_code(snap, true).is_some() {
                self.toast(Tone::Ok, tr("已生成新的批量注册码", "Issued a new batch enrollment code"));
            }

            Item::new(Lead::Icon(ic::REFRESH), tr("新码额度（小时 / 台数）", "New Code Quota (Hours / Devices)"))
                .desc(tr("范围 1–720 小时、1–5000 台；修改后点击「重新生成」生效", "Range 1–720h, 1–5000 devices; click Regenerate to apply"))
                .right_width(310.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    // Item right slot is right-to-left: emit reversed so it reads (24h) (72h) (7d) [hours] / [devices].
                    set_num(ui, &mut self.deploy_opts.max_devices_text);
                    ui.label(egui::RichText::new("/").color(pal().text3));
                    set_num(ui, &mut self.deploy_opts.ttl_text);
                    for &(h, lbl) in &[(168u64, "7d"), (72, "72h"), (24, "24h")] {
                        if set_chip(ui, lbl, self.deploy_opts.ttl_text.trim() == h.to_string()).clicked() {
                            self.deploy_opts.ttl_text = h.to_string();
                        }
                    }
                });
        });

        // 2. 表格式部署配置
        ui.add_space(22.0);
        set_head(
            ui,
            tr("新设备部署配置", "New Device Provisioning"),
            Some(tr("选择目标系统与参数，实时生成对应一键命令或 deploy.toml", "Pick target OS and options to generate a one-liner or deploy.toml")),
        );
        let active_relay_count = snap.active_relays().filter(|r| !r.url.is_empty()).count();
        group(ui, |ui| {
            let targets = [DeployTarget::Windows, DeployTarget::MacOs, DeployTarget::LinuxDesktop, DeployTarget::LinuxHeadless];
            let labels = [
                "Windows",
                "macOS",
                tr("Linux 桌面", "Linux Desktop"),
                tr("Linux 无头", "Linux Headless"),
            ];
            let cur_idx = targets.iter().position(|&t| t == self.deploy_opts.target).unwrap_or(0);
            Item::new(Lead::Icon(ic::DEVICES), tr("目标系统", "Target OS"))
                .desc(match self.deploy_opts.target {
                    DeployTarget::Windows => tr("支持 PowerShell 一键命令与同目录 deploy.toml 零接触装服务", "Supports PowerShell one-liner and adjacent deploy.toml with service install"),
                    DeployTarget::MacOs => tr("远程桌面仍需本机或 MDM 授予屏幕录制与辅助功能权限；仅用户级登录自启", "Remote desktop still requires Screen Recording & Accessibility TCC; per-user LaunchAgent only"),
                    DeployTarget::LinuxDesktop => tr("支持 XDG 登录后自启；Wayland 首次连接需本机确认 Portal 授权", "Uses XDG login autostart; Wayland requires local Portal consent on first connect"),
                    DeployTarget::LinuxHeadless => tr("纯命令行/文件托管，无桌面界面；常驻请配 systemd StateDirectory/RuntimeDirectory", "Headless CLI/files only; use systemd StateDirectory/RuntimeDirectory for persistence"),
                })
                .first(true)
                .right_width(340.0)
                .show(ui, |ui| {
                    if let Some(next) = set_seg(ui, &labels, cur_idx) {
                        self.deploy_opts.target = targets[next];
                    }
                });

            let relay_desc = if active_relay_count == 0 {
                tr("本机未配置自建中转（空列表将保留目标机既有中转）", "No local private relays configured (empty list keeps target's relays)").to_string()
            } else if is_en() {
                format!("Include this PC's {active_relay_count} active private relay(s)")
            } else {
                format!("自动带上本机当前 {active_relay_count} 个自建中转")
            };
            Item::new(Lead::Icon(ic::SERVER), tr("同步本机自建中转", "Include Local Private Relays"))
                .desc(&relay_desc)
                .show(ui, |ui| {
                    switch(ui, &mut self.deploy_opts.sync_local_relays, active_relay_count > 0, "deploy-sync-relays");
                });

            Item::new(Lead::Icon(ic::SERVER), tr("额外中转码 / URL", "Extra Relay Codes / URLs"))
                .desc(tr("选填，逗号分隔 rcr1… 或中转地址", "Optional, comma-separated rcr1… or relay URLs"))
                .show(ui, |ui| {
                    set_field(
                        ui,
                        egui::TextEdit::singleline(&mut self.deploy_opts.custom_relays)
                            .hint_text("rcr1…"),
                        Vec2::new(220.0, 28.0),
                        8,
                        FontId::proportional(13.0),
                        true,
                    );
                });

            Item::new(Lead::Icon(ic::SERVER), tr("公网中转辅助", "Public Relay Assist"))
                .desc(tr("无自建中转时建议开启", "Recommended when no private relay is configured"))
                .show(ui, |ui| {
                    switch(ui, &mut self.deploy_opts.public_relays, true, "deploy-public-relays");
                });

            Item::new(Lead::Icon(ic::RENAME), tr("设备名称（选填）", "Device Name (Optional)"))
                .desc(tr("留空使用目标计算机名（批量装机建议留空）", "Leave blank to use each machine's hostname"))
                .show(ui, |ui| {
                    set_field(
                        ui,
                        egui::TextEdit::singleline(&mut self.deploy_opts.name)
                            .hint_text(tr("默认计算机名", "Hostname")),
                        Vec2::new(220.0, 28.0),
                        8,
                        FontId::proportional(13.0),
                        true,
                    );
                });

            let is_win = self.deploy_opts.target == DeployTarget::Windows;
            let is_headless = self.deploy_opts.target == DeployTarget::LinuxHeadless;
            if !is_headless {
                Item::new(Lead::Icon(ic::SHIELD), tr("仅被控模式", "Host-Only Mode"))
                    .desc(tr("对方大厅隐藏主控入口，只接受远控", "Hide viewer controls on the target machine"))
                    .show(ui, |ui| {
                        switch(ui, &mut self.deploy_opts.host_only, true, "deploy-host-only");
                    });
            }
            if is_win {
                Item::new(Lead::Icon(ic::SERVICE), tr("安装后台服务", "Install Windows Service"))
                    .desc(tr("自动安装系统服务，支持开机上线与锁屏/UAC 远控", "Install Windows service for boot-online, lock screen & UAC"))
                    .show(ui, |ui| {
                        switch(ui, &mut self.deploy_opts.install_service, true, "deploy-install-svc");
                    });
            } else if !is_headless {
                let boot_desc = if self.deploy_opts.target == DeployTarget::MacOs {
                    tr("写入用户级 LaunchAgent，登录后自动后台上线", "Configure per-user LaunchAgent to start hidden at login")
                } else {
                    tr("写入 XDG autostart，桌面登录后自动后台上线", "Configure XDG autostart to start hidden at desktop login")
                };
                Item::new(Lead::Icon(ic::SERVICE), tr("登录自动上线", "Start at Login"))
                    .desc(boot_desc)
                    .show(ui, |ui| {
                        switch(ui, &mut self.deploy_opts.boot_online, true, "deploy-boot-online");
                    });
            }

            Item::new(Lead::Icon(ic::SHIELD), tr("常用权限与行为", "Permissions & Behavior"))
                .desc(tr("点击切换目标端默认开关", "Toggle target default capabilities"))
                .show(ui, |_| {});
            egui::Frame::new()
                .inner_margin(Margin { left: 50, right: 18, top: 0, bottom: 14 })
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        if set_chip(ui, tr("局域网发现", "LAN"), self.deploy_opts.lan_visible).clicked() {
                            self.deploy_opts.lan_visible = !self.deploy_opts.lan_visible;
                        }
                        if !is_headless {
                            if set_chip(ui, tr("锁屏控制", "Lock Screen"), self.deploy_opts.lock_control).clicked() {
                                self.deploy_opts.lock_control = !self.deploy_opts.lock_control;
                            }
                            if set_chip(ui, tr("插电防休眠", "Stay Awake"), self.deploy_opts.stay_awake).clicked() {
                                self.deploy_opts.stay_awake = !self.deploy_opts.stay_awake;
                            }
                            if set_chip(ui, tr("部署后开大厅", "Open Lobby"), self.deploy_opts.open_lobby).clicked() {
                                self.deploy_opts.open_lobby = !self.deploy_opts.open_lobby;
                            }
                        }
                        if is_win && set_chip(ui, tr("允许 --admin", "Allow --admin"), self.deploy_opts.ai_admin).clicked() {
                            self.deploy_opts.ai_admin = !self.deploy_opts.ai_admin;
                        }
                    });
                });
        });

        // 3. 实时预览与导出
        ui.add_space(22.0);
        set_head(
            ui,
            tr("导出与一键命令", "Export & One-Liner"),
            Some(tr("预览默认脱敏；点击复制或导出时才填入真实批量码", "Preview masks the live code; real token is filled only on Copy or Export")),
        );
        let is_win = self.deploy_opts.target == DeployTarget::Windows;
        let mut do_copy = false;
        let mut do_export = false;
        group(ui, |ui| {
            let copy_lbl = match self.deploy_opts.target {
                DeployTarget::Windows => tr("复制 PowerShell 命令", "Copy PowerShell"),
                DeployTarget::MacOs => tr("复制 macOS 命令", "Copy macOS Command"),
                DeployTarget::LinuxDesktop | DeployTarget::LinuxHeadless => tr("复制 Linux 命令", "Copy Linux Command"),
            };
            Item::new(Lead::Icon(ic::COPY), tr("生成并导出", "Generate & Export"))
                .desc(tr("剪贴板和导出文件均含有效入组凭据，请仅交给管理员", "Copied commands and exported files contain live enrollment credentials"))
                .first(true)
                .right_width(360.0)
                .show(ui, |ui| {
                    if Btn::new(copy_lbl).look(Look::Primary).show(ui).clicked() {
                        do_copy = true;
                    }
                    if is_win && Btn::new(tr("导出 deploy.toml", "Export deploy.toml")).show(ui).clicked() {
                        do_export = true;
                    }
                    let prev_lbl = if self.deploy_opts.preview_open { tr("收起预览", "Hide Preview") } else { tr("查看预览", "Preview") };
                    if Btn::new(prev_lbl).look(Look::Ghost).show(ui).clicked() {
                        self.deploy_opts.preview_open = !self.deploy_opts.preview_open;
                    }
                });
            if self.deploy_opts.preview_open {
                let preview_token = if snap.batch.as_ref().is_some_and(|b| b.usable) {
                    tr("<rcb1…(已签发)>", "<rcb1…(active)>")
                } else {
                    tr("<生成后自动填入 rcb1…>", "<rcb1…(auto-minted on copy/export)>")
                };
                let preview_cfg = self.deploy_opts.build_deploy_config(snap, preview_token.to_owned());
                let mut text = crate::deploy::render_command(&preview_cfg, self.deploy_opts.target);
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(pal().field)
                    .stroke(Stroke::new(1.0, pal().stroke))
                    .corner_radius(8.0)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut text)
                                    .font(FontId::monospace(11.5))
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        });
                    });
            }
        });
        if (do_copy || do_export) && let Some(code) = self.fetch_batch_code(snap, false) {
            let cfg = self.deploy_opts.build_deploy_config(snap, code);
            if do_export {
                match crate::deploy::export_config(&cfg) {
                    Ok(path) => self.toast(Tone::Ok, format!("{} {}", tr("已导出至", "Saved to"), path.display())),
                    Err(e) => self.toast(Tone::Err, format!("{e:#}")),
                }
            } else {
                ui.ctx().copy_text(crate::deploy::render_command(&cfg, self.deploy_opts.target));
                self.toast(Tone::Ok, tr("已复制；命令含有效注册码，请仅交给管理员", "Copied; this command contains a live enrollment code. Share only with administrators."));
            }
        }

        // 4. 已登记设备批量运维
        ui.add_space(22.0);
        let online_pcs: Vec<_> = snap.devs.iter()
            .filter(|d| d.listed && !d.phone && matches!(d.status, Status::Online { .. }))
            .collect();
        let updatable: Vec<_> = online_pcs.iter().filter(|d| d.can_remote_update()).collect();
        set_head(
            ui,
            tr("已登记设备批量运维", "Fleet Operations"),
            Some(tr("仅对已设本机为「我的设备」（免确认）的在线电脑生效；同步中转会替换目标端原有私有列表", "Applies only to online PCs that auto-accept this computer; relay sync replaces target private relays")),
        );
        group(ui, |ui| {
            let updating = self.remote_update.upgrade().is_some();
            if !updatable.is_empty() || updating {
                let targets: Vec<_> = updatable.iter()
                    .filter(|d| d.version.is_empty() || crate::update::is_newer(crate::update::APP_VERSION, &d.version))
                    .map(|d| d.id)
                    .collect();
                let batch_desc = if is_en() {
                    format!("{} updatable PCs online, {} older/unknown version", updatable.len(), targets.len())
                } else {
                    format!("当前 {} 台可远程升级电脑在线，其中 {} 台版本较旧或未知", updatable.len(), targets.len())
                };
                Item::new(Lead::Icon(ic::REFRESH), tr("批量远程升级", "Batch Remote Update"))
                    .desc(&batch_desc)
                    .first(true)
                    .show(ui, |ui| {
                        let label = if updating { tr("升级中…", "Updating…") } else { tr("升级旧版设备", "Update Outdated") };
                        if Btn::new(label).enabled(!updating && !targets.is_empty()).show(ui).clicked() {
                            self.trigger_batch_remote_update(ui.ctx(), targets);
                        }
                    });
            }
            let sync_desc = if active_relay_count == 0 {
                tr("同步本机公网中转开关到全部在线设备（清空对方私有列表）", "Sync public relay setting to all online PCs (clears private relays)")
            } else {
                tr("把本机自建中转列表和策略同步到全部在线设备（替换对方私有列表）", "Sync this PC's private relays and policy to all online PCs (replaces target list)")
            };
            Item::new(Lead::Icon(ic::SERVER), tr("批量同步中转配置", "Sync Relay Config"))
                .desc(sync_desc)
                .first(updatable.is_empty() && !updating)
                .show(ui, |ui| {
                    let targets: Vec<EndpointId> = online_pcs.iter().map(|d| d.id).collect();
                    if Btn::new(tr("同步到全部在线设备", "Sync to Online PCs"))
                        .enabled(!targets.is_empty())
                        .show(ui)
                        .clicked()
                    {
                        self.sync_relays_to_all(ui.ctx(), snap, targets);
                    }
                });
        });
    }


    /// 设置 → 自建中转: the relays this computer owns, tried top to bottom.
    /// A relay code pasted under them adds one; each can go (with 撤回).
    pub(super) fn relays(&mut self, ui: &mut egui::Ui, snap: &Snap) {
        let job = self.b.job().filter(|j| j.what.starts_with("relay-"));
        let running = job.as_ref().is_some_and(|j| j.answer.is_none());
        if let Some(j) = &job
            && let Some(answer) = &j.answer
        {
            match (j.what.as_str(), answer) {
                ("relay-claim", Ok(url)) => {
                    let host = host_of(url);
                    self.toast(Tone::Ok, if is_en() { format!("Added relay {host}") } else { format!("已添加中转 {host}") });
                    self.adding_relay = false;
                    self.relay_paste.clear();
                }
                (_, Err(e)) => {
                    self.toast(Tone::Err, e.clone());
                }
                _ => {}
            }
            self.b.clear_job();
        }
        let relays: Vec<_> = snap.relays.iter().enumerate().filter(|(_, r)| !self.hidden_relay(&r.url)).collect();
        let can_probe = relays.iter().any(|(_, r)| r.state != "off");
        // The node probes the relays every few seconds; 重新测速 asks it to now.
        let probing = self.relay_probe_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1));

        let mut manual_refresh = false;
        set_head_with(
            ui,
            tr("自建中转", "Private Relays"),
            None,
            if relays.is_empty() { 0.0 } else { 26.0 },
            |ui| {
                if relays.is_empty() {
                    return;
                }
                if probing {
                    // `.sh-act.spinning`: turned off while its icon turns, once in .75s.
                    let tip = tr("测速中…", "Probing…");
                    let (rect, r) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, false, tip));
                    let mut p = ui.painter().clone();
                    p.multiply_opacity(0.42);
                    let turn = (ui.input(|i| i.time) / 0.75).fract() as f32 * std::f32::consts::TAU;
                    w_glyph(&p, rect.center(), ic::REFRESH, 13.0, pal().text2, turn);
                    ui.ctx().request_repaint();
                    r.on_hover_text(tip);
                } else if ui.add_enabled_ui(can_probe, |ui| {
                    icon_button(ui, ic::REFRESH, 26.0, 13.0, tr("重新测速", "Re-test latency"), false)
                }).inner.clicked() {
                    manual_refresh = true;
                }
            },
        );
        if manual_refresh {
            self.relay_probe_at = Some(Instant::now());
            self.b.act("relay-probe");
        }
        let relay_hi = self.settings_highlight(ui.ctx(), SettingsTarget::Relays);
        let relay_resp = group_highlighted(ui, relay_hi, |ui| {
            for (row, &(i, r)) in relays.iter().enumerate() {
                let primary = i == 0 && snap.relay_primary;
                let via = host_of(&r.via);
                let (state, color): (String, _) = match r.state.as_str() {
                    "off" => (tr("已停用", "Disabled").into(), pal().gone),
                    "home" => (tr("首选 · 已连接", "Primary · Connected").into(), pal().green),
                    "on" => (tr("已连接", "Connected").into(), pal().green),
                    "pdown" if !r.via.is_empty() => (
                        if is_en() { format!("Primary unavailable · fallback {via}") } else { format!("首选不可用，备选 {via}") },
                        pal().amber,
                    ),
                    "pdown" => (tr("首选不可用", "Primary unavailable").into(), pal().amber),
                    "down" => (tr("未连接", "Not connected").into(), pal().amber),
                    "fail" => (tr("名单同步失败", "List sync failed").into(), pal().amber),
                    _ => (tr("正在连接…", "Connecting…").into(), pal().gone),
                };
                let desc_suffix = match r.rtt_ms {
                    _ if r.state == "off" => None,
                    Some(ms) => {
                        let ms = ms.max(1);
                        let sc = if ms >= 200 { pal().amber_text } else { pal().text2 };
                        Some((format!(" · {ms} ms"), sc))
                    }
                    None if r.state == "wait" => Some((tr(" · 测速中…", " · Testing…").to_string(), pal().text2)),
                    None if matches!(r.state.as_str(), "down" | "pdown") => Some((tr(" · 超时", " · Timed out").to_string(), pal().amber_text)),
                    None => None,
                };
                let host = host_of(&r.url);
                let mut enabled = r.state != "off";
                let (mut remove, mut pick, mut unpick, mut toggled) = (false, false, false, false);
                let line = Item {
                    title_font: FontId::monospace(13.0),
                    desc: Some((&state, if color == pal().amber { pal().amber_text } else { pal().text2 })),
                    desc_suffix,
                    ..Item::new(Lead::Dot(color), &host).first(row == 0)
                };
                line.show(ui, |ui| {
                    let rem_acc = if is_en() { format!("Remove {host}") } else { format!("移除 {host}") };
                    remove = icon_button(ui, ic::DEL, 32.0, 14.0, &rem_acc, true).clicked();
                    let tog_acc = if is_en() { format!("Enable {host}") } else { format!("启用 {host}") };
                    toggled = switch(ui, &mut enabled, true, &tog_acc).changed();
                    if r.state == "off" { return; }
                    if primary {
                        let acc = if is_en() { format!("Clear {host} as primary") } else { format!("取消首选 {host}") };
                        unpick = Btn::new(tr("取消首选", "Clear Primary"))
                            .look(Look::Ghost)
                            .name(acc)
                            .show(ui)
                            .on_hover_text(tr("不设首选：每次连接自动选最快的中转", "No primary: each connection takes the fastest relay"))
                            .clicked();
                    } else {
                        let pick_acc = if is_en() { format!("Set {host} as primary") } else { format!("设为首选 {host}") };
                        pick = Btn::new(tr("设为首选", "Set as Primary"))
                            .look(Look::Ghost)
                            .name(pick_acc)
                            .show(ui)
                            .on_hover_text(tr(
                                "走中转时固定走它；它不可用时自动换到别的中转",
                                "Relayed traffic goes through it; another relay takes over while it is down",
                            ))
                            .clicked();
                    }
                });
                if toggled {
                    self.b.act(&format!("relay-enable\t{}\t{}", r.url, if enabled { "1" } else { "0" }));
                }
                if pick {
                    self.b.act(&format!("relay-use\t{}", r.url));
                    let msg = if is_en() { format!("Set {host} as primary") } else { format!("已将 {host} 设为首选") };
                    self.toast(Tone::Ok, msg);
                }
                if unpick {
                    self.b.act("relay-no-primary");
                    self.toast(Tone::Ok, tr("已取消首选：每次连接自动选最快的中转", "Primary cleared: each connection takes the fastest relay"));
                }
                if remove {
                    let msg = if is_en() { format!("Removed relay {host}") } else { format!("已移除中转 {host}") };
                    self.undoable(Undoable::Relay(r.url.clone()), msg);
                }
            }
            let first = relays.is_empty();
            let adding = self.adding_relay;
            // `.item.add-form`: slides down into place (.3s) when opened.
            reveal(ui, Id::new("relay-add-form"), adding, 0.0, |ui| {
                let c = pal();
                let w = ui.available_width();
                // padding 12, a 32px field, 5px, the 17.4px hint, 12.
                let (rect, _) = ui.allocate_exact_size(vec2(w, 78.4), Sense::hover());
                if !first {
                    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.sep));
                }
                let top = rect.top() + 12.0;
                glyph(ui.painter(), pos2(rect.left() + 25.0, top + 9.0), ic::SERVER, 17.0, w_accent_text());
                let inner = Rect::from_min_max(pos2(rect.left() + 48.0, top), pos2(rect.right() - 14.0, top + 32.0));
                ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let ready = !running && !self.relay_paste.trim().is_empty();
                    let add = if running {
                        Btn::new(tr("添加中…", "Adding…")).busy().enabled(false).show(ui)
                    } else {
                        Btn::new(tr("添加", "Add")).look(Look::Primary).enabled(ready).show(ui)
                    };
                    let cancel = Btn::new(tr("取消", "Cancel")).look(Look::Ghost).show(ui).clicked();
                    ui.add_space(6.0);
                    let hint = RichText::new(tr("粘贴中转码", "Paste relay code")).color(c.text3);
                    let edit = TextEdit::singleline(&mut self.relay_paste).hint_text(hint);
                    let e = set_field(ui, edit, vec2(ui.available_width(), 32.0), 12, font(14.0), !running);
                    if ui.ctx().memory(|m| m.focused().is_none()) && !running && self.relay_paste.is_empty() {
                        e.request_focus();
                    }
                    let enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let esc = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if cancel || esc {
                        self.adding_relay = false;
                        self.relay_paste.clear();
                    }
                    if (add.clicked() || enter) && ready {
                        self.b.start_job(format!("relay-claim\t{}", self.relay_paste.replace(['\t', '\r', '\n'], " ")));
                    }
                });
                // The hint, with the command in the code font.
                let (before, after) = if is_en() { ("Run ", " on your relay server to get a relay code") } else { ("在自建中转服务器上运行 ", " 获取中转码") };
                let fmt = |f: FontId| TextFormat { font_id: f, color: c.text2, line_height: Some(17.4), ..Default::default() };
                let mono_fmt = if cfg!(target_os = "macos") {
                    // Center Menlo within the 17.4pt row to align with adjacent CJK/Latin text.
                    TextFormat { font_id: FontId::monospace(12.0), color: c.text2, valign: Align::Center, ..Default::default() }
                } else {
                    fmt(FontId::monospace(12.0))
                };
                let mut job = LayoutJob::default();
                job.append(before, 0.0, fmt(font(12.0)));
                job.append("rc-relay ui", 0.0, mono_fmt);
                job.append(after, 0.0, fmt(font(12.0)));
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.left() + 48.0, top + 32.0 + 5.0), g, c.text2);
            });
            if !adding && set_add_row(ui, tr("添加中转服务器", "Add Private Relay"), 16.0, first, None).clicked() {
                self.adding_relay = true;
            }
        });
        if self.scroll_to_settings == Some(SettingsTarget::Relays) {
            self.scroll_to_settings = None;
            ui.scroll_to_rect(relay_resp.rect, Some(Align::Center));
        }
    }

}
