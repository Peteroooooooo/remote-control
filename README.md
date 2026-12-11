<div align="center">
  <img src="apps/remote-control/assets/icon.svg" width="84" alt="Remote Control" />
  <h1>Remote Control</h1>
  <p><strong>简体中文</strong> · <a href="README.en.md">English</a></p>
  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Android%2010%2B%20%7C%20iOS%2016%2B%20(Beta)-475569?style=flat-square" alt="Platform" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-64748b?style=flat-square" alt="License" /></a>
  </p>
  <p><strong>单 exe、P2P 直连优先的 Windows 远程桌面、终端与 AI Agent 跨设备控制工具</strong></p>
  <p>基于 Rust & iroh · 免账号 · 144 fps / 4:4:4 · 虚拟屏 / 隐私屏 / Xbox 手柄 · 支持自建中转</p>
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
> **更新须知**：大版本迭代**不保证向后兼容**。升级时请将**所有电脑端、Android 端及自建中转（`rc-relay`）同时更新到最新版本**，新旧混用可能导致连不上或中途断连。

---

## 核心特性

- **高刷桌面与虚拟屏**：GPU 硬解最高 144 fps、4:4:4 清晰文字与无损音频；支持无屏建虚拟屏（按主机记忆自动恢复）、按屏独立调整 Windows 缩放（可选记住、断开自动还原）、多屏独立副窗、跨屏拉窗、游戏鼠标（相对移动自动切换）、文件剪贴板同步与锁屏控制。
- **隐私屏**：远控时一键熄灭被控端屏幕并锁住本地键鼠，防旁人偷看或误触，支持连上自动开启。
- **Xbox 360 手柄支持**：Windows 端实体手柄直通，Android 端支持蓝牙 / 有线手柄及可自定义布局的屏幕虚拟手柄（最多 4 槽、震动回传，被控端按需安装 ViGEmBus 驱动）。
- **Android 导播台（约 7 MB）**：多屏与窗口实时预览切换、跨屏拉窗；全屏支持触控板 / 直触双模式、可选原生多点触控、手写笔、蓝牙 / 外接鼠标（含游戏相对移动）、按屏缩放及悬浮快捷键盘与快捷键条，见 [Android 指南](docs/guides/android.md)。
- **原生 AI Agent 与 CLI**：一键装 Skill，让 Claude Code、Codex 直接跨设备跑命令、传文件、截屏并操作 Windows 桌面软件，装后台服务后锁屏或无显示器也能运行。
- **单 exe 即用、免账号**：Windows 端单个约 28 MB 可执行文件（驱动按需安装），支持深浅与自定义主题及二维码分享连接。
- **P2P 直连与自建中转**：基于 QUIC 优先直连，弱网自动抗丢包；无法直连时可自建中转服务器，支持多中转自动择优。
- **端到端加密与网络诊断**：全程端到端加密，内置「网络诊断」一键排查连通性。

---

## 与同类工具对比

| 维度                       | Remote Control                                                                     | RustDesk                                                        | Sunshine + Moonlight / Apollo                                            | UU 远程                                                                                        | ToDesk / 向日葵                                                |
| -------------------------- | ---------------------------------------------------------------------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| **平台支持**         | 仅 Win 10/11（x86_64）+ Android 10+（仅主控）；iOS 16+ 为自签测试版                | 全平台（含 Web 客户端）                                         | 全平台（Apollo 服务端仅 Windows，配套安卓端为 Artemis）                  | 全平台                                                                                         | 全平台                                                         |
| **账号、开源与收费** | 免账号 · 开源（AGPL-3.0）· 免费                                                  | 免账号 · 开源 · 基础免费（Pro 商用收费）                      | 免账号 · 开源 · 免费                                                   | 需登录 · 闭源 · 基础免费，高刷/虚拟屏等需 VIP                                                | 需注册 · 闭源 · 基础免费，高画质/外设等多需付费              |
| **连接与中转**       | P2P 优先 · 需自建 `rc-relay`（无免费公共中转）                                  | P2P 优先 · 提供免费公共中继，支持自建 `hbbs`+`hbbr`        | 局域网 / 端口转发 / 自行组网（无官方中继）                               | 厂商多线公网中继（开箱即用）                                                                   | 厂商多线公网中继（开箱即用）；向日葵另有硬件开机生态           |
| **画质与音频**       | 最高 144 fps · 4:4:4（Win 互控）· 24-bit 无损；无真 HDR / AV1 / 麦克风回传       | 最高 120 fps · 4:4:4 · 支持 AV1                               | 120+ fps · 4:4:4 · 支持 AV1 与真 HDR                                   | 免费版高清 30 fps（含麦克风）；VIP 支持 4K 144 fps / 4:4:4 / HDR                               | ToDesk 免费版 1080p 30 fps；付费版支持 4K 144 Hz / 4:4:4 / HDR |
| **虚拟屏与多屏**     | 内置虚拟屏驱动（按需安装，支持记忆恢复）+ 隐私屏 + 按屏缩放 + 独立副窗 + 跨屏拉窗  | 支持虚拟屏（IDD）+ 隐私屏 + 多屏切换                            | Apollo 自动按设备建虚拟屏（支持 HDR）；原版 Sunshine 需另配              | 免费版含基础防窥屏；VIP 支持虚拟屏 / 无线副屏 / 多屏控多屏                                     | 支持虚拟屏、隐私屏、多屏（多需付费版）                         |
| **手机操控**         | 仅 Android：导播台 + Dock + 触控板 / 直触 / 原生多点触控 + 外接游戏鼠标 + 悬浮键盘 | 传统全屏 + 触控板模式                                           | 原版 Moonlight 偏全屏；Artemis 支持触控板 / 直触 / 本地光标 / 自定义按键 | 全屏 + 游戏键位（VIP 支持 500+ 映射与外接键鼠）                                                | 全屏 + 触控板 / 蓝牙键鼠 / 游戏键位（部分需付费）              |
| **手柄支持**         | Xbox 360 虚拟手柄（最多 4 槽，实体直通 + 安卓虚拟手柄 + 震动，需 ViGEmBus）        | 不支持                                                          | 原生多手柄直通（含 DualShock 4 模拟、陀螺仪与震动）+ 虚拟手柄            | 免费版即支持实体手柄与虚拟按键（VIP 加 500+ 键鼠转触屏云映射）                                 | 支持手柄与外设映射（多为付费版）                               |
| **传输协议与网络**   | QUIC + 动态 FEC 抗丢包 + UDP/TCP 自建中转                                          | TCP / KCP / WebRTC 直连（1.5.0 起含 Web 端直连）+ 自建 TCP 中继 | 裸 UDP + 固定 FEC（偏局域网与优质线路）                                  | 私有协议 + 商业骨干网加速                                                                      | 私有协议 + 商业骨干网加速                                      |
| **AI Agent / CLI**   | 原生 CLI + 远程 GUI 操控（仅 Win 被控，含 Skill，免账号可后台运行）                | 官方无内置 AI/GUI CLI（社区有第三方 MCP）                       | 无                                                                       | 免费版内置 `uuyc-cli`（Win/Mac 设备管理、远控、持久终端；无远程 GUI 操控，需登录运行客户端） | 无官方 CLI（ToDesk 有 GUI 远程终端）                           |

> 注：以上对比基于 2026 年 12 月各项目公开文档与版本信息，各产品迭代较快，如有出入欢迎提 PR 或 Issue 纠偏。

**什么情况下更建议选别的工具？**

- 需要 **macOS / Linux / iOS 被控或全平台无缝覆盖** → 选 **RustDesk** 或商业远控。
- 核心需求是 **3A 游戏串流（真 HDR、AV1、PS 手柄陀螺仪）** → 选 **Sunshine / Apollo + Moonlight / Artemis**。
- **不想折腾自建中转**，需要开箱即用的公网中继、键鼠网游云键位或硬件开机生态 → 选 **UU 远程、ToDesk 或向日葵**。

---

## 目前的局限

- **平台覆盖窄**：桌面端目前只有 **Windows 10/11（x86_64）**，不支持 macOS、Linux 桌面端、Windows ARM64 与网页端；移动端正式版只有 **Android 10+（arm64）且只能控制电脑、不能被控**，无正式 iOS / iPadOS 版（测试版在 `ios` 分支维护，需自签安装）。
- **仅基础打洞，无免费公共中转**：内置基于 `iroh` 的基础 NAT 打洞；复杂网络直连失败时，建议先试 [EasyTier](https://github.com/EasyTier/EasyTier) 组网打通，仍不通再**自建 `rc-relay` 中转**。
- **外设与游戏生态仍有局限**：手柄仅模拟 Xbox 360（XInput），不支持陀螺仪 / PS 原生特性，也没有面向纯键鼠网游的预置云键位映射库，且被控端依赖已停止维护（EOL）的第三方内核驱动 ViGEmBus（部分强反作弊游戏可能拦截）；不支持真 HDR 透传（Host 开 HDR 时会转成 SDR 推流）、AV1 编码与 USB / 打印机重定向；HEVC 4:4:4 目前仅限 Windows 互控且硬件支持时可用。
- **单向声音与单会话控制**：只支持听对方电脑的声音，不支持把本机麦克风传过去；同一时间只允许一台设备控制（Windows 端支持将多块显示器拆出独立副窗同时查看，Android 端每次查看一块并切换），也不支持远程开机（Wake-on-LAN）。

---

## 网络能力与自建中转

| 网络环境                                                                 | 连接方式                                       |
| ------------------------------------------------------------------------ | ---------------------------------------------- |
| 同一局域网 / Wi-Fi                                                       | 局域网直连（1~5 ms）                           |
| 两端均有 IPv6 / 任一端有公网 IP / 普通家用宽带                           | 直连 / NAT 打洞直连                            |
| [EasyTier](https://github.com/EasyTier/EasyTier) / Tailscale 等虚拟局域网 | 经虚拟网卡直连                                 |
| 双端严格公司 / 校园网（对称 NAT）                                        | **先试 EasyTier 组网，仍不通再自建中转** |
| 防火墙屏蔽所有 UDP                                                       | **需自建中转**（自动回退 TCP）           |

> [!TIP]
> **复杂网络推荐顺序：内置打洞 → [EasyTier](https://github.com/EasyTier/EasyTier) → 自建中转**
> 本工具默认只通过公共节点交换地址协助打洞（画面与键鼠绝不经过公共节点）。直连失败时建议先用 [EasyTier](https://github.com/EasyTier/EasyTier) 组网直连，仍不通再自建 `rc-relay` 中转。

Windows 常驻节点默认监听 `47820/UDP`，方便已配对的设备在固定局域网或 VPN 地址上重连。端口被占用时自动改用系统分配的端口；这不固定路由器的公网映射。

- **弱网与跨境优化**：全链路基于 QUIC，结合拥塞控制与动态 FEC 抗丢包，手机热点和跨境网络下更稳、不攒延迟。
- **UDP 快速通道 + 多中转切换**：`rc-relay` 优先走 `7843/UDP`（被封自动回退 TCP），支持同时连多台自建中转按延迟自动择优与故障切换。
- **网络诊断**：在 **「设置 → 网络诊断」** 或运行 `remote-control doctor` 一键检查 IPv6、防火墙与中转连通性。

---

## 快速上手

### 1. 远程桌面

从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载 `remote-control.exe`，两台电脑直接运行。

局域网内会自动发现对方，点「控制」即连；跨网络复制对方连接码（或扫码），主控端直接 `Ctrl+V` 粘贴即可。常用电脑点「记住」并设为「我的设备」后可免确认直连。无屏建虚拟屏（支持重连自动恢复）、按屏独立缩放、独立副窗、跨屏拉窗和隐私屏（熄屏锁本地键鼠）都在工具栏「显示器」菜单里一键开启。

### 2. 手机 / 平板控制电脑

下载最新 `remote-control.apk`（约 7.4 MB，Android 10+，arm64）。同局域网电脑自动出现；跨网络点右上角 **+** 粘贴连接码，或**离线扫码 / 相册选图识码**（无需 Google 服务，长按 **+** 直接扫码）。

- 连上先进入**电脑导播台**（实时预览 + 多屏切换 + 运行窗口卡片 + 跨屏拉窗 + 底部应用 Dock）：单击切前台，再点进全屏；全屏支持**触控板 / 直触双模式**、可选**原生多点触控**、双指滚屏、手写笔、**蓝牙 / 外接鼠标**（支持游戏相对移动，具体指针捕获受部分厂商 ROM 限制）、**按屏缩放**、**悬浮快捷键盘与快捷键条**，以及**蓝牙 / 有线手柄与可自定义屏幕虚拟手柄**，详细手势见 [Android 使用指南](docs/guides/android.md)。

<p align="center">
  <img src="docs/images/android-hub.png" width="760" alt="Android 电脑导播台" />
</p>

### 3. 后台服务

在 **「设置 → 后台服务 → 安装」** 启用（需管理员）：支持开机自启、关窗后台常驻、锁屏 / 登录界面 / UAC 控制（锁屏控制仅对「我的设备」生效），配置保存在 `%APPDATA%\remote-control`。

### 4. AI Agent 与 CLI

主控端打开 **「设置 → AI 集成 → 配置 AI Skills → 安装」**，Claude Code / Codex 就能直接跨设备写代码、排查故障或操作桌面软件（「我的设备」免确认，锁屏或无显示器也能后台跑命令）。为避免误操作，即使装了后台服务也默认按普通用户权限执行，仅在命令显式加 `--admin` 时提权（可在被控端用 `remote-control set ai-admin off` 彻底禁用提权）；所有调用都会自动记录到本地审计日志。

程序默认不加入 PATH，命令行需写 exe 完整路径（PowerShell 带空格写成 `& "D:\路径\remote-control.exe" devices`）：

```powershell
remote-control devices                                  # 查看在线设备（支持 --json）
remote-control shell laptop                             # 远程交互式 PowerShell
remote-control exec laptop "git status"                 # 跑命令（支持 --shell / --stdin / --detach / --timeout）
remote-control cp .\src laptop:Desktop --exclude target # 传文件或目录（可排除目录，参数对调即下载）
remote-control windows laptop --filter 记事本 --wait 5   # 查窗口或等待窗口出现
remote-control shot laptop                              # 截屏保存（默认 JPEG，支持按窗口 / 区域 / 虚拟屏截）
remote-control ui tree laptop --hwnd 12345              # 读界面控件树，并用 invoke / click / type 操作软件
```

<details>
<summary>查看全部 CLI 命令</summary>

| 命令                                        | 作用                                                                                                                               |
| ------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `remote-control`                          | 打开大厅窗口                                                                                                                       |
| `devices`                                 | 列出设备及在线状态（支持 `--json`）                                                                                              |
| `code`                                    | 生成一次性连接码 `rc1…`（`--json` 看详情）；主控加 `--batch` 生成批量装机码（`--ttl` / `--max-devices` / `--revoke`） |
| `shell <设备>`                            | 进入远程交互式 PowerShell                                                                                                          |
| `exec <设备> "<命令>"`                    | 远程执行命令（支持 `--shell`、`--stdin`、`-f`、`--timeout`、`--detach`、`--admin`）                                    |
| `cp <源> <目标>`                          | 传文件或文件夹（支持 `--exclude`、`--max-size`，远程侧写 `设备:路径`）                                                       |
| `windows <设备>`                          | 列出远程窗口（支持 `--filter`、`--wait`、`--json`）                                                                          |
| `shot <设备> [输出路径]`                  | 远程截屏（默认 JPEG，支持 `--hwnd`、`--monitor`、`--region`、`--vdisplay`、`--format`）                                  |
| `ui <子命令> <设备>`                      | 远程操控界面（`tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`）                    |
| `deploy --config <文件>`                  | 按 `deploy.toml` 一键初始化配置并安装服务                                                                                        |
| `set <设置> <值> …`                      | 修改本机设置，见[第 6 节](#6-命令行配置与批量部署)                                                                                  |
| `install-service` / `uninstall-service` | 安装 / 卸载后台服务（需管理员）                                                                                                    |
| `service-status`                          | 查看后台服务状态                                                                                                                   |
| `doctor`                                  | 网络诊断（IPv6 / 防火墙 / 中转）                                                                                                   |
| `update`                                  | 检查并安装更新（`--check` / `-y`）                                                                                             |
| `id` / `host`                           | 显示本机 64 位设备 ID / 无窗口后台在线                                                                                             |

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

1. 防火墙与安全组放行 `7843/TCP`、`7843/UDP`（中转与 UDP 快速通道）和 `7842/UDP`（NAT 打洞）。
2. 从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui` 复制中转码 `rcr1…`，粘贴到各端 **「设置 → 自建中转」**（批量部署时直接填进 `deploy.toml` 或 `set relay`）。
3. 家宽 / 树莓派部署见 [家宽自建中转说明](docs/guides/home-relay.md)，自定义域名与证书见 [apps/rc-relay/README.md](apps/rc-relay/README.md)。

   <img src="docs/images/relay-tui.png" alt="自建中转 TUI" />

### 6. 命令行配置与批量部署

面向多台被控电脑的**零确认批量装机、远程改配置/换中转与一键批量升级**，完整指南见 [批量部署与远程运维](docs/guides/remote-deploy.md)。

- **图形界面（发给他人双击安装）**：主控端运行 `remote-control set fleet on` 开启设置页「远程运维与批量部署」，点击 **导出 `deploy.toml`**（或 **复制 PowerShell 命令**），发给目标电脑执行即可自动装服务并加入主控列表，双端免确认。
- **命令行部署**：

```powershell
# 主控端：生成批量码 rcb1…（默认 24 小时 / 50 台，随时 --revoke 作废）
remote-control code --batch

# 被控端：配置并安装后台服务（纯局域网可省略 relay rcr1…）
remote-control set relay rcr1… public off host-only on allow <主控批量码>
remote-control install-service
```

> 批量加入为**单向授权**（主控可免确认控制、改配置和升级，被控不能反控主控）；制作系统克隆母盘时请勿打包 `%APPDATA%\remote-control\device.key`。

<details>
<summary>查看 <code>set</code> 参数速查与 <code>.bat</code> 模板</summary>

| 设置                            | 值                                | 说明                                                                                                                                |
| ------------------------------- | --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `relay`                       | `rcr1…`                        | 加入自建中转（可重复填写多个，自动择优）                                                                                            |
| `allow`                       | `rcb1…` / `rc1…` / 64 位 ID | 推荐填批量码 `rcb1…`（自动加入主控列表，同网跨网通用）；填设备 ID 仅开启本机免确认，仅适合同局域网自动发现或主控已有该设备记录时 |
| `revoke`                      | 64 位 ID 或 `rc1…`             | 撤销该主控权限并立即断开连接                                                                                                        |
| `public` / `lan`            | `on` / `off`                  | 公网辅助连接 / 局域网发现                                                                                                           |
| `name`                        | 名称（`""` 用计算机名）         | 设备名称                                                                                                                            |
| `language`                    | `auto` / `zh` / `en`        | 界面语言                                                                                                                            |
| `boot` / `lock` / `awake` | `on` / `off`                  | 开机自启 / 锁屏控制 / 插电防休眠（需后台服务）                                                                                      |
| `host-only`                   | `on` / `off`                  | 仅被控模式（隐藏主控入口）                                                                                                          |
| `fleet`                       | `on` / `off`                  | 显示 / 隐藏设置页「远程运维与批量部署」及右键「远程配置」                                                                           |
| `ai-admin`                    | `on` / `off`                  | 允许 AI / CLI 使用 `--admin` 提权（默认开启，需后台服务）                                                                         |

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

- 在 **「设置 → 检查更新」** 或运行 `remote-control update` 手动升级（GitHub + CNB 源）。
- AGPL-3.0 许可证，见 [LICENSE](LICENSE)。社区交流：[GitHub Discussions](https://github.com/Peteroooooooo/remote-control/discussions) · [Telegram 群](https://t.me/+ajbWIp_ct8kwNzc0) · [LINUX DO 讨论帖](https://linux.do/t/topic/3226554)。

## 代码签名政策（Code signing policy）

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. (本程序不会向任何其他网络系统传输信息，除非由用户或安装/操作者明确发起连接、中转或检查更新。)
