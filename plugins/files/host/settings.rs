use super::*;

pub(super) fn card() -> Card {
    Card {
        id: "files",
        version: rcy_files_plugin::VERSION,
        icon: ic::FOLDER,
        title: tr("远程文件与同步", "Remote Files & Sync"),
        description: tr(
            "浏览远端目录、拖放文件，或将文件夹单向同步到已配对的电脑",
            "Browse remote files, drag and drop, or sync folders one way.",
        ),
        active: rcy::manager::controls().sync_receive || crate::files::sync::active_sync_count() > 0,
        edit,
    }
}

fn edit(ui: &mut egui::Ui, editor: &mut Editor, backend: &Backend, snap: &Snap) -> bool {
    let key = backend.profile_key();
    let c = &mut editor.draft;
    ui.weak(tr(
        "从设备菜单打开独立文件窗口。同步不会自动删除目标文件。",
        "Open a separate file window from the device menu. Sync never propagates deletions.",
    ));
    ui.horizontal(|ui| {
        ui.label(tr("拖拽上传至", "Drop destination"));
        ui.selectable_value(&mut c.drop_target_dir, "Downloads".into(), tr("下载", "Downloads"));
        ui.selectable_value(&mut c.drop_target_dir, "Desktop".into(), tr("桌面", "Desktop"));
    });
    ui.checkbox(
        &mut c.drop_copy_remote_path,
        tr("上传成功后复制远端路径", "Copy remote path after upload"),
    );
    ui.checkbox(&mut c.sync_receive, tr("允许接收目录同步", "Receive folder sync"));
    ui.add(
        egui::TextEdit::singleline(&mut c.sync_root_dir)
            .desired_width(f32::INFINITY)
            .hint_text(tr(
                "自定义同步接收目录（绝对路径，留空使用默认值）",
                "Sync receive folder (absolute path, blank for default)",
            )),
    );
    crate::files::sync::panel(
        ui,
        key,
        || backend.scene_query(),
        |ui, peer| peer_selector(ui, snap, tr("目标设备", "Destination"), peer),
        |peer| {
            snap.devs
                .iter()
                .find(|d| d.listed && !d.phone && d.id.to_string() == peer)
                .map(|d| d.name.clone())
                .filter(|name| !name.is_empty())
        },
        |ui| card_files::start_picker(ui, true),
    );
    true
}
