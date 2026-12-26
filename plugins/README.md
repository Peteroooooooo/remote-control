# 桌面插件

在 Windows 或 macOS 上，从主界面侧栏选择「插件」，展开卡片并保存设置。托盘和设备菜单共用同一份配置与权限检查。

| 插件 | 源仓库 | 使用方式 |
| --- | --- | --- |
| [键鼠共享 KVM](kvm) | [rcY-kvm-plugin](https://github.com/YChen0317/rcY-kvm-plugin) | 两端启用，在控制端选择已配对电脑、屏幕边缘与受信任网络。按 F12 返回本机。 |
| [远程 SSH](ssh) | [rcy-ssh-plugin](https://github.com/YChen0317/rcy-ssh-plugin) | 在 Windows 被控端启用 WSL SSH，仅为可信设备开启「连入免确认」。在控制端复制 OpenSSH 配置或启动本地隧道。 |
| [远程文件与同步](files) | [rcY-files-plugin](https://github.com/YChen0317/rcY-files-plugin) | 在设备菜单打开独立文件窗口。接收目录与接收开关一同保存。同步可能覆盖同名文件。 |

## 源码与版本

这些是内置插件，使用上游插件页的折叠卡片和状态样式。插件的 `src/lib.rs` 以本地 Cargo 包编译，`host/` 中的界面、会话和系统适配代码通过模块路径与宿主联编。配对、锁屏策略、通道分派和配置写入由宿主统一管理。此版本随主程序更新插件，不在运行时下载或加载外部代码。

每个插件在独立的 Git 仓库中维护。主仓库保存 [lock.json](lock.json) 指定的提交及其源树快照，普通构建和发布无须访问独立仓库。请在源仓库创建 `fix/<scope>-<description>` 或 `feat/<scope>-<description>` 分支并测试、提交变更。例如，在主仓库根目录克隆 KVM 插件并创建修复分支。

```sh
git clone https://github.com/YChen0317/rcY-kvm-plugin.git ../rcy-kvm-plugin
git -C ../rcy-kvm-plugin switch -c fix/kvm-monitor-layout
cargo test --manifest-path ../rcy-kvm-plugin/Cargo.toml
```

完成源仓库提交后，在主仓库创建集成分支并导入指定提交。工具要求本地仓库包含旧提交，拒绝覆盖未提交的快照修改。导入会暂存差异与锁文件，供提交前审阅。可以依次导入不同插件。再次更新同一插件前，请先提交该插件的变更。

```sh
git switch -c feat/update-kvm-plugin
python3 tools/plugins.py update kvm ../rcy-kvm-plugin HEAD
git diff --cached --stat
python3 tools/plugins.py check
cargo test -p rcy-kvm-plugin -p rcy-ssh-plugin -p rcy-files-plugin
cargo test --locked -p remote-control --no-default-features
```

更新依赖或插件版本时一并审阅并提交 Cargo.lock。在 Windows 和 macOS 执行 [.github/workflows/rcy-ci.yml](../.github/workflows/rcy-ci.yml) 中的桌面回归测试。独立包测试不能覆盖平台输入、WSL、图形窗口和宿主权限。完整双机验收步骤见[使用指南](../docs/RCY_MOD_GUIDE.md)。
