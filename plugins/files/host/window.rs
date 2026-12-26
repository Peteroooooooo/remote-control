//! Standalone remote files window. The lobby and viewer never own this
//! window's event loop, picker, directory listing or transfer jobs.
use super::super::browser_bridge::Bridge;
use super::*;
use crate::{
    files::browser::{Action, Listing, Progress, Request, Response, child, natural_cmp},
    term::protocol,
};
use anyhow::{Result, bail};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::Ordering::Relaxed,
        mpsc::{Receiver, TryRecvError},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::oneshot;

type Picker = Receiver<Result<Vec<PathBuf>>>;
struct Job {
    result: Receiver<Result<Response>>,
    progress: Arc<Progress>,
    // Closing the window wakes the worker and closes its stream.
    cancel: oneshot::Sender<()>,
    description: &'static str,
}

#[derive(Copy, Clone, PartialEq)]
enum Column {
    Name,
    Size,
    Modified,
}

fn age(modified: i64) -> String {
    if modified <= 0 {
        return "–".into();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let secs = now.saturating_sub(modified as u64);
    match secs {
        0..60 => tr("刚刚", "Now").into(),
        60..3600 => format!("{} {}", secs / 60, tr("分钟前", "min ago")),
        3600..86400 => format!("{} {}", secs / 3600, tr("小时前", "h ago")),
        _ => format!("{} {}", secs / 86400, tr("天前", "days ago")),
    }
}

struct Browser {
    bridge: Bridge,
    closed: bool,
    peer: EndpointId,
    title: String,
    key: PathBuf,
    dir: String,
    address: String,
    folder: Option<String>,
    sort: Column,
    reverse: bool,
    listing: Option<Listing>,
    selected: std::collections::BTreeSet<String>,
    filter: String,
    search: String,
    confirm: Option<Request>,
    message: String,
    failed: bool,
    retry: Option<Action>,
    job: Option<Job>,
    picker: Option<Picker>,
}

impl Browser {
    fn new(bridge: Bridge, peer: EndpointId, name: &str, key: &Path) -> Self {
        Self {
            bridge,
            closed: false,
            peer,
            title: format!("{} · {name} ({})", tr("远端目录", "Remote files"), peer.fmt_short()),
            key: key.to_owned(),
            dir: "~".into(),
            address: "~".into(),
            folder: None,
            sort: Column::Name,
            reverse: false,
            listing: None,
            selected: Default::default(),
            filter: String::new(),
            search: String::new(),
            confirm: None,
            message: String::new(),
            failed: false,
            retry: None,
            job: None,
            picker: None,
        }
    }

    fn sort(&mut self) {
        if let Some(list) = &mut self.listing {
            list.entries.sort_unstable_by(|a, b| {
                let order = match self.sort {
                    Column::Name => std::cmp::Ordering::Equal,
                    Column::Size => a.size.cmp(&b.size),
                    Column::Modified => a.modified.cmp(&b.modified),
                }
                .then_with(|| natural_cmp(&a.name, &b.name));
                b.directory
                    .cmp(&a.directory)
                    .then(if self.reverse { order.reverse() } else { order })
            });
        }
    }

    fn start(&mut self, ctx: egui::Context, action: Action) {
        self.confirm = None;
        self.failed = false;
        // Never replay a write or transfer after an ambiguous network failure.
        self.retry = match &action {
            Action::List(path) => Some(Action::List(path.clone())),
            Action::Page(after, filter) => Some(Action::Page(after.clone(), filter.clone())),
            _ => None,
        };
        self.folder = None;
        let extended = self.listing.as_ref().is_some_and(|l| l.extended);
        let (tx, result) = std::sync::mpsc::channel();
        let (cancel, cancelled) = oneshot::channel();
        let (peer, dir, key) = (self.peer, self.dir.clone(), self.key.clone());
        let progress = Arc::new(Progress::default());
        let updates = progress.clone();
        let description = match &action {
            Action::List(_) | Action::Page(..) => tr("正在读取远端目录…", "Loading remote folder…"),
            Action::Download(_) => tr("正在下载…", "Downloading…"),
            Action::Upload(_) => tr("正在上传…", "Uploading…"),
            Action::Change(_) => tr("正在应用更改…", "Applying changes…"),
        };
        let mut access = self.bridge.clone();
        let proxy = access.clone();
        let started = std::thread::Builder::new()
            .name("browser-transfer".into())
            .spawn(move || {
                let run = || -> Result<Response> {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(async {
                            tokio::select! {
                                biased;
                                _ = cancelled => bail!("window closed"),
                                _ = access.revoked() => bail!("access revoked"),
                                response = async {
                                    let proxy = proxy.proxy().await?;
                                    action.run(&proxy, peer, dir, key, extended, updates).await
                                } => response,
                            }
                        })
                };
                if tx.send(run()).is_ok() {
                    ctx.request_repaint();
                }
            });
        match started {
            Ok(_) => {
                self.job = Some(Job {
                    result,
                    progress,
                    cancel,
                    description,
                });
                self.message.clear();
            }
            Err(e) => {
                self.failed = true;
                self.message = e.to_string();
            }
        }
    }

    fn update(&mut self) -> Option<Action> {
        if let Some(job) = &self.job {
            match job.result.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(_) => {
                    self.failed = true;
                    self.message = tr("任务中断", "Task interrupted").into();
                }
                Ok(Err(e)) => {
                    self.failed = true;
                    self.message = format!("{e:#}");
                }
                Ok(Ok(Response::Message(text))) => self.message = text,
                Ok(Ok(Response::List(dir, list))) => {
                    self.address.clone_from(&dir);
                    self.filter.clear();
                    self.search.clear();
                    self.dir = dir;
                    self.selected.clear();
                    self.listing = Some(list);
                    self.sort();
                }
                Ok(Ok(Response::Page(page, search))) => {
                    if let Some(filter) = search {
                        self.selected.clear();
                        self.search = filter;
                        self.listing = Some(page);
                        self.sort();
                    } else if let Some(list) = &mut self.listing {
                        list.entries.extend(page.entries);
                        list.next = page.next;
                        list.truncated = page.truncated;
                        self.sort();
                    }
                }
                Ok(Ok(Response::Uploaded(message, list))) => {
                    self.message = message;
                    match list {
                        Ok(list) => {
                            self.listing = Some(list);
                            self.search.clear();
                            self.filter.clear();
                            self.selected.clear();
                            self.sort();
                        }
                        Err(e) => {
                            self.failed = true;
                            self.retry = Some(Action::List(self.dir.clone()));
                            self.message = format!("{} · {e:#} · {}", tr("刷新失败", "Refresh failed"), self.message);
                        }
                    }
                }
            }
            self.job = None;
            if !self.failed {
                self.retry = None;
            }
        }
        if let Some(picker) = &self.picker {
            let result = picker.try_recv();
            if matches!(result, Err(TryRecvError::Empty)) {
                return None;
            }
            self.picker = None;
            match result {
                Ok(Ok(paths)) if !paths.is_empty() => return Some(Action::Upload(paths)),
                Ok(Err(e)) => {
                    self.failed = true;
                    self.message = e.to_string();
                    self.retry = None;
                }
                _ => {}
            }
        }
        None
    }
}

pub(crate) fn run_browser(key: PathBuf, peer: EndpointId, name: String) -> Result<()> {
    i18n::init_from_key(&key);
    theme::init_from_key(&key);
    let repaint = Arc::new(std::sync::OnceLock::<egui::Context>::new());
    let window = repaint.clone();
    let bridge = Bridge::start(move || {
        if let Some(ctx) = window.get() {
            ctx.request_repaint();
        }
    })?;
    host::run(
        host::Config {
            title: tr("远端目录 · Remote Control", "Remote files · Remote Control"),
            inner_size: [930., 660.],
            min_inner_size: [720., 520.],
            hidden: false,
        },
        move |ctx, _| {
            setup(ctx);
            let _ = repaint.set(ctx.clone());
            let mut browser = Browser::new(bridge, peer, &name, &key);
            browser.start(ctx.clone(), Action::List("~".into()));
            browser
        },
    )
}

impl host::LobbyApp for Browser {
    #[cfg(target_os = "macos")]
    const IS_LOBBY: bool = false;

    fn clear_color(&self) -> [f32; 4] {
        window_color()
    }
    fn bg_ambient(&self) -> host::BgAmbient {
        window_background(|| false)
    }
    fn on_focus_lost(&mut self) {}

    fn exit_requested(&self) -> bool {
        self.closed || self.bridge.closed()
    }

    fn on_close(&mut self, _ctx: &egui::Context) {
        self.closed = true;
    }

    fn on_exit(&mut self) {
        // The host has already hidden the window. Give a cancelled transfer a
        // bounded chance to drop its unpublished .rcpart file before exit.
        if let Some(job) = self.job.take() {
            let _ = job.cancel.send(());
            let _ = job.result.recv_timeout(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        if self.exit_requested() {
            return;
        }
        let mut action = self.update();
        egui::Panel::top("chrome-title")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(host::CAPTION_H)
            .frame(Frame::NONE)
            .show(ui, chrome_titlebar);
        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin::symmetric(20, 12)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 8.);
                ui.add(egui::Label::new(RichText::new(&self.title).font(bold(20.)).color(pal().text)).truncate())
                    .on_hover_text(&self.title);
                // Status and cancellation never live inside disabled or
                // scrollable content, even at the minimum window size.
                self.status(ui, &mut action);
                let busy = self.job.is_some() || self.picker.is_some() || action.is_some();
                if self.listing.is_none() {
                    return;
                }
                ui.add_enabled_ui(!busy, |ui| {
                    let bottom = ui.max_rect().bottom();
                    egui::ScrollArea::vertical()
                        .id_salt("file-actions")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.navigate(ui, &mut action);
                            self.actions(ui, &mut action);
                            Frame::new()
                                .fill(pal().card)
                                .stroke(Stroke::new(1., pal().stroke))
                                .corner_radius(14)
                                .inner_margin(12)
                                .show(ui, |ui| {
                                    self.rows(ui, bottom, &mut action);
                                });
                        });
                    if !busy && self.picker.is_none() {
                        let paths = card_files::take_drop(ui, ui.min_rect());
                        if !paths.is_empty() {
                            action = Some(Action::Upload(paths));
                        }
                    }
                });
            });
        if let Some(action) = action {
            self.start(ui.ctx().clone(), action);
        }
    }
}

impl Browser {
    fn status(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if let Some(job) = &self.job {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            let mut cancel = escape;
            banner(ui, Tint::Blue, Lead::Spin, job.description, |ui| {
                if self.listing.is_none() {
                    self.closed |= Btn::new(tr("关闭", "Close")).show(ui).clicked();
                }
                cancel |= Btn::new(tr("取消", "Cancel")).show(ui).clicked();
                let total = job.progress.total.load(Relaxed);
                let done = job.progress.bytes.load(Relaxed);
                if total > 0 {
                    ui.add(
                        egui::ProgressBar::new((done as f32 / total as f32).min(1.0))
                            .desired_width(230.)
                            .text(format!(
                                "{} / {}",
                                protocol::size_text(done),
                                protocol::size_text(total)
                            )),
                    );
                } else if done > 0 {
                    ui.label(protocol::size_text(done));
                }
            });
            if cancel {
                // Dropping the private result receiver also excludes late
                // completions from the next request.
                self.job = None;
                self.message = if self.retry.is_some() {
                    tr("已取消读取目录", "Folder request cancelled")
                } else {
                    tr(
                        "已取消，已完成的操作会保留",
                        "Cancelled. Completed operations are kept.",
                    )
                }
                .into();
            }
        } else if self.picker.is_some() {
            ui.weak(tr("正在选择上传项目…", "Selecting items to upload…"));
        } else if !self.message.is_empty() {
            let mut dismiss = false;
            let tint = if self.failed { Tint::Red } else { Tint::Blue };
            let icon = if self.failed { ic::WARN } else { ic::INFO };
            // Do not let an untrusted peer error or a large batch of paths
            // push the retry control or the directory offscreen.
            let mut chars = self.message.chars();
            let mut summary = chars.by_ref().take(160).collect::<String>().replace(['\n', '\r'], " ");
            let truncated = chars.next().is_some();
            if truncated {
                summary.push('…');
            }
            banner(ui, tint, Lead::Icon(icon), &summary, |ui| {
                if self.retry.is_some() && Btn::new(tr("重试", "Retry")).look(Look::Primary).show(ui).clicked() {
                    *action = self.retry.take();
                }
                if self.listing.is_none() {
                    self.closed |= escape || Btn::new(tr("关闭", "Close")).show(ui).clicked();
                } else {
                    dismiss = Btn::new(tr("知道了", "Dismiss")).show(ui).clicked();
                }
                if truncated && icon_button(ui, ic::COPY, 28., 15., tr("复制详情", "Copy details"), false).clicked()
                {
                    ui.ctx().copy_text(self.message.clone());
                }
            });
            if dismiss {
                self.message.clear();
                self.retry = None;
            }
        } else {
            ui.weak(tr(
                "拖入文件或文件夹上传，双击打开目录，按住 Ctrl 或 ⌘ 多选",
                "Drop files to upload, double-click folders to open, Ctrl/⌘-click to select multiple items.",
            ));
        }
    }

    fn navigate(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let Some(list) = &self.listing else { return };
        ui.horizontal_wrapped(|ui| {
            for (dir, label) in [
                ("~", tr("主目录", "Home")),
                ("~/Desktop", tr("桌面", "Desktop")),
                ("~/Downloads", tr("下载", "Downloads")),
                ("~/Documents", tr("文档", "Documents")),
            ] {
                if set_chip(ui, label, self.dir == dir).clicked() {
                    *action = Some(Action::List(dir.into()));
                }
            }
            for root in &list.drives {
                if set_chip(ui, &root.replace('/', "\\"), self.dir == *root).clicked() {
                    *action = Some(Action::List(root.clone()));
                }
            }
        });
        ui.horizontal(|ui| {
            let parent = self.dir.trim_end_matches('/').rsplit_once('/').map(|(p, _)| {
                if p.ends_with(':') {
                    format!("{p}/")
                } else {
                    p.to_owned()
                }
            });
            if Btn::new(tr("上级", "Up")).enabled(parent.is_some()).show(ui).clicked()
                && let Some(path) = parent
            {
                *action = Some(Action::List(path));
            }
            if Btn::new(tr("刷新", "Refresh")).icon(ic::REFRESH).show(ui).clicked() {
                *action = Some(Action::List(self.dir.clone()));
            }
            let width = (ui.available_width() - 72.).max(90.);
            let address = set_field(
                ui,
                TextEdit::singleline(&mut self.address),
                vec2(width, 32.),
                10,
                font(13.),
                true,
            );
            if Btn::new(tr("转到", "Go")).look(Look::Primary).show(ui).clicked()
                || address.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                *action = Some(Action::List(self.address.clone()));
            }
        });
        egui::ScrollArea::horizontal().id_salt("breadcrumbs").show(ui, |ui| {
            ui.horizontal(|ui| {
                let mut path = String::new();
                for part in self.dir.trim_end_matches('/').split('/') {
                    if !path.is_empty() {
                        ui.weak("/");
                        path.push('/');
                    }
                    path.push_str(part);
                    if ui.link(part).clicked() {
                        *action = Some(Action::List(if part.ends_with(':') {
                            format!("{path}/")
                        } else {
                            path.clone()
                        }));
                    }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            let filter = set_field(
                ui,
                TextEdit::singleline(&mut self.filter)
                    .hint_text(tr("按名称过滤已加载的项目", "Filter loaded items by name")),
                vec2(260., 30.),
                10,
                font(13.),
                true,
            );
            if filter.changed() {
                self.selected.clear();
                self.confirm = None;
            }
            if list.extended
                && (Btn::new(tr("搜索整个目录", "Search whole folder"))
                    .height(30.)
                    .show(ui)
                    .clicked()
                    || filter.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                *action = Some(Action::Page(None, self.filter.clone()));
            }
            if !self.search.is_empty()
                && Btn::new(tr("清除搜索", "Clear search"))
                    .height(30.)
                    .show(ui)
                    .on_hover_text(&self.search)
                    .clicked()
            {
                *action = Some(Action::List(self.dir.clone()));
            }
        });
    }
    fn actions(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let Some(list) = &self.listing else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if Btn::new(tr("下载选中项", "Download selected"))
                .enabled(!self.selected.is_empty())
                .look(Look::Primary)
                .show(ui)
                .clicked()
            {
                *action = Some(Action::Download(
                    list.entries
                        .iter()
                        .filter(|e| self.selected.contains(&e.name))
                        .cloned()
                        .collect(),
                ));
            }
            for (folder, title) in [
                (false, tr("上传文件…", "Upload files…")),
                (true, tr("上传文件夹…", "Upload folder…")),
            ] {
                if Btn::new(title).show(ui).clicked() {
                    self.picker = Some(card_files::start_picker(ui, folder));
                }
            }
            if Btn::new(tr("新建文件夹", "New folder"))
                .icon(ic::PLUS)
                .show(ui)
                .clicked()
            {
                self.confirm = None;
                self.folder = Some(String::new());
            }
            if self.selected.len() == 1
                && let Some(name) = self.selected.first()
            {
                if list.extended {
                    if Btn::new(tr("重命名…", "Rename…")).icon(ic::RENAME).show(ui).clicked() {
                        self.folder = None;
                        self.confirm = Some(Request::Rename {
                            name: name.clone(),
                            to: name.clone(),
                        });
                    }
                    if Btn::new(tr("删除…", "Delete…"))
                        .icon(ic::DEL)
                        .look(Look::Danger)
                        .show(ui)
                        .clicked()
                    {
                        self.folder = None;
                        self.confirm = Some(Request::Delete(name.clone()));
                    }
                } else {
                    ui.weak(tr(
                        "对端版本不支持删除或重命名",
                        "Peer version does not support delete or rename",
                    ));
                }
            }
        });
        if let Some(request) = &mut self.confirm {
            let mut ready = false;
            let mut cancel = false;
            ui.horizontal_wrapped(|ui| {
                match request {
                    Request::Rename { name, to } => {
                        ui.label(format!("{} {name}", tr("重命名", "Rename")));
                        ui.text_edit_singleline(to);
                        ready = Btn::new(tr("确认重命名", "Confirm rename"))
                            .enabled(name != to && child(&self.dir, to).is_ok())
                            .show(ui)
                            .clicked();
                    }
                    Request::Delete(name) => {
                        ui.label(format!(
                            "{} {name}",
                            tr(
                                "永久删除此文件或空文件夹？此操作无法撤销。",
                                "Permanently delete this file or empty folder? This cannot be undone."
                            )
                        ));
                        ready = Btn::new(tr("确认永久删除", "Confirm permanent deletion"))
                            .look(Look::Danger)
                            .show(ui)
                            .clicked();
                    }
                    _ => unreachable!(),
                }
                cancel = Btn::new(tr("取消", "Cancel")).show(ui).clicked();
            });
            if ready {
                *action = self.confirm.take().map(Action::Change);
            } else if cancel {
                self.confirm = None;
            }
        }
        if let Some(name) = &mut self.folder {
            let mut close = false;
            ui.horizontal(|ui| {
                let field = ui.text_edit_singleline(name);
                let valid = child(&self.dir, name).is_ok();
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if Btn::new(tr("创建", "Create")).enabled(valid).show(ui).clicked() || (valid && enter) {
                    if list.entries.iter().any(|e| &e.name == name) {
                        self.message = tr(
                            "同名文件或文件夹已存在",
                            "A file or folder with this name already exists",
                        )
                        .into();
                        self.failed = true;
                        self.retry = None;
                        return;
                    }
                    *action = Some(Action::Change(Request::Mkdir(name.clone())));
                    close = true;
                }
                close |= Btn::new(tr("取消", "Cancel")).show(ui).clicked();
            });
            if close {
                self.folder = None;
            }
        }
    }

    fn rows(&mut self, ui: &mut egui::Ui, bottom: f32, action: &mut Option<Action>) {
        let name_width = (ui.available_width() - 292.).max(100.);
        ui.horizontal(|ui| {
            for (col, label, width) in [
                (Column::Name, tr("名称", "Name"), name_width + 22.),
                (Column::Size, tr("大小", "Size"), 110.),
                (Column::Modified, tr("修改时间", "Modified"), 120.),
            ] {
                let suffix = if col != self.sort {
                    ""
                } else if self.reverse {
                    " ↓"
                } else {
                    " ↑"
                };
                if ui
                    .add_sized(
                        [width, 24.],
                        egui::Button::selectable(self.sort == col, format!("{label}{suffix}")),
                    )
                    .clicked()
                {
                    self.reverse = if col == self.sort {
                        !self.reverse
                    } else {
                        col != Column::Name
                    };
                    self.sort = col;
                    self.sort();
                }
            }
        });
        let Some(list) = &self.listing else {
            return;
        };
        let filter = self.filter.to_lowercase();
        let rows: Vec<_> = list
            .entries
            .iter()
            .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
            .collect();
        if rows.is_empty() {
            ui.weak(if filter.is_empty() {
                tr("空目录", "Empty directory")
            } else {
                tr("没有匹配项", "No matches")
            });
        }
        let footer = if list.truncated { 48. } else { 16. };
        let height = (bottom - ui.cursor().top() - footer).max(110.);
        ui.spacing_mut().item_spacing.y = 3.;
        egui::ScrollArea::vertical()
            .id_salt((&self.peer, &self.dir, &self.search))
            .max_height(height)
            .auto_shrink([false, false])
            .show_rows(ui, 26., rows.len(), |ui, range| {
                for entry in &rows[range] {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(14., 26.), Sense::hover());
                        let (icon, color) = if entry.directory {
                            (ic::FOLDER, pal().accent_text)
                        } else {
                            (ic::FILE, pal().text2)
                        };
                        glyph(ui.painter(), rect.center(), icon, 15., color);
                        let selected = self.selected.contains(&entry.name);
                        let (rect, response) = ui.allocate_exact_size(vec2(name_width, 26.), Sense::click());
                        let response = response.on_hover_text(&entry.name);
                        if selected || response.hovered() {
                            let fill = if selected { pal().av_tint } else { pal().fill_hover };
                            ui.painter().rect_filled(rect, 6., fill);
                        }
                        let label = one_line(ui, &entry.name, font(13.), pal().text, name_width - 12.);
                        let at = pos2(rect.left() + 6., rect.center().y - label.size().y / 2.);
                        ui.painter().galley(at, label, pal().text);
                        response.widget_info(|| {
                            WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), selected, &entry.name)
                        });
                        if response.clicked() {
                            self.confirm = None;
                            let multi = ui.input(|i| i.modifiers.command);
                            if !multi {
                                self.selected.clear();
                            }
                            if multi && selected {
                                self.selected.remove(&entry.name);
                            } else {
                                self.selected.insert(entry.name.clone());
                            }
                        }
                        if entry.directory {
                            let open = ui.add_sized([110., 26.], egui::Link::new(tr("打开", "Open")));
                            if (open.clicked() || response.double_clicked())
                                && let Ok(dir) = child(&self.dir, &entry.name)
                            {
                                *action = Some(Action::List(dir));
                            }
                        } else {
                            ui.add_sized(
                                [110., 26.],
                                egui::Label::new(RichText::new(protocol::size_text(entry.size)).color(pal().text2))
                                    .truncate(),
                            );
                        }
                        ui.add_sized(
                            [120., 26.],
                            egui::Label::new(RichText::new(age(entry.modified)).color(pal().text2)).truncate(),
                        );
                    });
                }
            });
        if list.truncated {
            if let Some(cursor) = &list.next {
                if Btn::new(tr("加载更多", "Load more")).show(ui).clicked() {
                    *action = Some(Action::Page(Some(cursor.clone()), self.search.clone()));
                }
            } else {
                ui.weak(tr(
                    "旧版对端仅列出前 512 项",
                    "Older peer only lists the first 512 entries",
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::host::LobbyApp;
    use super::*;

    #[test]
    fn closing_while_waiting_for_the_lobby_cancels_the_pending_job() {
        let (bridge, requests, _guard) = Bridge::channel();
        let ctx = egui::Context::default();
        let mut browser = Browser::new(
            bridge,
            iroh::SecretKey::generate().public(),
            "peer",
            Path::new("device.key"),
        );
        browser.start(ctx.clone(), Action::List("~".into()));
        let pending = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(browser.update().is_none());
        assert!(browser.job.is_some());
        assert!(!pending.is_closed());
        browser.on_close(&ctx);
        assert!(browser.exit_requested());
        browser.on_exit();
        assert!(pending.is_closed());
        assert!(browser.job.is_none());
    }

    #[test]
    fn cancelled_mutations_do_not_offer_automatic_replay() {
        let (bridge, _requests, guard) = Bridge::channel();
        let ctx = egui::Context::default();
        let mut browser = Browser::new(
            bridge,
            iroh::SecretKey::generate().public(),
            "peer",
            Path::new("device.key"),
        );
        browser.start(ctx, Action::Change(Request::Delete("report.txt".into())));
        assert!(browser.retry.is_none());
        drop(guard);
        assert!(browser.exit_requested());
        browser.on_exit();
    }
}
