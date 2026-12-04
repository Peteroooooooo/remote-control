<div align="center">
  <img src="apps/remote-control/assets/icon.svg" width="84" alt="Remote Control" />
  <h1>Remote Control</h1>
  <p><strong>简体中文</strong> · <a href="README.en.md">English</a></p>
  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Android%2010%2B%20%7C%20iOS%2016%2B%20(Beta)-475569?style=flat-square" alt="Platform" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-64748b?style=flat-square" alt="License" /></a>
  </p>
  <p><strong>单 exe、P2P 直连优先的 Windows 远程桌面、终端与 AI Agent 跨设备控制工具</strong></p>
  <p>基于 Rust & iroh · 免账号 · 144 fps / 4:4:4 · 虚拟屏与隐私屏 · 支持自建中转</p>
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

- **让 AI 直接替你操作另一台电脑**：装好扩展后，Claude Code、Codex 等 AI 助手就能直接连到另一台电脑上敲命令、传文件、看屏幕、点软件，就算对方锁屏或没接显示器也能后台干活。
- **超清流畅的远程桌面**：画面最高 144 帧、看小字和代码不发糊、声音清晰无损；没接显示器可以一键加虚拟屏，多屏幕还能把别的屏幕上的窗口直接拉过来，支持直接复制粘贴文件/文件夹，锁屏界面也能正常操作。
- **隐私屏（防偷看）**：远控时一键让对方电脑黑屏并锁住本地键鼠，旁边的人看不到也碰不了；可以设为连上就自动黑屏，中途断网会自动锁屏保护，断开或重启后画面和桌面图标都会原样恢复。
- **手机也能顺手控电脑**：提供轻巧的 Android 客户端（约 7.2 MB），连上后像导播台一样预览和切换多块屏幕与窗口，支持像笔记本触控板一样滑着点，也支持直接点屏幕，见 [Android 指南](docs/guides/android.md)。
- **下载即用、不注册、不打扰**：整个电脑端只有一个约 23 MB 的文件，不用注册账号、不用装一堆依赖，平时不弹广告和更新提醒，自带毛玻璃深浅与自定义主题，还能生成二维码分享给别人连。
- **弱网更稳、可自建中转**：优先两台设备直连，手机热点或网络波动时画面也不容易卡死；直连不通时可自己搭中转服务器，多台中转还能自动挑最快的线路，故障自动切换。
- **安全加密、排障省心**：全程端到端加密，不用担心画面或数据经过第三方服务器；连不上时点一下内置的「网络诊断」，就能快速查出哪里被拦住了。

---

## 与同类工具对比

| 维度                     | Remote Control                                                                              | RustDesk                                      | Sunshine + Moonlight / Apollo             | UU 远程                       | ToDesk / 向日葵               |
| ------------------------ | ------------------------------------------------------------------------------------------- | --------------------------------------------- | ----------------------------------------- | ----------------------------- | ----------------------------- |
| **AI Agent / CLI** | **原生命令行 + 远程 GUI 操控（`exec`/`cp`/`windows`/`shot`/`ui` + Skill）** | 无                                            | 无                                        | 无                            | 无                            |
| **画质与音频**     | 144 fps · 4:4:4 · 24-bit 无损                                                             | 最高 120 fps · 4:4:4                         | **120+ fps · 4:4:4 · 真 HDR**     | 最高 4K 144 fps（需会员）     | 免费版限画质 / 帧率           |
| **虚拟屏与多屏**   | 内置 SudoVDA（按需安装）+ 隐私屏 + 单窗拉取                                                 | 支持（IDD）                                   | 支持（Apollo 内置 SudoVDA / 原版需另配）  | 支持（需会员）                | 仅付费版                      |
| **手机操控**       | 导播台 + Dock + **触控板 / 直触双模式**                                               | 传统全屏                                      | 传统全屏                                  | 传统全屏 + 游戏键位           | 传统全屏                      |
| **手柄支持**       | 不支持                                                                                      | 不支持                                        | **原生多手柄直通**                  | **原生手柄 / 虚拟按键** | 仅付费版                      |
| **账号与开源**     | 免账号 · 开源                                                                              | 免账号 · 开源                                | 免账号 · 开源                            | 需手机号登录 · 闭源          | 需注册 · 闭源 / 免费版有限制 |
| **连接与中转**     | 直连优先 · **仅自建 `rc-relay`（无免费中转）**                                     | 直连优先 · 公共或自建 `hbbs`+`hbbr`      | 局域网 / 端口转发 / 组网                  | 厂商服务器中转                | 厂商服务器中转                |
| **传输与弱网**     | **QUIC + 动态 FEC / 拥塞控制 + UDP 中转**                                             | TCP / KCP / WebRTC，无 FEC（`hbbr` 仅 TCP） | 裸 UDP + 固定 FEC（无拥塞控制，偏局域网） | 私有协议                      | 私有协议                      |
| **平台支持**       | Win 10/11 + Android 10+ / iOS 16+（测试，仅主控）                                           | **全平台**                              | **全平台**                          | **全平台**              | **全平台**              |

---

## 目前的局限

- **平台覆盖窄**：桌面端目前只有 **Windows 10/11（x86_64）**，不支持 macOS、Linux 桌面端、Windows ARM64 与网页端（Linux 仅提供中转服务端）；移动端正式版只有 **Android 10+（arm64）且只能控制电脑、不能被控**，无正式 iOS / iPadOS 版（测试版在 `ios` 分支维护，需自签安装）。
- **仅基础打洞，无免费公共中转**：内置基于 `iroh` 的基础 NAT 打洞，公共节点只交换地址不转发流量；复杂网络直连失败时，建议先试 [EasyTier](https://github.com/EasyTier/EasyTier) 组网打通，仍不通再**自建 `rc-relay` 中转**。
- **游戏与外设生态弱**：不支持游戏手柄、真 HDR 透传（Host 开 HDR 时会转成 SDR 推流）、AV1 编码与 USB / 打印机重定向；HEVC 4:4:4 目前仅限 Windows 互控且硬件支持时可用。
- **单向声音与单窗口视图**：只支持被控端声音传到主控端，不支持麦克风回传；同时只允许一台设备控制，单次只在一个窗口里看一块屏幕（不支持多屏分窗平铺），也不支持 Wake-on-LAN（远程开机）。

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
> 为保持项目轻量化与架构纯净，本工具仅集成基于 `iroh` 的**基础 NAT 打洞**，穿透能力不如专门的组网工具。遇到复杂网络直连失败时，建议**优先使用开源项目 [EasyTier](https://github.com/EasyTier/EasyTier) 尝试打通**（组网后本工具会自动经虚拟网卡直连）；如果连 EasyTier 也打不通，再部署自建中转 `rc-relay`。

- **公共节点绝不转流量，中转只能自建**：默认用 iroh 公共节点交换地址协助打洞（可在设置关闭），画面与键鼠永不走公共节点。打洞不通时**没有免费公共中转可用，必须自建 `rc-relay`**。
- **弱网与跨境优化**：全链路走 QUIC，避开 TCP 队头阻塞；用带码率保底的 BBRv3 与主动探测区分「随机丢包」和「真实拥塞」，遇到热点、跨境高丢包时优先提高视频 FEC 纠错和音频 RED 冗余保流畅，不盲目降码率；超时旧帧直接丢弃，不攒延迟。
- **UDP 快速通道 + 多中转秒切**：`rc-relay` 优先走 `7843/UDP` 快速通道，避开传统 TCP 中转的队头阻塞，被封时自动回退 `7843/TCP`（`7842/UDP` 辅助打洞），并支持 IPv4/IPv6 双栈并发拨号。客户端可同时连多台自建中转、按延迟与丢包自动择优；直连断开约 2 秒切到中转，指定**首选中转**后故障约 2.5 秒切备用、恢复稳定 30 秒切回。
- **网络诊断**：部署中转前可在 **「设置 → 网络诊断」** 或运行 `remote-control doctor` 一键检查 IPv6、防火墙、代理网卡与中转连通性。

---

## 快速上手

### 1. 远程桌面与虚拟屏

从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载 `remote-control.exe`，两台电脑直接运行：

- **局域网**：在「临时设备」点 **「控制」**，对方允许即连。
- **跨网络**：对方点 **「复制本机连接码」**（或点右侧二维码按钮亮码 / 复制分享图），主控端直接 `Ctrl+V` 粘贴。连接码 1 小时内单次有效。
- **常用设备**：点 **「记住」** 互加为「信任设备」；在 `···` 菜单设为 **「我的设备」** 后双击免确认直连。
- **虚拟屏与拉窗**：无屏主机在「设置 → 虚拟屏」或工具栏显示器菜单装驱动并新建虚拟屏；多屏下可在显示器菜单把其它屏幕的窗口一键拉到当前屏。
- **隐私屏（防偷看）**：仅对 **「我的设备」** 开放，在电脑端工具栏或手机端菜单的 **「显示器」** 里一键开关（需先装好 SudoVDA 虚拟屏驱动），也可以勾选 **「连接此电脑时自动开启」**，下次连上直接黑屏。开启后对方屏幕会黑屏、本地键鼠暂时失效，关掉后画面和桌面图标位置都会原样恢复；中途意外断网 12 秒没重连会先锁屏再亮屏，哪怕程序崩了或直接重启也能自动恢复显示。

### 2. 手机 / 平板控制电脑

下载最新 `remote-control.apk`（约 7.2 MB，Android 10+，arm64）。同局域网电脑自动出现；跨网络点右上角 **+** 粘贴连接码，或**离线扫码 / 相册选图识码**（无需 Google 服务，长按 **+** 直接扫码）。

- 连上先进入**电脑导播台**（实时预览 + 多屏切换 + 运行窗口卡片 + 底部应用 Dock）：单击切前台，再点进全屏；全屏支持**触控板 / 直触双模式**、双指滚屏与手写笔，详细手势见 [Android 使用指南](docs/guides/android.md)。

<p align="center">
  <img src="docs/images/android-hub.png" width="760" alt="Android 电脑导播台" />
</p>

### 3. 后台服务

在 **「设置 → 后台服务 → 安装」** 启用（需管理员）：支持开机自启、关窗后台常驻、锁屏 / 登录界面 / UAC 控制（锁屏控制仅对「我的设备」生效），配置保存在 `%APPDATA%\remote-control`。

### 4. AI Agent 与 CLI

主控端打开 **「设置 → AI 集成 → 配置 AI Skills → 安装」**，Claude Code / Codex 就能直接跨设备写代码、排查故障或操作桌面软件（「我的设备」免确认，锁屏或无显示器也能后台跑命令）。为避免误操作，即使装了后台服务也默认按普通用户权限执行，需要管理员权限时可在被控端开启 `remote-control set ai-admin on` 并配合 `--admin` 使用；所有调用都会自动记录到本地审计日志。

程序默认不加入 PATH，命令行需写 exe 完整路径（PowerShell 带空格写成 `& "D:\路径\remote-control.exe" devices`）：

```powershell
remote-control devices                                  # 查看在线设备（支持 --json）
remote-control shell laptop                             # 远程交互式 PowerShell
remote-control exec laptop "git status"                 # 跑命令（支持 --shell / --stdin / --detach / --timeout）
remote-control cp .\src laptop:Desktop --exclude target # 传文件或目录（可排除目录，参数对调即下载）
remote-control windows laptop --filter 记事本 --wait 5   # 查窗口或等待窗口出现
remote-control shot laptop                              # 截屏保存（默认 JPEG，支持按窗口 / 区域 / 虚拟屏截）
remote-control ui laptop tree --hwnd 12345              # 读界面控件树，并用 invoke / click / type 操作软件
```

<details>
<summary>查看全部 CLI 命令</summary>

| 命令                                        | 作用                                                                                                            |
| ------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `remote-control`                          | 打开大厅窗口                                                                                                    |
| `devices`                                 | 列出设备及在线状态（支持 `--json`）                                                                           |
| `shell <设备>`                            | 进入远程交互式 PowerShell                                                                                       |
| `exec <设备> "<命令>"`                    | 远程执行命令（支持 `--shell`、`--stdin`、`-f`、`--timeout`、`--detach`、`--admin`）                 |
| `cp <源> <目标>`                          | 传文件或文件夹（支持 `--exclude`、`--max-size`，远程侧写 `设备:路径`）                                    |
| `windows <设备>`                          | 列出远程窗口（支持 `--filter`、`--wait`、`--json`）                                                       |
| `shot <设备> [输出路径]`                  | 远程截屏（默认 JPEG，支持 `--hwnd`、`--monitor`、`--region`、`--vdisplay`、`--format`）               |
| `ui <设备> <子命令>`                      | 远程操控界面（`tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`） |
| `set <设置> <值> …`                      | 修改设置，见[第 6 节](#6-命令行配置与批量部署)                                                                   |
| `install-service` / `uninstall-service` | 安装 / 卸载后台服务（需管理员）                                                                                 |
| `service-status`                          | 查看后台服务状态                                                                                                |
| `doctor`                                  | 网络诊断（IPv6 / 防火墙 / 中转）                                                                                |
| `update`                                  | 检查并安装更新                                                                                                  |
| `id` / `host`                           | 显示本机 ID / 无窗口后台在线                                                                                    |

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
2. 从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui` 复制中转码，粘贴到各端 **「设置 → 自建中转」**。
3. 家宽 / 树莓派部署见 [家宽自建中转说明](docs/guides/home-relay.md)，自定义域名与证书见 [apps/rc-relay/README.md](apps/rc-relay/README.md)。

   ![中转管理界面](docs/images/relay-tui.png)

### 6. 命令行配置与批量部署

支持通过 `deploy.toml` 配置文件一键装机、远程改配置与远程升级，完整流程见 [批量部署、远程配置与远程升级说明](docs/guides/remote-deploy.md)（设置页里的批量部署面板默认隐藏，执行 `remote-control set fleet on` 即可打开）。

```powershell
remote-control deploy --config .\deploy.toml              # 按配置文件一键部署并安装服务
remote-control set relay rcr1… public off host-only on   # 加入自建中转、关公网辅助、只被控
remote-control set allow <主控设备ID或连接码>              # 授权主控机免确认连接（可重复多次添加多台运维机）
remote-control set relay rcr1A… relay rcr1B…             # 多中转自动择优
remote-control install-service                           # 安装后台服务（需管理员）
```

<details>
<summary>查看全部 <code>set</code> 参数与批量部署 <code>.bat</code> 模板</summary>

| 设置                            | 值                                              | 对应界面 / 说明                                                            |
| ------------------------------- | ----------------------------------------------- | -------------------------------------------------------------------------- |
| `relay`                       | 中转码 `rcr1…`                               | 自建中转                                                                   |
| `allow`                       | 主控设备 ID（64 位十六进制）或 `rc1…` 连接码 | 授权为「我的电脑」免确认连接，可重复多次添加多台运维机，热生效无需重启服务 |
| `revoke`                      | 主控设备 ID 或 `rc1…` 连接码                 | 撤销该主控机授权并断开其连接                                               |
| `public` / `lan`            | `on` / `off`                                | 公网辅助连接 / 局域网发现                                                  |
| `name`                        | 名称（`""` 用计算机名）                       | 设备名称                                                                   |
| `language`                    | `auto` / `zh` / `en`                      | 语言                                                                       |
| `boot` / `lock` / `awake` | `on` / `off`                                | 开机自启 / 锁屏控制 / 接通电源不睡眠（需后台服务）                         |
| `host-only`                   | `on` / `off`                                | 只被控（仅命令行可开关，隐藏主控入口）                                     |
| `fleet`                       | `on` / `off`                                | 显示 / 隐藏设置页「远程运维与批量部署」及右键「远程配置」                  |
| `ai-admin`                    | `on` / `off`                                | 允许 AI / CLI 使用 `--admin` 提权执行（默认关闭，需后台服务）            |

> 在主控电脑或手机的 **「设置 → 本机 → 设备 ID」** 点击复制（或在主控电脑运行 `remote-control id`），即可获取 64 位设备 ID；也可直接粘贴主控端生成的 `rc1…` 连接码。

把 `部署.bat` 和 `remote-control.exe` 放同一文件夹（需要后台服务时右键「以管理员身份运行」）：

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on allow <主控机1的ID或rc1连接码>
"%~dp0remote-control.exe" install-service
pause
```

后续新增第二台运维机或移除离职运维机时，无需重装，直接在被控机（或经远程终端）运行即可热生效：

```powershell
remote-control set allow <新运维机ID或rc1连接码>
remote-control set revoke <旧运维机ID>
```

</details>

---

## 更新与许可

- 在 **「设置 → 检查更新」** 或运行 `remote-control update` 手动升级（GitHub + CNB 源），平时零打扰。**大版本更新请确保电脑端、Android 端与自建中转同时升级**。
- AGPL-3.0 许可证，见 [LICENSE](LICENSE)。社区交流：[LINUX DO](https://linux.do)。
