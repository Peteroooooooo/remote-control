# Remote Control 项目速查

## Workspace 结构

- **全平台通用底座（`crates/`）**
  - `crates/rc-ident`：设备密钥、连接码（`rc1…`）与中转码（`rcr1…`）编解码
  - `crates/rc-proto`：纯协议消息、剪贴板协议与乱序重排（零 iroh/tokio/opus 依赖，由 `crates/rc-proto/tests/crate_dag.rs` 守卫）
  - `crates/rc-stream`：视频流分片、FEC 纠错、速率控制与发包调度
  - `crates/rc-audio`：跨平台 Opus 编解码与音频冗余处理
  - `crates/rc-net`：iroh QUIC 建连、多路径/多中转选路、拥塞控制与局域网发现
  - `crates/rc-node`：节点公共层（`peer_book` 通讯录、`policy` 准入策略、`doctor` 网络诊断探针）
  - `crates/rc-viewer`：主控端通用会话核心（控制指令、视频/音频接收、剪贴板同步、`session` 生命周期）
- **移动端公共引擎与薄桥接**
  - `crates/rc-mobile`：Android / iOS 共用移动引擎（`engine.rs`、`store.rs`、`doctor.rs`、`net_util.rs`）
  - `crates/rc-android`：薄 JNI 桥接层（`src/lib.rs` → `librc_android.so`），委托给 `rc-mobile`
  - `crates/rc-ios`：薄 C ABI 桥接层（`src/lib.rs` → `librc_ios.a`），独立于 `rc-android`，委托给 `rc-mobile`
- **各端应用与服务端（`apps/`）**
  - `apps/remote-control`：Windows / macOS 主控 + 被控桌面端（大厅、远程桌面、音频、终端、后台服务、CLI；macOS 平台实现在 `src/mac/`，打包脚本 `macos/make-app.sh`）
  - `apps/rc-relay`：自建私有中转服务器（Docker 镜像 + TUI 管理）
  - `apps/rc-android`：Android 主控端（Kotlin + Jetpack Compose + Gradle）
  - `apps/rc-ios`：iOS / iPadOS 主控端（Swift / Xcode，桥接校验 `scripts/check-bridge.py`）
- `vendor/iroh` / `vendor/iroh-relay`：带补丁的 P2P 传输与中转依赖（见各自 `PATCHES.md`）

## 按模块定位关键文件

- **多路径 / 多中转选路与建连**：`crates/rc-net/src/select.rs`、`crates/rc-net/src/net.rs`
- **节点、通讯录与网络诊断**：`crates/rc-node/src/`、`apps/remote-control/src/node/`
- **桌面端主控会话与窗口/工具栏**：`crates/rc-viewer/src/session.rs`、`apps/remote-control/src/view/`、`apps/remote-control/src/window/`、`apps/remote-control/src/toolbar/`
- **桌面端被控会话与平台适配**：`apps/remote-control/src/host.rs`、`apps/remote-control/src/inject.rs`、`apps/remote-control/src/vdisplay/`、`apps/remote-control/src/privacy/`、`apps/remote-control/src/mac/`
- **中转策略与 UDP 快速通道**：`apps/rc-relay/src/policy.rs`、`vendor/iroh-relay/src/udp_relay.rs`
- **Android 触控手势与全屏界面**：`apps/rc-android/app/src/main/java/com/rc/android/ui/TouchGestureLogic.kt`、`apps/rc-android/app/src/main/java/com/rc/android/ui/FullscreenScreen.kt`（及同目录拆分模块）
- **Android 前台保活服务**：`apps/rc-android/app/src/main/java/com/rc/android/state/SessionService.kt`
- **移动端引擎与桥接入口**：`crates/rc-mobile/src/engine.rs`、`crates/rc-android/src/lib.rs`、`crates/rc-ios/src/lib.rs`

## rcY 扩展

具体用法与分平台测试见 [rcY 开发指南](docs/RCY_MOD_GUIDE.md)。下表中桌面路径均相对 `apps/remote-control/src/`。

| 功能 | 入口 |
| --- | --- |
| 配置、场景和托盘 | `rcy.rs`、`rcy/manager.rs`、`rcy/scenes.rs`、`node/request.rs`、`lobby/ui/rcy_panel.rs`、`lobby/tray.rs`、`mac/lobby_tray.rs` |
| KVM 和 WSL | `node/hosting.rs`、`term/kvm/{mod,daemon,network,windows,mac}.rs`、`term/wsl.rs`、`term/client.rs`、`term_proc.rs` |
| 文件与剪贴板 | `files/{browser,sync,sync_config,sync_index}.rs`、`clipsync.rs`、`clipboard.rs`、`mac/clipboard.rs` |
| 隐私与显示 | `privacy/mod.rs`、`vdisplay/manager.rs`、`quality.rs`、`view/control.rs`，共用状态在 `crates/rc-viewer/src/display_memory.rs` |
| 扩展协议 | `term/protocol.rs` 和 `crates/rc-proto/src/extensions.rs` 定义通道与 READY。旧端需要兼容处理 |
| 更新与发布 | `release.rs`、`update.rs`、`.github/workflows/{rcy-ci,release,rc-relay-docker}.yml` |

日常排查用 `remote-control kvm detect`、`remote-control kvm status`、`remote-control rcy-config --help`、`remote-control wsl-tunnel --help` 和 `remote-control sync --help`。`remote-control wsl-ssh-config laptop` 生成 SSH 配置。`rcy.json`、`rcy-sync.json` 和同步索引跟随当前设备密钥目录。调试时让测试配置使用单独的目录。

## 构建与测试命令

**默认原则**：日常开发、改代码验证与本地真机调试**一律走最轻快的调试构建**（`cargo check` / `debug` / `assembleDebug`）。`release` 与 `android-dist` 开启了 `lto = "fat"` + `codegen-units = 1`，编译极慢，**仅在用户明确要求打包发布、发版或测试最终包体/极限性能时使用**。

### 日常调试（默认）

```bash
# 在仓库根目录运行
cargo test --locked -p rc-ident -p rc-proto -p rc-stream
cargo test --locked -p rc-mobile -p rc-viewer --lib
cargo test --locked -p remote-control --no-default-features

# Windows 或 macOS 的桌面调试构建
cargo check --locked -p remote-control --tests
cargo build --locked -p remote-control

# Android：Rust 调试动态库（不加 --release / --profile）+ 调试 APK（跳过 R8 混淆）
cargo ndk -t arm64-v8a -P 29 -o apps/rc-android/app/src/main/jniLibs build --locked -p rc-android
gradle --no-daemon -p apps/rc-android :app:testDebugUnitTest
gradle --no-daemon -p apps/rc-android :app:assembleDebug
```

### 发布构建（仅发版时使用）

```bash
# Windows 发布构建
cargo build --release -p remote-control

# Android 发布动态库与 APK（发布时务必设置 RC_BUILD_VERSION）
cargo ndk -t arm64-v8a -P 29 -o apps/rc-android/app/src/main/jniLibs build --profile android-dist -p rc-android
RC_BUILD_VERSION=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.packages[] | select(.name == "rc-android") | .version') \
  gradle --no-daemon -p apps/rc-android :app:assembleRelease
```
