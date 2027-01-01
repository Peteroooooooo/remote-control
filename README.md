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
    <a href="https://cnb.cool/peteroooooooo/remote-control/-/releases"><strong>国内镜像 (CNB)</strong></a> ·
    <a href="https://peteroooooooo.github.io/remote-control/?lang=zh"><strong>在线预览 →</strong></a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/lobby-devices-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/lobby-devices-light.png" />
    <img src="docs/images/lobby-devices.png" width="800" alt="Remote Control 大厅界面" />
  </picture>
</div>

> [!IMPORTANT]
> **更新须知**：大版本**不保证向后兼容**，请将**桌面端、移动端及 `rc-relay`** 同步升级，避免混用断连。

---

## 核心特性

- **高刷画质与 HiFi 音频**：Win / macOS / Linux 互控，4K 144 fps、4:4:4 与 HiFi 无损（PCM24）。
- **多标签与多屏体验**：多标签管理多台设备、单屏拆出为独立副窗，支持虚拟屏、隐私遮屏与远程解锁。
- **手机 / 平板导播台**：[Android](docs/guides/android.md) / [iOS](docs/guides/ios.md) / 鸿蒙控三端电脑，支持触控板、直触、外接/虚拟键鼠与画中画。
- **手柄与游戏支持**：支持 Xbox 360 手柄与震动回传，涵盖实体手柄直通及安卓 / 鸿蒙屏幕虚拟手柄。
- **双向文件与剪贴板**：全 6 端端到端直传文件，支持断点续传、离线队列、按设备剪贴板同步与锁屏自动中断。
- **AI Agent 与命令行**：一键装 Skill 接 Claude Code / Codex，远程终端、传文件，直接看屏操控桌面软件。
- **弱网抗抖与灵活穿透**：直连优先，支持 EasyTier 组网与自建 `rc-relay`，QUIC + BBRv3 + 动态 FEC 抗弱网。

---

## 多种网络环境性能实测（全场景帧率领跑）

> **全 5 阶段有效帧率稳居第一，弱网与跨境高延迟一骑绝尘**：在 10% 突发丢包与 150 ms 跨境场景下依然保持 **39.5–42.9 fps** 流畅输出，有效帧率达到 **Parsec 的 2.0×–2.1×**、**RustDesk 的 1.8×–5.2×**。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/bench-light.svg" />
    <img src="docs/images/bench-light.svg" width="840" alt="多种网络环境有效内容帧率实测对比" />
  </picture>
</p>

<details>
<summary>查看完整实测数据（含画面冻结占比、断网恢复耗时与复现参数 · 2026-12-30）</summary>

表格数据格式为 **有效内容帧率 (fps) / 画面冻结占比**（每阶段 30 s，独立录屏光学逐帧解码）：

| 测试场景（网络条件） | Remote Control | Parsec | RustDesk | Sunshine + Moonlight |
| --- | :---: | :---: | :---: | :---: |
| **LAN 基线**（0% 丢包 · 不限速） | **57.2** / 0.0% | 56.8 / 0.0% | 29.5 / 0.0% | 54.4 / 0.0% |
| **轻度弱网**（8M · 5% 丢包 · 30ms） | **44.8** / 4.3% | 28.5 / 30.7% | 27.4 / **1.5%** | 9.1 / 81.7% |
| **重度弱网**（6M · 10% 突发 · 40ms） | **39.5** / 10.9% | 19.7 / 58.4% | 21.6 / **10.5%** | 0.3 / 99.3% |
| **跨境高延迟**（6M · 5% 丢包 · 150ms） | **42.9** / **9.7%** | 20.0 / 50.3% | 8.2 / 61.8% | 0.1 / 99.9% |
| **2s 硬断网恢复**（12M · 30ms · 全断 2s） | **43.5** / 11.6% | 36.9 / 15.8% | 22.1 / **8.1%** | 0.2 / 99.4% |
| **断网恢复耗时**（断网结束至首帧恢复） | 1.65 s | 1.12 s | **1.07 s** | 未恢复 |

- **测试说明**：统一设 20 Mbps 上限用于检验带宽骤降时的自适应拥塞控制能力。**Moonlight** 为局域网定码率游戏串流设计、无动态 ABR，带宽低于设定码率时会出现持续冻结（手动调低码率可缓解）；**RustDesk** 已配置 `H.265` 与 `custom-fps=60`，实测 LAN 上限约 30 fps，但低延迟弱网冻结率与断网恢复表现优秀。本表衡量流畅度与抗卡顿，未计入 VMAF/SSIM 画质评分。
- **测试拓扑**：被控端（Windows，运行 WinDivert 弱网注入）→ 独立物理主控端（Windows，Intel Arc QSV 60 fps 零拷贝录屏，全片 `ff_drop ≤ 3` 帧）。
- **光学解码**：母片为 30 秒 1080p60 GPU 渲染动态画面，底边嵌入 19-cell Gray-code 帧号条与同步信标；4 款软件总光学解码率均 ≥ 95.0%。
- **弱网参数**（固定随机种子 `seed=20261230`，每阶段 30 s）：
  - `Stage 0`：无损局域网基线
  - `Stage 1`：8 Mbps，5% 随机丢包，30 ms 延迟，120 ms 队列
  - `Stage 2`：6 Mbps，10% 突发丢包（`burst=2`），40 ms 延迟，150 ms 队列
  - `Stage 3`：6 Mbps，5% 随机丢包，150 ms 延迟，180 ms 队列
  - `Stage 4`：10 s（12M / 30ms / 0%）→ 2 s 100% 断网 → 18 s（12M / 30ms / 2%）
- **开源复现**：完整测试框架、WinDivert 弱网引擎、光学解码脚本与原始实测数据见 [remote-desktop-arena](https://github.com/Peteroooooooo/remote-desktop-arena)。

</details>

---

## 与同类工具对比

| 维度                 | Remote Control                           | RustDesk                        | Sunshine / Apollo + Moonlight       | Parsec                                  | UU 远程                                       |
| -------------------- | ---------------------------------------- | ------------------------------- | ----------------------------------- | --------------------------------------- | --------------------------------------------- |
| **平台**       | 桌面三端互控；移动三端主控               | 桌面 + 安卓互控；iOS / 网页主控 | 桌面被控（Apollo 仅 Win）；全端主控 | Win / Mac 互控；Linux / 安卓 / 网页主控 | Win / Mac 互控（Linux 内测）；移动 / 网页主控 |
| **账号与收费** | 免账号 · 开源免费                       | 免账号 · 开源（Pro 收费）      | 免账号 · 开源免费                  | 需登录 · 闭源（Warp 收费）             | 需登录 · 闭源（VIP 收费）                    |
| **连接方式**   | 直连 · EasyTier · 自建中转             | 直连 · 公共 / 自建中转         | 局域网 / 自组网                     | P2P 直连（中转仅企业版）                | 官方商业中转                                  |
| **画质与声音** | 4K 144 fps · 4:4:4 · HiFi              | 4K 120 fps · 4:4:4 · AV1      | 4K 120+ fps · 4:4:4 · AV1 / HDR   | 4K 高刷（Warp 含 4:4:4）                | 免费 1080p 30 fps · VIP 4K 144 / HDR         |
| **多屏与隐私** | 多标签副窗 · 虚拟屏 · 隐私屏           | 多屏 · 虚拟屏 · 隐私屏        | Apollo 虚拟屏（含 HDR）             | 多屏 / 虚拟屏 / 隐私屏需 Warp           | 防窥屏免费 · 虚拟屏需 VIP                    |
| **手机操控**   | 导播台 · 触控板/直触 · 虚拟键鼠/陀螺仪 | 全屏 · 触控板/直触             | 全屏（Artemis 含触控板）            | 仅安卓基础触控                          | 全屏 · 游戏键位（VIP 云键位）                |
| **手柄**       | 实体直通 + 虚拟手柄（带震动）            | 不支持                          | 多手柄（含 PS 陀螺仪）+ 虚拟        | 多手柄 + 多人联机                       | 实体 + 虚拟手柄                               |
| **AI / CLI**   | 原生 CLI + 桌面 GUI 操控                 | 无官方（社区 MCP）              | 无                                  | 无                                      | `uuyc-cli`（设备 / 终端）                   |

> 注：基于 2026 年 12 月公开信息整理，有出入欢迎提 PR 或 Issue 纠偏。

**什么情况下更建议选别的工具？**

- 需要 **手机被控 / 网页版** 或上架商店套件 → 选 **RustDesk**。
- 主要 **串流 3A 游戏**（真 HDR、AV1、PS 陀螺仪）→ 选 **Sunshine / Apollo + Moonlight / Artemis**。
- 需要 **多人同控 / 好友本地联机**、数位板压感透传或网页端接入 → 选 **Parsec**。
- 想要 **官方商业中转**、网游云键位、强反作弊网游兼容或麦克风回传 → 选 **UU 远程**。

---

## 网络能力与自建中转

| 网络环境                  | 连接方式                                                          |
| ------------------------- | ----------------------------------------------------------------- |
| 同一局域网 / Wi-Fi        | 局域网直连（1~5 ms；端口 `47820`/`47821 UDP`）                |
| 家用宽带 / IPv6 / 公网 IP | 直连 / 自动打洞                                                   |
| 公司、校园网等复杂网络    | **启用 EasyTier**（桌面/安卓插件，iOS/鸿蒙内置）            |
| 封死 UDP 或追求最稳线路   | **自建 `rc-relay` 中转**（`7843/UDP` 优先，自动切 TCP） |

> [!TIP]
> **跨网连不上？按顺序来：直接连 → 开 EasyTier → 自建中转**
>
> - **公共节点边界**：公共中继仅作发现与兜底，**不承载文件**；EasyTier 公共节点仅发现，不转发画面。
> - **EasyTier 用法**：各端填同房间名和密码（或扫码），连不上可填**自建 EasyTier 中继**（支持安全模式）。
> - **自建 `rc-relay`**：全端通用、延迟最低（见[第 5 节](#5-部署自建中转无法直连时必需)），多中继自动按延迟择优与故障切换。

- **网络诊断**：**「设置 → 网络诊断」**或 `remote-control doctor`，排查 IPv6、防火墙、中转与代理。

---

## 快速上手

所有安装包均发布于 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 与 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases)。

### 1. 远程桌面（Windows / macOS / Linux）

- **Windows**：下载 `remote-control.exe` 双击即用；控 UAC / 锁屏需装后台服务（见[第 3 节](#3-后台服务与常驻)）。
- **macOS（13+）**：下载对应架构 `.zip` 拖入「应用程序」，权限与键位见 [macOS 指南](docs/guides/macos.md)。
- **Linux（amd64 / arm64）**：桌面端装 `.deb`，共享的是已登录的桌面，不是开机登录界面；纯命令行服务器用 `headless` 包，详见 [Linux 选型](apps/remote-control/src/linux/PACKAGING.md)。

局域网自动发现点「控制」即连；跨网复制连接码或扫码，设为「我的设备」后可免确认直连。

### 2. 手机 / 平板控制电脑（Android / iOS / HarmonyOS NEXT）

- **Android（10+）**：安装 `remote-control.apk`，支持游戏鼠标、虚拟手柄与键鼠，详见 [Android 指南](docs/guides/android.md)。
- **iOS / iPadOS（16+）**：自签 `.ipa`，或在 AltStore 添加 [GitHub 源](https://github.com/Peteroooooooo/remote-control/releases/latest/download/altstore-source.json) / [CNB 源](https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/altstore-source.json)（[iOS 指南](docs/guides/ios.md)）。
- **HarmonyOS NEXT（5.0+）**：通过 DevEco Studio 或 HDC 自签安装 `.hap`，内置 EasyTier。

> [!TIP]
> **Android 游戏鼠标**：3D 视角与菜单自动切换；失灵时按 `Ctrl+Alt+Shift+G` 接管，**长按 `Esc` 1 秒**释放指针。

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

- **Windows**：**「设置 → 后台服务 → 安装」**（管理员），支持开机自启、锁屏与 UAC 控制。
- **macOS**：开启**「登录后自动上线」**（LaunchAgent 常驻菜单栏），支持已登录锁屏远程解锁。
- **Linux**：在「设置 → 后台运行」开启「登录后自动上线」，再按需开启「登录后自动锁屏」。如果系统已配置自动登录，登录完成到锁定生效之间，本机桌面仍可访问。

### 4. AI Agent 与 CLI

主控端 **「设置 → AI 集成 → 配置 AI Skills → 安装」**，即可让 Claude Code / Codex 控桌面或跑命令：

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
| `set [--key] <设置> <值> …`                                    | 修改本机设置（Win / macOS），见[第 6 节](#6-命令行配置与批量部署)                                                                                          |
| `install-service` / `uninstall-service` / `restart-service` | 安装 / 卸载 / 重启后台服务（仅 Win，管理员；`install-service` 支持 `--allow`）                                                                        |
| `service-status`                                                | 查看后台服务状态（仅 Win）                                                                                                                                |
| `install-unlock-helper` / `uninstall-unlock-helper`           | 安装 / 卸载锁屏解锁助手（仅 Linux 桌面端，`pkexec` / root）                                                                                             |
| `doctor`                                                        | 网络诊断（仅桌面端，Linux 无头版不含）                                                                                                                    |
| `update`                                                        | 检查并安装更新（`--check` / `-y`，Win 与可写 macOS `.app` 自动替换）                                                                                |
| `id [--key]` / `host`                                         | 显示设备 ID / 无窗口后台在线                                                                                                                              |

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

1. 放行 `7843/TCP`、`7843/UDP`（中转与快速通道）和 `7842/UDP`（NAT 打洞）。
2. 从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui` 复制 `rcr1…` 填进**「设置 → 自建中转」**。
3. 家宽 / 树莓派见 [家宽自建中转说明](docs/guides/home-relay.md)，自定义域名见 [apps/rc-relay/README.md](apps/rc-relay/README.md)。

   <img src="docs/images/relay-tui.png" alt="自建中转 TUI" />

### 6. 命令行配置与批量部署

支持 **Win / macOS / Linux** 批量装机、远程改配置、换中转与升级，完整命令见 [批量部署指南](docs/guides/remote-deploy.md)。

- **图形界面**：**「设置 → 高级 · 批量部署与运维」**内选目标系统（Win / macOS / Linux 桌面或无头）并勾选权限。
- **一键装机**：复制生成的 PowerShell / 终端命令到目标机执行即入组（Win 另支持导出 `deploy.toml`）。
- **命令行**（Windows 示例，全平台详细命令见上方指南）：

```powershell
# 主控端：生成批量码 rcb1…（默认 24 小时 / 50 台，范围 1–720 h / 1–5000 台，随时 --revoke 作废）
remote-control code --batch

# 被控端：配置并安装后台服务（纯局域网可省略 relay rcr1…）
remote-control set relay rcr1… public off host-only on allow <主控批量码>
remote-control install-service
```

> 批量加入为**单向授权**；制作系统母盘时请勿打包 `%APPDATA%\remote-control\device.key`。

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
| `boot` / `lock` / `awake` | `on` / `off`                  | 随 Windows 服务启动或在 macOS / Linux 桌面登录后启动；允许锁屏连接（Windows 需服务，macOS / Linux 仅限已登录桌面）；插电防休眠（Windows / macOS） |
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

- **自动更新（GitHub + CNB）**：Win / macOS / Android 支持应用内更新或 `remote-control update`。
- **手动升级**：Linux 覆盖 `.deb` / `.tar.gz`；iOS 走 AltStore 或重签 `.ipa`；鸿蒙重签 `.hap`。
- AGPL-3.0 许可证，见 [LICENSE](LICENSE)。社区交流：[QQ 群](https://qm.qq.com/q/lFZXQWzKuW) · [Telegram 群](https://t.me/+ajbWIp_ct8kwNzc0) · [LINUX DO 讨论帖](https://linux.do/t/topic/3382510)。
- **反馈与贡献**：欢迎通过 [Issue](https://github.com/Peteroooooooo/remote-control/issues) 反馈场景、Bug 或想法；由于架构迭代快，暂不建议直接提代码 PR，详见 [CONTRIBUTING.md](.github/CONTRIBUTING.md)。

## 代码签名政策（Code signing policy）

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. (本程序不会向任何其他网络系统传输信息，除非由用户或安装/操作者明确发起连接、中转或检查更新。)
