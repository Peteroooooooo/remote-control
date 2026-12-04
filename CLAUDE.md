# Remote Control 项目速查

## Workspace 结构

- `apps/remote-control`：Windows 主控 / 被控单 exe（大厅、远程桌面、音频、终端、后台服务、CLI）
- `apps/rc-relay`：自建私有中转服务器（Docker 镜像 + TUI 管理）
- `apps/rc-android`：Android 主控端（Kotlin + Jetpack Compose + Gradle）
- `crates/rc-android`：Android Rust JNI 引擎（供 `librc_android.so` 加载）
- `crates/rc-proto`：协议消息、局域网发现、重排与多路径选路
- `crates/rc-ident`：设备密钥、连接码（`rc1…`）与中转码（`rcr1…`）编解码
- `crates/rc-stream`：视频流分片、FEC 纠错、速率控制与发包调度
- `vendor/iroh` / `vendor/iroh-relay`：带补丁的 P2P 传输与中转依赖（见各自 `PATCHES.md`）

## 按模块定位关键文件

- **多路径 / 多中转选路**：`crates/rc-proto/src/select.rs`
- **节点、大厅与连接准入**：`apps/remote-control/src/node.rs`
- **Windows 被控会话与键鼠注入**：`apps/remote-control/src/host.rs`、`apps/remote-control/src/inject.rs`
- **中转策略与 UDP 快速通道**：`apps/rc-relay/src/policy.rs`、`vendor/iroh-relay/src/udp_relay.rs`
- **Android 触控手势与全屏界面**：`apps/rc-android/app/src/main/java/com/rc/android/ui/TouchGestureLogic.kt`、`apps/rc-android/app/src/main/java/com/rc/android/ui/FullscreenScreen.kt`
- **Android 前台保活服务**：`apps/rc-android/app/src/main/java/com/rc/android/state/SessionService.kt`
- **Android Rust JNI 引擎与会话**：`crates/rc-android/src/engine.rs`、`crates/rc-android/src/session.rs`

## 构建与测试命令

**默认原则**：日常开发、改代码验证与本地真机调试**一律走最轻快的调试构建**（`cargo check` / `debug` / `assembleDebug`）。`release` 与 `android-dist` 开启了 `lto = "fat"` + `codegen-units = 1`，编译极慢，**仅在用户明确要求打包发布、发版或测试最终包体/极限性能时使用**。

### 日常调试（默认）

```bash
# Windows：快速类型检查 / 单元测试 / 调试构建（在 tools/remote-control 目录下）
cargo check -p remote-control
cargo test -p rc-ident -p rc-proto -p rc-stream -p remote-control
cargo build -p remote-control

# Android：Rust 调试动态库（不加 --release / --profile）+ 调试 APK（跳过 R8 混淆）
cargo ndk -t arm64-v8a -P 29 -o apps/rc-android/app/src/main/jniLibs build -p rc-android
gradle --no-daemon -p apps/rc-android :app:testDebugUnitTest
gradle --no-daemon -p apps/rc-android :app:assembleDebug
```

### 发布构建（仅发版时使用）

```bash
# Windows 发布构建
cargo build --release -p remote-control

# Android 发布动态库与 APK（发布时务必设置 RC_BUILD_VERSION）
cargo ndk -t arm64-v8a -P 29 -o apps/rc-android/app/src/main/jniLibs build --profile android-dist -p rc-android
RC_BUILD_VERSION=0.5.5 gradle --no-daemon -p apps/rc-android :app:assembleRelease
```
