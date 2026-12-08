# macOS 版（测试中）

macOS 版和 Windows 版是**同一个 crate、同一套协议**：Windows 专用代码用 `#[cfg(windows)]` 隔开，Mac 的实现放在 `apps/remote-control/src/mac/`，以同名模块、同样的接口替换（`#[cfg_attr(target_os = "macos", path = "mac/…")]`）。所以 Mac 与 Windows、Android、iOS 互通，不需要对端做任何改动。

## 能做什么

**Mac 作主控**（控制 Windows 或另一台 Mac）

- 大厅（设备列表、连接码、二维码、设置）、菜单栏图标；关窗只是隐藏，菜单栏里可再打开或退出
- 会话窗口：VideoToolbox 硬解 H.264 / HEVC、对方声音、剪贴板同步、全屏
- 终端与 CLI：`remote-control shell / exec / cp / windows / shot …` 与 Windows 用法相同

**Mac 作被控**（被 Windows、Android、iOS 或另一台 Mac 控制）

- ScreenCaptureKit 采集屏幕 + VideoToolbox 硬件编码（H.264 / HEVC，4:2:0）
- 系统声音采集（macOS 13+），主控端可调 Mac 的音量
- 键盘、鼠标、滚轮、手写笔（按鼠标处理）、手机输入法文字（CGEvent）
- 光标形状同步、多显示器切换、窗口列表（手机的任务切换器）与窗口置前
- 剪贴板（文字、图片）；有人连接时 Mac 与显示器保持唤醒；锁屏时提示主控端
- 远程终端（登录 shell，一般是 zsh）、`exec`、`cp`，Agent 的 `windows` / `shot`
- 被控弹窗确认（`osascript` 系统对话框）与「允许列表」，规则同 Windows

### 快捷键映射

修饰键按**作用**对应，而非按键位，所以两边的常用快捷键都能用：

| PC | Mac |
| --- | --- |
| Ctrl | ⌘ Command |
| Win | ⌃ Control |
| Alt | ⌥ Option |

即在 PC 上按 Ctrl+C，到 Mac 上就是 ⌘C；在 Mac 上按 ⌘C，到 PC 上就是 Ctrl+C。同时带 ⌃ 和 ⌘ 的组合留在 Mac 本地，用于会话菜单：⌃⌘F 全屏、⌃⌘⌫ 发送 Ctrl+Alt+Del、⌃⌘W 断开。

## 系统要求

- macOS 13 Ventura 及以上（系统声音采集需要 13+），Apple Silicon 或 Intel
- 开发测试环境：macOS 27.0.1，Apple M4 Max

## 构建与打包

调试构建（日常开发默认）：

```bash
cargo build -p remote-control
apps/remote-control/macos/make-app.sh          # 生成 target/macos/Remote Control.app
open "target/macos/Remote Control.app"          # 启动大厅
```

发布构建（仅发版时）：

```bash
cargo build --release -p remote-control
RC_BUILD_VERSION=1.2.6 RC_SIGN_IDENTITY="Developer ID Application: …" \
  apps/remote-control/macos/make-app.sh target/release/remote-control
```

`make-app.sh` 会写入 `Info.plist`（`com.rc.remote-control`）、用 `assets/icon.ico` 生成图标，再做代码签名。`RC_SIGN_IDENTITY` 默认是 ad hoc 签名（`-`）。

**作主控**时可以直接运行裸二进制（`target/debug/remote-control view …`）。**作被控**时必须通过 `.app` 运行，因为 macOS 把权限授给 app 包，见下节。

## 权限（被控必需）

首次以被控身份启动（大厅或 `host`）时，会请求以下权限，日志第一行会写明缺哪些：

| 权限 | 位置 | 用途 |
| --- | --- | --- |
| 录屏与系统录音 | 系统设置 › 隐私与安全性 › 录屏与系统录音 | 采集画面和系统声音、读取窗口标题 |
| 辅助功能 | 系统设置 › 隐私与安全性 › 辅助功能 | 注入键鼠、置前 / 移动窗口 |
| 本地网络 | 首次局域网发现时系统弹窗 | 局域网发现与直连 |

授予屏幕录制后需**退出并重新打开**应用。未授权时主控端能连上，但看不到画面，并会提示「对方 Mac 未授予屏幕录制权限…」（协议里新增的 `HINT_MAC_PERMISSION = 5`，Windows、Android、iOS 主控端都会显示）。

注意事项：

- **ad hoc 签名每次构建都会变**，macOS 会把它当成新应用，之前给的权限失效。开发时要么每次重新授权（先在列表里删掉旧条目），要么用固定证书签名（`RC_SIGN_IDENTITY="Apple Development: …"`），权限就能保留。
- **通过 SSH 启动的进程拿不到屏幕录制权限**（权限会记在 sshd 头上）。远程调试时要用 `open` 启动，让 app 包成为负责进程：

  ```bash
  open -n "target/macos/Remote Control.app" --stdout /tmp/rc.out --stderr /tmp/rc.err \
    --args host --allow <主控端设备 ID>
  ```

## 数据位置

设备密钥、设备列表、设置和日志都在 `~/Library/Application Support/remote-control`。本机进程间通信（大厅 ↔ CLI ↔ 节点）用用户临时目录里的 Unix 套接字，只有本用户能访问。

## 暂不支持

- **没有系统服务**：「随电脑启动」是当前用户的 LaunchAgent，登录后在后台启动大厅。因此登录窗口、注销后都无法被控；锁屏后无法远程解锁，主控端会看到「对方电脑已锁屏」。
- 虚拟屏、隐私屏、虚拟 Xbox 手柄（被控端）不支持；Mac 主控暂不转发手柄。
- 从对端复制的**文件**不能粘贴到 Mac（Mac 上复制的文件可以粘贴到对端）。
- HEVC 4:4:4 只限 Windows 互控；Mac 被控为 4:2:0。
- Agent 的 `ui tree / invoke / set-value`（Windows UI Automation）在 Mac 上没有对应实现。
- Ctrl+Alt+Del 对 Mac 被控端没有意义。
- 自动更新：Mac 版检查的是发布附件 `latest-macos.json`（与 Windows 的 `latest.json` 分开），发版流程还没有产出它，所以目前只能手动更新。

## 测试情况

| 方向 | 结果 |
| --- | --- |
| Mac 主控 → Windows 被控（v1.2.6） | ✅ 局域网直连、VideoToolbox 硬解画面、鼠标点击、键盘 |
| Windows 主控（v1.2.6）→ Mac 被控 | ✅ 连接、显示器列表、音量同步；画面待授予屏幕录制后复测 |
| Android → Mac 被控 | 待授权后测试 |
| iOS → Mac 被控 | 待授权后测试 |
| Mac ↔ Mac | 未测 |

单元测试：`cargo test -p rc-ident -p rc-proto -p rc-stream -p remote-control` 在 macOS 上全部通过（Windows 专用测试已用 `#[cfg(windows)]` 隔开）。
