# rcY · 远程 SSH

通过已配对的 Windows 主机连接 WSL SSH。被控端需启用 WSL SSH，并且只对可信控制端开启连入免确认。请为 SSH 配置密钥并验证主机指纹。

## 开发

此仓库维护 `rcy-ssh-plugin` 的独立逻辑和桌面适配代码。`src/lib.rs` 可用稳定版 Rust 独立测试。`host/` 通过 rcY 的模块路径使用宿主提供的配对、权限、平台和界面接口，需在兼容的 rcY 工作区联编。变更这些接口时，请同步更新宿主和集成测试。

在本仓库执行 `cargo test`。提交修改后，从相邻的 rcY 仓库导入指定提交，并在 Windows 或 macOS 运行集成测试。

```sh
python3 tools/plugins.py update ssh ../rcy-ssh-plugin HEAD
cargo test --locked -p remote-control --bin remote-control -- term::wsl lobby::ui::rcy_panel
```

插件版本由本仓库的 Cargo.toml 决定。请在发布时同步更新版本号，并在宿主中重新生成 Cargo.lock。

代码源自 [YChen0317/rcY](https://github.com/YChen0317/rcY) 及 [Peteroooooooo/remote-control](https://github.com/Peteroooooooo/remote-control)。按 [AGPL-3.0-only](LICENSE) 分发。
