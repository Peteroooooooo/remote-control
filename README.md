<p align="right"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/hero-light.svg" />
    <img src="docs/images/hero-light.svg" width="560" alt="Remote Control — The fastest remote desktop you've ever used." />
  </picture>
  <p>
    <img src="docs/images/badge-windows.svg" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/macOS-13%2B-6e6e73?style=flat&labelColor=2d333b&logo=apple&logoColor=white" alt="macOS 13+" />
    <img src="docs/images/badge-linux.svg" alt="Linux X11 / Wayland" />
    <img src="https://img.shields.io/badge/Android-10%2B-3DDC84?style=flat&labelColor=2d333b&logo=android&logoColor=3DDC84" alt="Android 10+" />
    <img src="https://img.shields.io/badge/iOS-16%2B-6e6e73?style=flat&labelColor=2d333b&logo=apple&logoColor=white" alt="iOS 16+" />
    <img src="docs/images/badge-harmonyos.svg" alt="HarmonyOS NEXT 5.0+" />
  </p>
  <p><strong>开源、免账号的跨平台远程桌面、终端与 AI Agent 控制工具</strong></p>
  <p>基于 Rust & iroh · Windows / macOS / Linux 三端互控 · 4K / 144 fps / 4:4:4 · 多标签会话与多屏副窗<br />双向文件传输 · 虚拟屏 / 隐私屏 / Xbox 手柄 / 虚拟键鼠 · 插件或内置 EasyTier & 自建中转</p>
  <p>
    <a href="https://github.com/Peteroooooooo/remote-control/releases/latest"><strong>下载最新版 (GitHub)</strong></a> ·
    <a href="https://cnb.cool/peteroooooooo/remote-control/-/releases"><strong>国内镜像 (CNB)</strong></a>
  </p>
  <p>
    <a href="https://peteroooooooo.github.io/remote-control/?lang=zh"><strong>在线预览 →</strong></a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/lobby-devices-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/lobby-devices-light.png" />
    <img src="docs/images/lobby-devices.png" width="800" alt="Remote Control 大厅界面" />
  </picture>
</div>

> [!IMPORTANT]
> **更新须知**：大版本迭代**不保证向后兼容**。升级时请将**所有桌面端、移动端及自建中转（`rc-relay`）同时更新到最新版本**，新旧混用可能导致连不上或断连。

---

## 核心特性

- **高刷画质与 HiFi 音频**：Windows / macOS / Linux 三端互控，最高 4K 144 fps、4:4:4 色彩，支持 HiFi 无损（PCM24）音频。
- **多标签与多屏体验**：多标签管理多台设备、单屏拆出为独立副窗，支持虚拟屏、隐私遮屏与远程解锁。
- **手机 / 平板导播台**：Android / iOS / HarmonyOS NEXT 控三端电脑，支持触控板、直触、外接键鼠、虚拟键鼠与画中画（[Android](docs/guides/android.md) · [iOS](docs/guides/ios.md)）。
- **手柄与游戏支持**：支持 Xbox 360 手柄与震动回传，涵盖实体手柄直通及安卓 / 鸿蒙屏幕虚拟手柄。
- **双向文件与剪贴板**：全 6 端端到端直传文件，支持断点续传、离线队列、按设备剪贴板同步与锁屏自动中断。
- **AI Agent 与命令行**：一键装 Skill 接入 Claude Code / Codex，支持远程终端、传文件，以及直接看屏操控桌面软件。
- **弱网抗抖与灵活穿透**：直连优先，配合 EasyTier 异地组网与自建 `rc-relay` 中转，QUIC + BBRv3 + 动态 FEC 稳住弱网画面。

---

## 与同类工具对比

| 维度                  | Remote Control                                                                  | RustDesk                         | Sunshine / Apollo + Moonlight        | UU 远程                                       |
| --------------------- | ------------------------------------------------------------------------------- | -------------------------------- | ------------------------------------ | --------------------------------------------- |
| **平台**        | Win / macOS / Linux 互控；Android / iOS / HarmonyOS NEXT（仅主控）              | 全平台（含网页版）               | 全平台（Apollo 服务端仅 Win）        | 全平台                                        |
| **账号与收费**  | 免账号 · 开源免费                                                              | 免账号 · 开源（Pro 服务端收费） | 免账号 · 开源免费                   | 需登录 · 闭源（高画质需 VIP）                |
| **连接方式**    | 直连优先 · 插件/内置 EasyTier · 可自建中转                                    | 直连优先 · 公共中转或自建       | 局域网 / 自组网（无中转）            | 官方多线中转，开箱即用                        |
| **画质与声音**  | 4K 144 fps · 4:4:4 · Opus / PCM24 系统音频（无 HDR / 麦克风）                 | 120 fps · 4:4:4 · 支持 AV1     | 120+ fps · 4:4:4 · AV1 与真 HDR    | 免费 30 fps（含麦克风）；VIP 4K 144 fps / HDR |
| **多屏与隐私**  | 三端多标签/多屏副窗；Win / macOS 虚拟屏；三端隐私屏（Linux 为背光）             | 虚拟屏 + 隐私屏 + 多屏切换       | Apollo 自动建虚拟屏（支持 HDR）      | 免费防窥屏；VIP 虚拟屏与副屏                  |
| **手机操控**    | 导播台 + 触控板/直触；安卓/鸿蒙虚拟手柄与键鼠；iOS 画中画、Pencil 与实体手柄    | 全屏 + 触控板/直触               | 全屏；Artemis 支持触控板/直触        | 全屏 + 游戏键位（VIP 云键位）                 |
| **手柄**        | Xbox 360 + 震动（Win 被控；Win/macOS/Android/iOS 实体直通 + 安卓/鸿蒙虚拟手柄） | 不支持                           | 原生多手柄（含 PS 陀螺仪）+ 虚拟手柄 | 免费实体与虚拟手柄                            |
| **AI / 命令行** | 原生 CLI（终端 / 文件 / 三端桌面 GUI 操控），可接 Claude Code / Codex           | 无官方 CLI（社区第三方 MCP）     | 无                                   | 内置 `uuyc-cli`（设备与终端）               |

> 注：基于 2026 年 12 月公开信息整理，有出入欢迎提 PR 或 Issue 纠偏。

**什么情况下更建议选别的工具？**

- 需要 **手机被控 / 网页版** 或上架商店套件 → 选 **RustDesk**。
- 主要 **串流 3A 游戏**（真 HDR、AV1、PS 陀螺仪）→ 选 **Sunshine / Apollo + Moonlight / Artemis**。
- 想要 **官方商业中转**、网游云键位、强反作弊网游兼容或麦克风回传 → 选 **UU 远程**。

---

## 平台能力与目前局限

### 桌面端（主控 + 被控）

| 能力                       | Windows                                     | macOS                                 | Linux Desktop                                            |
| -------------------------- | ------------------------------------------- | ------------------------------------- | -------------------------------------------------------- |
| **最低系统**         | Win10+                                      | macOS 13+（`shot` 14+）             | Ubuntu 24.04（X11+Wayland）；legacy glibc 2.28（仅 X11） |
| **编码（被控）**     | H.264 / HEVC / 4:4:4（QSV / MF / OpenH264） | H.264 / HEVC / 4:4:4（Apple Silicon） | H.264 / HEVC                                             |
| **多标签 / 拆窗**    | 支持                                        | 支持                                  | 支持                                                     |
| **虚拟屏（最多 4）** | 支持（SudoVDA）                             | 支持（原生虚拟屏）                    | 不支持                                                   |
| **隐私屏**           | 覆盖层 / 物理熄屏                           | 独立遮屏覆盖                          | 仅背光（`/sys/class/backlight`）                       |
| **锁屏解锁**         | 支持                                        | 仅已登录锁屏（带限流）                | helper 或进程内 PAM 回退                                 |
| **手柄**             | ViGEm（4 槽）+ 主控转发                     | 仅主控转发                            | 不支持                                                   |
| **AI 图形操控**      | UIA3（`--bg` / `--vdisplay`）           | AX（`shot` 14+，无 `--bg`）       | AT-SPI2 + Wayland/X11（无 `--bg` / `--vdisplay`）    |
| **EasyTier**         | 按需插件                                    | 按需插件                              | 按需插件                                                 |
| **应用内更新**       | 支持                                        | 支持（可写目录）                      | 禁用（走包管理）                                         |

> **Linux 无头版（Headless）**：glibc 2.28+，仅被控 / CLI（终端与文件传输），不含图形界面、虚拟屏、隐私屏、AI 图形操控、EasyTier 与应用内更新。

### 移动端（仅主控）

| 能力                                 | Android                        | iOS / iPadOS                   | HarmonyOS NEXT                             |
| ------------------------------------ | ------------------------------ | ------------------------------ | ------------------------------------------ |
| **最低系统**                   | Android 10+（API 29，arm64）   | iOS 16+（arm64）               | HarmonyOS 5.0+（API 12，target 23，arm64） |
| **虚拟屏 / 隐私屏 / 锁屏解锁** | 均支持（可请求 / 切换 / 发起） | 均支持（可请求 / 切换 / 发起） | 均支持（可请求 / 切换 / 发起）             |
| **手柄**                       | 实体 + 虚拟                    | 仅实体（最多 4）               | 实体 + 虚拟                                |
| **EasyTier**                   | 按需插件（SHA-256 校验）       | 内置                           | 内置                                       |
| **应用内更新**                 | 支持                           | 不支持（IPA / AltStore）       | 不支持（未签名 HAP）                       |

- **通用边界**：暂不支持 Windows ARM64、网页版、AV1 / VP9 编码、真 HDR、麦克风回传、USB / 打印机转发、多人同控与远程开机；采用用户态输入，部分强反作弊网游可能拦截。
- **macOS 差异**：不支持被控端虚拟手柄、FileVault 开机前与注销界面、物理屏远程 DPI 缩放、触摸注入与批量部署；`shot` 需 macOS 14+，Process Tap 静音采集需 macOS 14.2+（13+ 回退 ScreenCaptureKit）。
- **Linux 差异**：桌面端需系统 FFmpeg 与图形库；无虚拟屏、物理熄屏与手柄转发（背光隐私屏不支持无背光外接显示器）；Wayland 仅单屏、纯文本剪贴板，输入仅限 GNOME / KDE。
- **移动端差异**：iOS 暂无虚拟手柄与虚拟键鼠，切后台约 30 秒挂起，不支持 4:4:4 色彩模式；HarmonyOS NEXT 暂不支持游戏鼠标指针锁定、文件夹选择器、系统分享接收及被动剪贴板同步（支持显式粘贴控件）。

---

## 网络能力与自建中转

| 网络环境                        | 连接方式                                                                           |
| ------------------------------- | ---------------------------------------------------------------------------------- |
| 同一局域网 / Wi-Fi              | 局域网直连（1~5 ms；发现端口 `47821/UDP`，节点监听 `47820/UDP`）               |
| 家用宽带 / IPv6 或公网 IP       | 直连 / 自动打洞                                                                    |
| 公司、校园网等复杂网络          | **启用 EasyTier**（桌面/Android 插件，iOS/鸿蒙内置；Linux 无头版需手动组网） |
| 仍不通、封死 UDP 或追求最稳线路 | **自建 `rc-relay` 中转**（`7843/UDP` 快速通道，被封自动切 TCP）          |

> [!TIP]
> **跨网连不上？按顺序来：直接连 → 开 EasyTier → 自建中转**
>
> - **公共节点边界**：公共 n0 中继仅作发现与兜底，**绝不承载文件传输**（文件传输在 7 秒直连升级宽限后仍未直连或走自建中转时会拒绝或中断）。EasyTier 内置公共节点**只负责发现设备**，不能承载桌面画面或音频；若插件显示“已发现节点，0 个直连”，远控可能以 `no direct path (code 8)` 断开。
> - **EasyTier 进阶配置**：各端填同一房间名和密码（或扫 `rcet1:` 二维码，限长 512 字符）。直连失败时可填入**自建 EasyTier 中继**，并支持安全模式、32 字节 Base64 `#pubkey=` 公钥固定（需配合安全模式使用）及 IPv6 开关。
> - **最低延迟 / 全端通用**：自建 `rc-relay` 中转（见[第 5 节](#5-部署自建中转无法直连时必需)），多中继支持按延迟自动择优、故障切换及独立同步 worker（慢节点不再拖死健康中继）。

- **弱网与跨境优化**：QUIC + BBRv3 拥塞控制，优先保障控制与音频，动态 Reed-Solomon FEC 抗丢包。
- **网络诊断**：**「设置 → 网络诊断」** 或 `remote-control doctor`（桌面端与移动端均支持），可检测 IPv6、防火墙、中转连通性与 Fake-IP 异常；桌面端额外检测 HTTP `Date` 时钟偏移（≥10 分钟）与分流出口异常。

---

## 快速上手

所有安装包均发布于 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 与 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases)。

### 1. 远程桌面（Windows / macOS / Linux）

- **Windows**：下载 `remote-control.exe` 双击即用；控管理员窗口、UAC、`Ctrl+Alt+Del` 或锁屏需装后台服务（[第 3 节](#3-后台服务与常驻)）。
- **macOS（13+）**：下载 `remote-control-macos-arm64.zip` 或 `remote-control-macos-x86_64.zip`，拖入「应用程序」；CI 支持固定自签名证书以在升级后保留 TCC 权限，权限与键位说明见 [macOS 指南](docs/guides/macos.md)。
- **Linux（amd64 / arm64）**：提供 `remote-control-desktop_<ver>_<arch>.deb`（Ubuntu 24.04，X11 + Wayland）、`remote-control-desktop_<ver>_<arch>-legacy.deb`（Debian 11/12 & Ubuntu 20.04+，X11）与 `remote-control-headless_<ver>_<arch>.tar.gz`（纯终端与传文件），详见 [Linux 打包与选型](apps/remote-control/src/linux/PACKAGING.md)。

局域网自动发现，点「控制」即连；跨网复制连接码（或扫码），主控 `Ctrl+V` / `⌘V` 粘贴。常用设备点「记住」并设为「我的设备」即可免确认直连；大厅支持多标签会话开关与新窗口打开，工具栏提供单屏拖出/停靠、虚拟屏、缩放、拉窗与隐私屏。

### 2. 手机 / 平板控制电脑（Android / iOS / HarmonyOS NEXT）

三端均可控 **Windows / macOS / Linux**（连 Mac 自动切换 Mac 键位）并双向传文件与文本：

- **Android（10+，arm64）**：安装 `remote-control.apk`，支持导播台、离线扫码、触控板/直触、软键盘避让缩放、胶囊侧边挖孔避让、外接键鼠/游戏鼠标、虚拟手柄与虚拟键鼠（预设、自定义布局、轮盘、连发、陀螺仪、分享码），详见 [Android 指南](docs/guides/android.md)。
- **iOS / iPadOS（16+）**：自签安装 `remote-control-ios-unsigned.ipa`，或在 AltStore / SideStore 添加官方源一键拉取重签（`https://github.com/Peteroooooooo/remote-control/releases/latest/download/altstore-source.json` / [CNB 源](https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/altstore-source.json)）；支持导播台、Liquid Glass（iOS 26+）、画中画、Apple Pencil、原生多点触控、实体手柄直通与快捷指令，详见 [iOS 指南](docs/guides/ios.md)。
- **HarmonyOS NEXT（5.0+ / API 12+，target 23，arm64）**：通过 DevEco Studio 或 HDC 自签安装 `remote-control-harmonyos-v<ver>-unsigned.hap`，支持导播台、多点触控、原生玻璃效果、外接键鼠、虚拟手柄、虚拟键鼠与内置 EasyTier。

> [!TIP]
> **Android 外接键鼠 & 游戏鼠标**：3D 游戏视角与菜单默认**自动切换**；视角转不动时在控制中心点 **「游戏鼠标」** 或按 `Ctrl+Alt+Shift+G` 接管；短按 `Esc` 传给电脑，**长按 `Esc` 1 秒**强制释放指针。

<p align="center">
  <img src="docs/images/android-hub.png" width="760" alt="Android 电脑导播台" />
</p>

<p align="center">
  <img src="docs/images/android-gamepad.png" width="376" alt="Android 屏幕虚拟手柄" />
   
  <img src="docs/images/android-kbm.png" width="376" alt="Android 虚拟键鼠" />
  <br />
  <sub>左：屏幕虚拟手柄（Xbox 360，支持震动与自定义布局） · 右：虚拟键鼠（FPS / MMO 预设、轮盘、连发、陀螺仪与分享码）</sub>
</p>

### 3. 后台服务与常驻

- **Windows**：**「设置 → 后台服务 → 安装」**（管理员），支持开机自启、关窗常驻与管理员窗口 / 锁屏 / UAC 控制（锁屏仅限「我的设备」），配置在 `%APPDATA%\remote-control`。
- **macOS**：开启 **「登录后自动上线」**（或 `remote-control set boot on`）写入 LaunchAgent 菜单栏常驻，关闭大厅窗口时自动隐藏 Dock 图标，数据在 `~/Library/Application Support/remote-control`；已登录锁屏支持远程解锁（需辅助功能、「我的设备」），不支持 FileVault 开机前与注销界面。
- **Linux**：桌面端支持 XDG Autostart、托盘与 `remote-control host` / `systemd --user`；锁屏解锁内置同 UID 的进程内 PAM 回退，也可运行 `remote-control install-unlock-helper` 安装 root systemd helper；无头服务器使用 `headless` 包。

### 4. AI Agent 与 CLI

主控端 **「设置 → AI 集成 → 配置 AI Skills → 安装」**，Claude Code / Codex 即可跨电脑干活：

- **直接操控桌面软件（Win / macOS / Linux 桌面被控）**：远程看屏、读控件树并直接**点击、打字、滚轮、切窗口**（Windows 服务支持锁屏/无屏；macOS 需已解锁桌面，`shot` 需 macOS 14+，无 `--bg`；Linux 基于 AT-SPI2 + Wayland/X11，无 `--bg` 与 `--vdisplay`）。
- **远程命令行与传文件（全桌面与 Linux 无头版）**：开远程终端、跑命令、双向传文件/文件夹。

安全机制：「我的设备」免确认，其他设备首次弹窗确认后 10 分钟空闲免重复（锁屏或断开失效）；默认普通权限并记日志，`--admin` 仅限 Windows 服务 +「我的设备」（可 `remote-control set ai-admin off` 禁用）。

```powershell
# 1. 直接操控桌面界面（Win / macOS / Linux 桌面被控）
remote-control shot laptop                              # 截屏看画面
remote-control windows laptop --filter 记事本 --wait 5   # 查找窗口
remote-control ui tree laptop --hwnd 12345              # 读取控件树，配合 click / type 操作

# 2. 远程命令行与传文件（全桌面与 Linux 无头版）
remote-control devices                                  # 查看在线设备
remote-control shell laptop                             # 进入远程终端
remote-control exec laptop "git status"                 # 远程跑命令
remote-control cp .\src laptop:Desktop --exclude target # 传文件或文件夹（对调即下载）
```

<details>
<summary>查看全部 CLI 命令</summary>

| 命令                                                              | 作用                                                                                                                                                      |
| ----------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `remote-control` / `lobby`                                    | 打开大厅窗口（仅桌面端）                                                                                                                                  |
| `devices`                                                       | 列出设备及在线状态（Win / macOS 支持 `--key` / `--scan` / `--json`）                                                                                |
| `view <设备>`                                                   | 直接打开指定设备的远程桌面窗口（仅桌面端）                                                                                                                |
| `code`                                                          | 生成一次性连接码 `rc1…`（Win / macOS，`--json`）；主控 `--batch` 生成批量码（`--ttl` / `--max-devices` / `--revoke`）                        |
| `shell <设备>`                                                  | 远程交互式终端（Win PowerShell / macOS zsh / Linux 登录 shell）                                                                                           |
| `exec <设备> "<命令>"`                                          | 远程执行命令（`--cwd` / `--shell` / `--stdin` / `-f` / `--timeout 120` / `--detach` / `--max-output` / `--json`；`--admin` 仅 Win）     |
| `cp <源> <目标>`                                                | 传文件/文件夹（`--exclude` / `--max-size`；`--admin` 仅 Win，远程侧 `设备:路径`）                                                                 |
| `windows <设备>`                                                | 列出远程窗口（`--filter` / `--wait` / `--json`）                                                                                                    |
| `shot <设备> [输出路径]`                                        | 远程截屏（默认 JPEG，`--hwnd` / `--monitor` / `--region` / `--max-width` / `--quality` / `--format`；`--vdisplay` 非 Linux）                |
| `ui <子命令> <设备>`                                            | 远程操控界面（`tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`；`--bg` 仅 Win，`--vdisplay` 非 Linux） |
| `vdisplay [--key] <子命令>`                                     | 管理本机虚拟屏（Win / macOS：`status` / `add` / `list` / `close`；驱动 `install` / `uninstall` 仅 Win）                                       |
| `deploy --config <文件>`                                        | 按 `deploy.toml` 初始化配置并安装服务（仅 Win，支持 `--key` / `--no-service`）                                                                      |
| `set [--key] <设置> <值> …`                                    | 修改本机设置（Win / macOS），见[第 6 节](#6-命令行配置与批量部署批量部署仅-windows-被控端)                                                                 |
| `install-service` / `uninstall-service` / `restart-service` | 安装 / 卸载 / 重启后台服务（仅 Win，管理员；`install-service` 支持 `--allow`）                                                                        |
| `service-status`                                                | 查看后台服务状态（仅 Win）                                                                                                                                |
| `install-unlock-helper` / `uninstall-unlock-helper`           | 安装 / 卸载锁屏解锁助手（仅 Linux 桌面端，`pkexec` / root）                                                                                             |
| `doctor`                                                        | 网络诊断（仅桌面端，Linux 无头版不含）                                                                                                                    |
| `update`                                                        | 检查并安装更新（`--check` / `-y`，Win 与可写 macOS `.app` 自动替换）                                                                                |
| `id [--key]` / `host`                                         | 显示设备 ID / 无窗口后台在线                                                                                                                              |

> 注：Windows 需写 `remote-control.exe` 完整路径；Linux 不含 `code`、`vdisplay`、`set`、`deploy` 与 Windows 服务子命令（`devices` 无参数、`update` 仅提示走包管理）；Linux 无头版另不含 `lobby`、`view`、`doctor` 与 `install/uninstall-unlock-helper`，但仍可作为主控调用 `windows` / `shot` / `ui` 操控远程桌面。

</details>

### 5. 部署自建中转（无法直连时必需）

```yaml
services:
  rc-relay:
    image: ghcr.io/peteroooooooo/rc-relay:latest
    container_name: rc-relay
    restart: unless-stopped
    network_mode: host
    volumes:
      - rc-relay:/var/lib/rc-relay

volumes:
  rc-relay:
```

1. 放行 `7843/TCP`、`7843/UDP`（中转与 UDP 快速通道）和 `7842/UDP`（NAT 打洞）。
2. 从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui`（支持 `--demo` 预览与 `n` / `c` / `r` / `d` / `u` 快捷键）复制中转码 `rcr1…`，填进各端 **「设置 → 自建中转」**。
3. 家宽 / 树莓派部署见 [家宽自建中转说明](docs/guides/home-relay.md)，自定义域名与证书见 [apps/rc-relay/README.md](apps/rc-relay/README.md)。

   <img src="docs/images/relay-tui.png" alt="自建中转 TUI" />

### 6. 命令行配置与批量部署（批量部署仅 Windows 被控端）

面向多台 Windows 被控电脑的**零确认批量装机、远程改配置/换中转与一键批量升级**，完整指南见 [批量部署与远程运维](docs/guides/remote-deploy.md)（基础 `set` 及 `set boot` 同样适用于 macOS）。

- **图形界面**：主控运行 `remote-control set fleet on` 开启「远程运维与批量部署」，导出 `deploy.toml`（或复制 PowerShell 命令）发给目标电脑执行即可自动装服务并加入列表，双端免确认。
- **命令行部署**：

```powershell
# 主控端：生成批量码 rcb1…（默认 24 小时 / 50 台，范围 1–720 h / 1–5000 台，随时 --revoke 作废）
remote-control code --batch

# 被控端：配置并安装后台服务（纯局域网可省略 relay rcr1…）
remote-control set relay rcr1… public off host-only on allow <主控批量码>
remote-control install-service
```

> 批量加入为**单向授权**（被控不能反控主控）；制作系统母盘时请勿打包 `%APPDATA%\remote-control\device.key`。

<details>
<summary>查看 <code>set</code> 参数速查与 <code>.bat</code> 模板</summary>

| 设置                            | 值                                | 说明                                                                           |
| ------------------------------- | --------------------------------- | ------------------------------------------------------------------------------ |
| `relay`                       | `rcr1…`                        | 加入自建中转（可重复填写，自动择优）                                           |
| `allow`                       | `rcb1…` / `rc1…` / 64 位 ID | 推荐 `rcb1…` 批量码（同网跨网自动加入）；设备 ID 仅开本机免确认             |
| `revoke`                      | 64 位 ID 或 `rc1…`             | 撤销主控权限并立即断开                                                         |
| `public` / `lan`            | `on` / `off`                  | 公网辅助连接 / 局域网发现                                                      |
| `name`                        | 名称（`""` 用计算机名）         | 设备名称                                                                       |
| `language`                    | `auto` / `zh` / `en`        | 界面语言                                                                       |
| `boot` / `lock` / `awake` | `on` / `off`                  | 开机自启（macOS 同步 LaunchAgent）/ 锁屏控制 / 插电防休眠（后两项需 Win 服务） |
| `host-only`                   | `on` / `off`                  | 仅被控模式（隐藏主控入口）                                                     |
| `fleet`                       | `on` / `off`                  | 显示 / 隐藏批量部署与远程配置入口                                              |
| `ai-admin`                    | `on` / `off`                  | 允许 AI / CLI `--admin` 提权（默认开启，需 Win 服务）                        |

将 `部署.bat` 与 `remote-control.exe` 放在同一文件夹，右键「以管理员身份运行」：

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on allow <主控批量码>
"%~dp0remote-control.exe" install-service
pause
```

</details>

---

## 更新与许可

- **应用内自动更新（GitHub + CNB 双源）**：Windows、Android、macOS 支持 **「设置 → 检查更新」** 或 `remote-control update`（macOS 非 App Translocation 且可写时就地替换，否则手动覆盖）。
- **手动升级**：Linux 覆盖安装 `.deb` 或替换 `.tar.gz`；iOS 重签 `.ipa` 或用 AltStore / SideStore 源一键更新；HarmonyOS NEXT 重签 `.hap`。
- AGPL-3.0 许可证，见 [LICENSE](LICENSE)。社区交流：[QQ 群](https://qm.qq.com/q/lFZXQWzKuW) · [Telegram 群](https://t.me/+ajbWIp_ct8kwNzc0) · [LINUX DO 讨论帖](https://linux.do/t/topic/3382510)。

## 代码签名政策（Code signing policy）

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. (本程序不会向任何其他网络系统传输信息，除非由用户或安装/操作者明确发起连接、中转或检查更新。)
