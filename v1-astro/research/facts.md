# Remote Control: product fact sheet for the website

Every product claim on the site must trace to a row in this file. Data collected 2026-12-01;
rebased to v0.5.7 the same day (released 2026-12-01T10:06:28Z).

## 0. Sources and versions

| Ref used here | Meaning |
|---|---|
| `main:` | `upstream/main` of Peteroooooooo/remote-control at `fc07ae4` (2026-12-01 17:48 +0800) = tag `v0.5.7`. README/guide text at v0.5.7 equals the v0.5.6 text except doc link paths (`docs/guides/…`). |
| `v0.5.7:` | tag `v0.5.7` (`fc07ae4`) = the current Windows + Android release. Source numbers below are read at this tag so they describe what users download. |
| `v0.5.6:` | tag `v0.5.6` (`170fcd1`) = the previous release. Every row that cited it was re-read at v0.5.7 on 2026-12-01; rows whose content changed carry **[v0.5.7]**, rows that are new carry **[new in v0.5.7]**. |
| `ios-v0.4.2:` | tag `ios-v0.4.2` (`1da7fe7`, fork Leonhart999/remote-control-ios `main`). The released IPA is built from it. `upstream/ios` (`8f63085`) still has the older 0.1.x iOS README; do not use that one for feature claims. iOS has none of the v0.5.7 additions (no audio, no virtual display control). |
| `release:` | GitHub Releases API for Peteroooooooo/remote-control, read 2026-12-01 after the v0.5.7 release. |

Read any file with `git -C /d/AI/github/remote-control-ios show <ref>:<path>` (use `tags/v0.5.7`, `tags/ios-v0.4.2`; the short names are ambiguous with local branches). What changed between the two releases: `git log --oneline tags/v0.5.6..tags/v0.5.7` (57 commits; feature commits `546bb4a` virtual display + Android audio, `da2e2b3` host speaker volume slider, `deb232f` relay address failover, `e414cae` encoder fallbacks).

---

## 1. Positioning (README wording)

| | zh | en | Source |
|---|---|---|---|
| One-liner | 单 exe、P2P 直连优先的 Windows 远程桌面、终端与 AI Agent 跨设备控制工具 | Single-exe, P2P-first Windows remote desktop, terminal & AI Agent cross-device control tool | `main:README.md`, `main:README.en.md` (hero) |
| Sub-line | 基于 Rust 与 iroh，免账号、默认打洞直连；支持 Claude Code / Codex 跨设备跑命令与传文件，受限网络可 Docker 自建中转。 | Built with Rust & iroh. No accounts, direct hole-punching by default; Integrates with Claude Code / Codex to run commands and transfer files across PCs, with optional Docker relay for restricted networks. | same |
| GitHub repo description | (none) | Single-exe Windows remote desktop, shell and AI Agent control over P2P. | `release:` repo metadata |
| Demo CTA | 在线试一试 →（网页交互预览） | Try Online Demo → (Interactive web preview) | README hero |

Product name: **REMOTE CONTROL** (README `<h1>`), app name `Remote Control`, executable `remote-control.exe`. Icon: `research/assets/icon.svg` (= `main:apps/remote-control/assets/icon.svg`).

---

## 2. Feature groups

Format per fact: **zh** / **en** / numbers / source. Where the README has the sentence, it is quoted as is.

### 2.1 AI agent and CLI

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| A1 | **AI Agent 跨设备控制**：一键安装 Skill（`~/.claude/skills`、`~/.agents/skills`），供 Claude Code / Codex 调用 `devices`、`exec`、`cp` 操作其它 Windows 电脑，直接复用大厅连接与权限。 | **Cross-Device Control for AI Agents**: One-click Skill install (`~/.claude/skills`, `~/.agents/skills`) lets Claude Code and Codex call `devices`, `exec`, and `cp` on your other Windows PCs, reusing the lobby's connections and device permissions. | 2 agent targets | README 核心功能 / Key Features |
| A2 | 安装入口：「设置 → AI 集成 → 配置 AI Skills → 安装」 | Settings → AI Integration → AI Skills → Install | | README §4 |
| A3 | 权限：「我的设备」免确认，「信任设备」首次弹窗确认，已装后台服务时以管理员权限运行 | My Devices run without prompts, Trusted Devices prompt once, commands run elevated when the target has the background service installed | | README §4; `v0.5.7:apps/remote-control/src/term.rs` `EXEC_HELP` |
| A4 | `exec` 在远程 PowerShell 中运行（装了 PowerShell 7 用 pwsh，否则 Windows PowerShell 5.1），UTF-8 输出，stdout / stderr 分开回传，退出码与远程命令一致；本地或连接错误返回 255；本地 stdin 为管道时转发给远程命令 | `exec` runs in remote PowerShell (pwsh if PowerShell 7 is installed, else Windows PowerShell 5.1) with UTF-8 output; stdout and stderr stream separately; the exit code is the remote command's; local/connection errors exit 255; piped stdin is forwarded | exit 255 on local errors | `v0.5.7:apps/remote-control/src/term.rs` `EXEC_HELP` |
| A5 | 终端走独立连接（ALPN `rc/term/1`），不需要开桌面画面 | Terminal uses its own connection (ALPN `rc/term/1`); no desktop stream needed | | `term.rs` header |
| A6 | exe 不会自动加入 PATH，命令行需写完整路径或在 exe 所在目录用 `.\remote-control.exe` | Not added to PATH; use the full path or `.\remote-control.exe` in its folder | | README §4 |

CLI command table: section 3.3.

### 2.2 Remote desktop

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| D1 | **远程桌面**：GPU 硬件编解码与 DXGI 渲染（最高 144 fps、4:4:4 文字清晰模式、FEC 抗丢包）；支持多显示器切换、剪贴板同步（文字/图片/文件/文件夹）、`Ctrl+Alt+Del` 及锁屏控制。 | **Remote Desktop**: GPU hardware encoding/decoding and DXGI rendering (up to 144 fps, 4:4:4 crisp text mode, FEC packet-loss recovery); supports multi-monitor switching, clipboard sync (text, images, files, folders), `Ctrl+Alt+Del`, and lock-screen control. | 144 fps max | README |
| D2 | 画面菜单选项：分辨率 自动 / 原生 / 1440p / 1080p / 720p；帧率 自动 / 30 / 60 / 120 / 144；码率上限 自动 / 5 / 10 / 20 / 40 / 80 Mbps；文字清晰（4:4:4，两端都支持时提供）；线路「只走中转」（有自建中转时提供）。按设备保存。 | Picture menu: resolution Auto / Native / 1440p / 1080p / 720p; frame rate Auto / 30 / 60 / 120 / 144; bitrate cap Auto / 5 / 10 / 20 / 40 / 80 Mbps; sharp text (4:4:4, when both ends support it); route "relay only" (when a private relay exists). Saved per device. | `FRAME_RATES [0,30,60,120,144]`, `BITRATES [0,5,10,20,40,80]`, `AUTO_FPS_MAX 144` | `v0.5.7:apps/remote-control/src/quality.rs` |
| D3 | 自动帧率 = 主控端屏幕刷新率（最高 144）；自动分辨率按主控窗口所在屏幕，被控端不会发送超过该屏幕可显示的像素 | Auto fps = the viewer screen's refresh rate (max 144); auto resolution fits the viewer's screen | | `quality.rs` header |
| D4 | 编码：H.264 与 HEVC，使用显卡厂商的硬件编码器（NVIDIA NVENC、Intel Quick Sync、AMD AMF，经 Media Foundation；Intel 优先走 oneVPL QSV） | Encoding: H.264 and HEVC on the GPU vendor's hardware encoder (NVIDIA NVENC, Intel Quick Sync, AMD AMF via Media Foundation; Intel prefers oneVPL QSV) | 2 codecs, 3 GPU vendors | `v0.5.7:apps/remote-control/src/encode.rs` header, `qsv.rs` |
| D4a | **[new in v0.5.7]** 编码器回退：被采集屏幕所在显卡的硬件编码器打不开时，依次 ① 换这台电脑上另一块显卡的硬件编码器（画面经 NV12 暂存纹理拷过去），② 用 Windows 自带的 Media Foundation H.264 软件编码器（CPU 编码，只有 H.264 Main）。文字清晰（4:4:4）没有回退，仍需硬件 HEVC 4:4:4。提交说明的例子：双显卡笔记本（NVIDIA 独显接副屏、在 SYSTEM 下打不开）以前卡在 0 fps，现在改用 Intel QSV 或软件 H.264 | **[new in v0.5.7]** Encoder fallback: if the hardware encoder on the GPU the captured screen is on cannot be opened, the host tries ① another GPU's hardware encoder in the same PC (the picture is copied over through NV12 staging textures), then ② Windows' built-in Media Foundation H.264 software encoder (CPU, H.264 Main only). Sharp text (4:4:4) has no fallback and still needs hardware HEVC 4:4:4. Commit example: hybrid laptops whose NVIDIA encoder fails under SYSTEM used to sit at 0 fps and now use Intel QSV or software H.264 | order: same GPU → other GPU → software H.264 | `v0.5.7:apps/remote-control/src/pipeline.rs` `open_encoder_with_fallback`; `encode.rs` `Encoder::new_software`; commit `e414cae` |
| D5 | 4:4:4 文字清晰模式 = HEVC Main 4:4:4（全色度分辨率） | 4:4:4 sharp text = HEVC Main 4:4:4 (full colour resolution) | | `encode.rs` `EncOptions.yuv444` |
| D6 | 解码：Windows 自带 Media Foundation H.264 / HEVC 解码器，跑在 GPU（D3D11）上，低延迟模式逐帧输出 | Decoding: Windows' built-in Media Foundation H.264/HEVC decoders on the GPU (D3D11), low-latency mode | | `v0.5.7:apps/remote-control/src/decode.rs` |
| D7 | 全屏时画面直接上屏（flip-model 交换链，跳过合成器）：120 Hz 笔记本实测 Present 到上屏 11 ms、无丢帧；窗口模式 15 ms、丢帧 11% | Full screen presents directly (flip-model swap chain, compositor skipped): measured on a 120 Hz laptop, 11 ms Present-to-screen with no dropped frames vs 15 ms and 11% drops windowed | 11 ms / 15 ms (dev measurement 2026-11-20) | `v0.5.7:apps/remote-control/src/present.rs` header |
| D8 | FEC：每帧切成等长分片，加 Reed-Solomon 校验分片，收到任意 `data` 个分片即可还原，丢包不需等重传 | FEC: each frame is cut into shards plus Reed-Solomon parity; any `data` of `data+parity` shards rebuild the frame, so a lost datagram costs no retransmit round trip | | `v0.5.7:crates/rc-stream/src/fec.rs` |
| D9 | 推流期间 Wi-Fi 网卡进入媒体串流模式（停止后台扫描与包间休眠，Moonlight 也这样做） | While streaming, Wi-Fi enters media-streaming mode (no background scans or dozing between packets; Moonlight does the same) | | `v0.5.7:apps/remote-control/src/wlan.rs` |
| D10 | 拥塞控制：QUIC 用 BBR，并以所选视频码率为窗口下限，静止画面后首帧不再卡顿 | Congestion control: BBR on QUIC with a floor from the chosen video bitrate, so the first frames after a still screen are not held back | | `v0.5.7:crates/rc-proto/src/cc.rs` (moved from `apps/remote-control/src/cc.rs`, which now re-exports it; Android uses the same controller since v0.5.7) |
| D11 | 输入时效保护（Input Age Guard）：弱网下排队超过约 2 秒的过期键鼠输入会被丢弃 | Input Age Guard: stale input queued more than ~2 s on a bad network is discarded | `DEFAULT_MAX_AGE_MS = 2000` | `v0.5.7:apps/remote-control/src/input_guard.rs` |
| D12 | HDR 显示器：被控端把 scRGB 色调映射为 SDR sRGB 再编码 | HDR displays: host tone-maps scRGB to SDR sRGB before encoding | | `v0.5.7:apps/remote-control/src/hdr.rs` (commit `ecdf9e2`) |
| D13 | 采集：用户桌面走 Windows.Graphics.Capture（不含指针，避免双光标）；锁屏 / 登录 / UAC 界面走 DXGI 桌面复制 | Capture: Windows.Graphics.Capture on the user desktop (pointer excluded, no double cursor); DXGI desktop duplication on lock/login/UAC screens | | `v0.5.7:apps/remote-control/src/capture.rs`, `wgc.rs` |
| D14 | 剪贴板文件 / 文件夹：复制时只发清单，粘贴时由资源管理器边读边拷，显示系统自带的进度、取消和重名提示 | Clipboard files/folders: copying sends only the list; pasting streams each file while Explorer copies it, with Explorer's own progress, cancel and name-clash dialogs | | `v0.5.7:apps/remote-control/src/clipfiles.rs` |
| D15 | **[v0.5.7]** 多显示器：实体显示器从左到右、从上到下编号，之后是虚拟屏（按槽位）；选择按显示器 ID 记住，被选显示器消失时改推主显示器（无头电脑上为第一块虚拟屏） | **[v0.5.7]** Multi-monitor: physical displays numbered left-to-right then top-to-bottom, virtual displays after them by slot; the choice is kept by display ID, and if the chosen display disappears the primary is streamed (the first virtual display on a headless host) | | `v0.5.7:apps/remote-control/src/monitors.rs` header, `enumerate` |
| D16 | 主控窗口快捷键：Win / Alt+Tab / Ctrl+Esc 发给被控端；Alt+F4 发给被控端；`Ctrl+Alt+Shift+Q` 关闭窗口；`Ctrl+Alt+Shift+Z` 释放键鼠；`Ctrl+Alt+Shift+←/→/1..9` 切换被控端显示器；`Ctrl+Alt+End` 发送 Ctrl+Alt+Del（需被控端后台服务） | Viewer shortcuts: Win, Alt+Tab, Ctrl+Esc and Alt+F4 go to the host; `Ctrl+Alt+Shift+Q` closes the window; `Ctrl+Alt+Shift+Z` releases keyboard/mouse; `Ctrl+Alt+Shift+Left/Right/1..9` switch host display; `Ctrl+Alt+End` sends Ctrl+Alt+Del (needs host service) | | `v0.5.7:apps/remote-control/src/window.rs` header |
| D17 | 连接流程：局域网在「临时设备」点「控制」，对方允许后连接；跨网络粘贴「复制本机连接码」得到的码（或 `Ctrl+V`），连接码 1 小时内单次有效；「记住」互加信任设备，`···` 设为「我的设备」后双击免确认直连 | LAN: click Control under Temporary Devices, other side accepts; across networks: paste the code from Copy Connection Code (or `Ctrl+V`), single-use, valid 1 hour; Remember → Trusted Devices; My Devices connect prompt-free on double-click | code lifetime 3600 s | README §1; `v0.5.7:apps/remote-control/src/node.rs` `CODE_LIFETIME` |
| D18 | 被控端确认弹窗：回车不放行（防误触），Esc / 关闭 / 倒计时到期均为拒绝 | Host consent popup: Enter does nothing (no accidental accept); Esc, close, or countdown expiry refuse | `ASK_WAIT = 30 s` (node.rs) | `v0.5.7:apps/remote-control/src/consent.rs`, `node.rs` |
| D19 | 桌面界面中英双语（设置「语言」auto / zh / en） | Desktop UI in Chinese and English (Language: auto / zh / en) | | README `set` table; commit `e45ddd5` |

### 2.2a Virtual displays (Windows host) **[new in v0.5.7]**

The README does not mention virtual displays yet; every row below is read from source at `v0.5.7` (commit `546bb4a` and the `fix(vdisplay)` commits). The app's own term is 虚拟屏 / virtual display.

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| V1 | 驱动安装后支持：未连接显示器或笔记本合盖时，仍可远程查看桌面；为电脑添加虚拟屏，将其他设备用作副屏。（设置页原文） | "Enables: Remote desktop even with no monitor or laptop lid closed; Extra virtual displays for phones or other PCs as side screens" (Settings text) | | `v0.5.7:apps/remote-control/src/lobby/ui.rs` (设置 → 虚拟屏) |
| V2 | 使用 SudoVDA 虚拟显示驱动，4 个已签名的驱动文件（约 90 KB）打包在 exe 里，离线也能安装，不需要另外下载 | Uses the SudoVDA virtual display driver; its 4 signed driver files (about 90 KB) are embedded in the exe, so it installs offline with nothing else to download | 90,057 B | `v0.5.7:apps/remote-control/src/vdisplay_driver.rs` header; `assets/sudovda/` |
| V3 | 安装驱动需要管理员权限：以管理员身份运行，或已装后台服务。入口：「设置 → 虚拟屏 → 安装」或 `remote-control vdisplay install` | Installing the driver needs admin rights: run as administrator, or have the background service installed. Entry points: Settings → Virtual Displays → Install, or `remote-control vdisplay install` | | `vdisplay_driver.rs` `install_driver` (error text `安装虚拟屏驱动需要管理员权限（请用管理员身份运行，或先安装后台服务）`); `cli.rs` `VdisplayCmd` |
| V4 | 主控端可远程安装驱动：被控端没装驱动时，主控窗口显示「远程安装」，提示「对方电脑上不会弹窗」（被控端需以管理员权限运行，即装了后台服务） | A controller can install the driver remotely: when the host lacks it, the viewer offers `Install driver` with the note `No prompt on remote PC` (the host must run elevated, i.e. with the background service) | | `v0.5.7:apps/remote-control/src/toolbar.rs`; `host.rs` `Msg::VirtualDisplayDriverInstall` |
| V5 | 主控端新建：主控窗口的显示器菜单「新建虚拟屏」，规格「自动」（跟随主控窗口所在屏幕的分辨率与刷新率）或「自定义」；这样建的虚拟屏标为「临时」，断开 2 分钟后删除，期间重连可接着用 | From the viewer: the display menu's `New virtual display`, spec `Auto` (follows the screen the viewer window is on) or `Custom`; such a display is `Temp` and is removed 2 min after disconnect, so a reconnect within that time finds it | `TEMP_GRACE_DURATION 120 s` | `toolbar.rs`; `quality.rs` `follow_vdisplay_spec`; `vdisplay.rs` header |
| V6 | 被控端没有显示器时，主控窗口提示「对方没有显示器，新建一块虚拟屏」；之前在这台电脑用过「自动」时，连上即自动新建（标为「自动」，接上物理屏或断开 2 分钟后删除） | When the host has no display the viewer says `Remote PC has no display — create one`; if Auto was used with that host before, a display is created on connect (`Auto`, removed when a physical display appears or 2 min after disconnect) | | `toolbar.rs`; `host.rs` (rule 4); `lobby/ui.rs`; `monitors.rs` `cleanup_auto_if_physical` |
| V7 | 本机常驻虚拟屏：「设置 → 虚拟屏 → 新建虚拟屏」或 `remote-control vdisplay add <宽> <高> [刷新率]`；标为「常驻」，手动关闭前一直保留，重启后自动恢复。`vdisplay status / list / close <序号> / uninstall` | Pinned displays on this PC: Settings → Virtual Displays → New virtual display, or `remote-control vdisplay add <width> <height> [hz]`; `Pinned`, kept until closed and restored after a restart. Also `vdisplay status / list / close <slot> / uninstall` | default 60 Hz | `lobby/ui.rs`; `cli.rs`; `vdisplay.rs` header |
| V8 | 限制：最多 4 块；分辨率 1280×720 到 3840×2160（横竖都可以：长边 1280–3840，短边 720–2160）；刷新率 60 到 240 Hz；预设 1280×720、1920×1080、2560×1440、2560×1600、3840×2160 | Limits: at most 4; size 1280×720 to 3840×2160, landscape or portrait (long side 1280–3840, short side 720–2160); refresh 60 to 240 Hz; presets 1280×720, 1920×1080, 2560×1440, 2560×1600, 3840×2160 | `MAX_VIRTUAL_DISPLAYS 4`, `MIN/MAX_LONG_SIDE 1280/3840`, `MIN/MAX_SHORT_SIDE 720/2160`, `MIN/MAX_HZ 60/240` | `v0.5.7:apps/remote-control/src/vdisplay.rs` consts; UI strings `分辨率范围：1280×720 到 3840×2160（横竖都可以）` / `Resolution: 1280×720 to 3840×2160 (landscape or portrait)`, `刷新率范围：60 到 240 Hz` / `Refresh rate: 60 to 240 Hz`, `最多 4 块虚拟屏` / `Max 4 virtual displays` |
| V9 | 之前关着的实体屏保持关闭；笔记本上被 Windows 设为「复制」时自动改为「扩展」 | Physical screens that were off stay off; on laptops a display Windows put in Clone mode is switched to Extend | | `vdisplay.rs` header; commit `b028365` |
| V10 | Android 主控端也能新建 / 关闭虚拟屏（全屏「更多」菜单与导播台），规格「自动」按手机横屏规格匹配，也能远程安装驱动。iOS ios-v0.4.2 没有这项 | The Android controller can create and close virtual displays too (full-screen `…` menu and the hub), with Auto matching the phone's landscape size, and can install the driver remotely. iOS ios-v0.4.2 cannot | | `v0.5.7:apps/rc-android/.../ui/VirtualDisplayUi.kt` (`按本机横屏规格自动匹配`, `长边 1280–3840，短边 720–2160（横竖都行），刷新率 60–240 Hz`), `HubScreen.kt` |
| V11 | 只读连接不能新建、关闭虚拟屏或安装驱动 | A read-only connection cannot create or close virtual displays or install the driver | | `host.rs` (`只读连接无法新建虚拟屏`) |

### 2.3 Audio

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| U1 | **远程声音**：支持 Opus 与 24-bit PCM 无损两档，可独立调节音量或一键静音被控端扬声器。 | **Remote Audio**: Supports Opus and lossless 24-bit PCM modes with independent volume control and one-click remote speaker mute. | | README (unchanged at v0.5.7; the "one-click mute" wording now describes the Android mute button and dragging the host slider to 0, see U7) |
| U2 | **[v0.5.7]** Opus：48 kHz，20 ms 一帧，单声道 128 kbps / 立体声 256 kbps；弱网开启冗余（RED）时降码率，好让副本装进同一个包（单声道 96 / 80 kbps，立体声 160 / 112 kbps） | **[v0.5.7]** Opus: 48 kHz, 20 ms frames, 128 kbps mono / 256 kbps stereo; while redundancy (RED) is active the bitrate drops so the copies fit in one datagram (mono 96 / 80 kbps, stereo 160 / 112 kbps) | 48 kHz, 20 ms, 128/256 kbps | `v0.5.7:apps/remote-control/src/audio/codec.rs` `target_bitrate_bps` |
| U3 | 无损：24-bit PCM，采样率 44.1 / 48 / 88.2 / 96 / 176.4 / 192 kHz（其他值归为 48 kHz） | Lossless: 24-bit PCM at 44.1 / 48 / 88.2 / 96 / 176.4 / 192 kHz (others snap to 48 kHz) | up to 192 kHz | `v0.5.7:crates/rc-proto/src/audio.rs` `normalize_lossless_rate` (moved from `codec.rs`) |
| U4 | 音频冗余（RED）：弱网或切换线路时在同一数据包里带上前几帧副本 | Audio redundancy (RED): earlier frames ride along in the same datagram on lossy links or path switches | path-switch boost 3000 ms | `v0.5.7:apps/remote-control/src/audio/red.rs` |
| U5 | **[v0.5.7]** 按设备保存：开关、单 / 立体声、opus / lossless、传回音量 0–100、对方扬声器音量 0–100 | **[v0.5.7]** Per device: on/off, mono/stereo, opus/lossless, volume 0–100, host speaker volume 0–100 | | `v0.5.7:apps/remote-control/src/audio/config.rs` (`audio.txt` 7 columns) |
| U6 | **[v0.5.7]** 声音在 Windows 主控端和 Android 主控端播放；iOS（ios-v0.4.2）没有声音 | **[v0.5.7]** Audio plays on the Windows viewer and the Android controller; iOS (ios-v0.4.2) has no audio | | `v0.5.7:apps/rc-android/.../audio/AudioPlayer.kt`, `crates/rc-android/src/audio.rs`; `ios-v0.4.2:apps/rc-ios/README.md` ("iOS has no audio yet") |
| U7 | **[new in v0.5.7]** 对方扬声器：主控端的声音菜单里，「对方扬声器」从静音开关改为 0–100% 音量滑块（拖到 0 即静音），调的是被控端默认播放设备的系统音量；断开或换播放设备时恢复原来的音量和静音状态。Windows 声音菜单是两个滑块：「传回音量」和「对方扬声器」，下面是「音质」（标准 / 无损）和「声道」（立体声 / 单声道）；工具栏提示 `声音设置：传回音量、对方扬声器、音质、声道` | **[new in v0.5.7]** Host speakers: in the viewer's audio menu the `Host speakers` control changed from a mute toggle to a 0–100% volume slider (0 = muted); it sets the host's default playback device volume, and the original volume and mute state are restored on disconnect or when the playback device changes. The Windows audio menu has two sliders, `Volume` and `Host speakers`, then `Quality` (Standard / Lossless) and `Channels` (Stereo / Mono) | 0–100% | `v0.5.7:apps/remote-control/src/toolbar.rs`; `audio/wasapi.rs` `HostVolumeGuard`; commits `da2e2b3`, `2ae3b43` |
| U8 | **[new in v0.5.7]** Android 播放电脑声音：全屏「更多」菜单里的「声音」：「传回本机」音量滑块和开关、「对方扬声器」音量滑块和静音按钮、「音质」标准 / 无损、「声道」立体声 / 单声道；默认开启、立体声、Opus。手机端排队超过 100 ms 的声音会丢到只剩 60 ms，避免延迟越积越多；Android 12 起蓝牙和 USB 输出也立即出声 | **[new in v0.5.7]** Android plays the PC's sound: the full-screen `…` menu has a 声音 (Sound) part with a 传回本机 (to this phone) volume slider and on/off button, a 对方扬声器 (host speakers) slider with a mute button, 音质 (quality) Standard / Lossless and 声道 (channels) Stereo / Mono; on by default, stereo, Opus. Audio queued beyond 100 ms on the phone is dropped down to 60 ms so delay does not build up; on Android 12+ Bluetooth and USB outputs start at once | 100 ms → 60 ms | `v0.5.7:apps/rc-android/.../ui/DesignSystem.kt` `AudioSettingsSection`, `model/Models.kt` `AudioState`, `audio/AudioPlayer.kt`; `crates/rc-android/src/engine.rs` `AudioEngineState::default`; commits `546bb4a`, `4846773`, `557e2bb`, `25a25c4` |

### 2.4 Terminal and file transfer

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| T1 | **远程终端与文件传输**：无需开启桌面画面，直接通过 CLI 进入远程 PowerShell、执行命令或互传文件。 | **Remote Terminal & File Transfer**: Drop straight into remote PowerShell, run commands, or transfer files/folders via CLI without starting a desktop stream. | | README |
| T2 | `cp <源> <目标>`：传文件或文件夹，远程一侧写成 `设备:路径`；参数对调即为下载 | `cp <from> <to>`: files or folders, remote side as `device:path`; reverse args to download | | README §4 |
| T3 | 示例：`remote-control exec laptop --cwd D:\proj "git status"` | same | | README §4 |

### 2.5 Mobile: Android

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| M1 | **Android 控制端（约 5.2 MB）**：手机 / 平板控制电脑，连上先看实时桌面预览与运行窗口导播台；支持笔记本式触控板与直触双模式、双指平行滚动（放大状态下同样可用）、左下角移动摇杆与右下角滚轮，以及前台服务 3 分钟后台保活（3 分钟内切回秒续连，超时自动断开） | **Android Controller (~5.2 MB)**: Control your PCs from a phone or tablet via a live desktop & running-windows hub; offers laptop-style trackpad and direct-touch modes, two-finger parallel scrolling (even when zoomed), a bottom-left pan joystick, a bottom-right scroll wheel, and a foreground-service 3-minute background keep-alive (instant resume within 3 min, auto-disconnect after 3 min). | 3 min = `BACKGROUND_LIMIT 180 s` | README; `v0.5.7:crates/rc-android/src/engine.rs` |
| M2 | 手机只做主控，不能被控 | The phone only controls; it cannot be controlled | | `main:docs/guides/android.md` |
| M3 | 要求 Android 10 及以上、64 位（arm64） | Android 10+ on 64-bit ARM (arm64) | `minSdk 29`, `targetSdk 35`, `abiFilters arm64-v8a` | android guide; `v0.5.7:apps/rc-android/app/build.gradle.kts` |
| M4 | 同一局域网的电脑自动出现；跨网络点 **+** 粘贴 `rc1…` 连接码；也可粘贴 `rcr1…` 中转码，之后同一中转下的电脑都能连 | LAN PCs appear automatically; across networks tap **+** and paste an `rc1…` code; or paste an `rcr1…` relay code to reach every PC on that relay | | android guide §1 |
| M5 | 电脑导播台：实时桌面预览 + 正在运行的窗口卡片；点一次切到前台，再点一次全屏 | PC Hub: live desktop preview + running window cards; tap once to bring to front, again for full screen | | README §2, guide §2 |
| M6 | 顶栏显示 `直连 / 中转 · 延迟` | Top bar shows `Direct / Relay · ms` | | guide §2 |
| M7 | 画质：分辨率 自动 / 原生 / 1440 / 1080 / 720；帧率 自动 / 30 / 60 / 120 / 144；码率上限 自动 / 10 / 20 / 40 / 80 Mbps；文字清晰 4:4:4；只走中转；帧率与延迟角标 | Quality: resolution Auto / Native / 1440 / 1080 / 720; fps Auto / 30 / 60 / 120 / 144; bitrate cap Auto / 10 / 20 / 40 / 80 Mbps; 4:4:4 sharp text; relay only; fps & latency HUD | | `v0.5.7:apps/rc-android/app/src/main/java/com/rc/android/model/Models.kt` `QualityPrefs`; guide §3 |
| M8 | 解码：MediaCodec 硬解，零拷贝到 GLES 2.0 SurfaceView | Decode: MediaCodec hardware, zero-copy to a GLES 2.0 SurfaceView | | `v0.5.7:.../video/GlVideoSurfaceView.kt` |
| M9 | 完整电脑键盘（Esc、Tab、F1~F12、方向键、Home / End、Del 等），Ctrl / Alt / Shift / Win 点一下只对下一个键生效，双击锁定 | Full PC keyboard (Esc, Tab, F1–F12, arrows, Home/End, Del, etc.); Ctrl/Alt/Shift/Win tap once = next key only, double-tap = hold | F1–F12 | guide §7 |
| M10 | 支持手写笔，笔和橡皮擦都会传给电脑（直触模式） | Styluses work, including the eraser end (direct-touch mode) | | guide §5 |
| M11 | 更新：齿轮 →「检查更新」，只在点的时候检查 | Update: gear → Check for updates; only when tapped | | guide intro |
| M12 | App 界面目前只有中文 | The app UI is currently Chinese only | | `main:docs/guides/android.en.md` |
| M13 | **[new in v0.5.7]** 有声音：见 U8 | **[new in v0.5.7]** Sound: see U8 | | U8 |
| M14 | **[new in v0.5.7]** 能在电脑上新建 / 关闭虚拟屏、远程安装虚拟屏驱动：见 V10 | **[new in v0.5.7]** Can create and close virtual displays on the PC and install the driver remotely: see V10 | | V10 |
| M15 | **[v0.5.7]** README 仍写「约 5.2 MB」，v0.5.7 的 APK 是 7,414,956 字节（7.4 MB）；网站只显示 release 数据里的大小 | **[v0.5.7]** The README still says "~5.2 MB"; the v0.5.7 APK is 7,414,956 bytes (7.4 MB); the site shows only the size from release data | 7,414,956 B | `release:` |

Android gesture tables: section 3.7.

### 2.6 Mobile: iOS / iPadOS (prerelease)

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| I1 | iPhone 与 iPad 控制端，移植自 Android 端；只做主控，控制运行 `remote-control.exe` 的 Windows 电脑 | Controller app for iPhone and iPad, ported from the Android app; it only controls Windows PCs running `remote-control.exe` | | `ios-v0.4.2:apps/rc-ios/README.md` |
| I2 | 网络引擎与 Android 相同（Rust，`crates/rc-ios` 给 `crates/rc-android` 引擎加 C 接口）；界面 SwiftUI + UIKit；视频由 VideoToolbox 经 `AVSampleBufferDisplayLayer` 硬解；对电脑端而言它就是 Android 主控，现有电脑无需更新 | Same Rust network engine as Android (C ABI in `crates/rc-ios`); SwiftUI + UIKit UI; VideoToolbox hardware decode via `AVSampleBufferDisplayLayer`; looks like the Android controller to the host, so existing PCs need no update | | iOS README |
| I3 | 设备列表：局域网电脑自动出现；可粘贴 `rc1…` / `rcr1…`；记住 / 同意 / 拒绝 / 忘记 / 重试 | Computer list: LAN PCs appear by themselves; paste `rc1…` / `rcr1…`; remember / agree / refuse / forget / retry | | iOS README |
| I4 | 导播台：实时桌面预览、带缩略图和应用图标的窗口卡片、按应用置顶的 Dock、显示器切换；点卡片聚焦，再点进全屏 | Hub: live preview, window cards with thumbnails and app icons, a dock that floats one app's windows, monitor switch; tap card to focus, again for full screen | hub preview fixed 720p / 15 fps / 1.5 Mbps | iOS README; `ios-v0.4.2:apps/rc-ios/DEVLOG.md` (2026-11-29) |
| I5 | 全屏：H.264 / HEVC 硬解，工具栏闲置自动变淡并显示缩放倍率（`2.0×`），画质档位（分辨率 / 帧率 / 码率上限），显示器选择，只走中转，帧率 / 延迟角标，方向锁定 | Full screen: H.264/HEVC hardware decode, auto-dimming toolbar with zoom badge (`2.0×`), picture presets (resolution / fps / bitrate cap), monitor picker, relay-only, fps/latency badge, rotation lock | | iOS README |
| I6 | 触控：与 Android 相同的手势状态机（触控板 + 直触），双指缩放，放大后左下移动轮盘，右下滚动轮盘 | Touch: the Android gesture state machines (trackpad + direct), pinch zoom, bottom-left pan wheel, bottom-right scroll wheel | | iOS README; DEVLOG |
| I7 | 键盘栏：草稿框支持中文输入法、空框退格直接删电脑上的字、快捷键、完整电脑键盘、粘滞修饰键（双击锁定）、软键盘弹出时画面自动上移 | Key bar: draft box works with Chinese IMEs, Backspace passes through when empty, shortcuts, full PC keyboard, sticky modifiers (double-tap locks), viewport lifts above the soft keyboard | key repeat 400 ms then every 45 ms | iOS README; DEVLOG |
| I8 | iPad：硬件键盘按键直达电脑；妙控键盘触控板或鼠标驱动电脑指针（单击、右键、双指滚动）；Apple Pencil 作为带压感、倾斜的笔发送，双击切换橡皮擦 | iPad: hardware keyboard keys go straight to the PC; Magic Keyboard trackpad or mouse drives the PC pointer (click, right click, two-finger scroll); Apple Pencil sent as a pen with pressure and tilt, double-tap toggles eraser | | iOS README |
| I9 | 设置：设备名称、首选自建中转、可折叠的只读网络检测（可复制报告）、手动检查 GitHub 上的 `ios-v*` 新版本（在 Safari 打开 Release 页） | Settings: device name, primary relay, collapsible read-only network check with copyable report, manual check for `ios-v*` releases (opens the Release page in Safari) | | iOS README |
| I10 | 后台：iOS 约 30 秒后挂起 App，电脑端暂停画面；3 分钟内回来续上会话，超过则结束 | Background: iOS suspends the app after ~30 s, host pauses picture; back within 3 min resumes, later ends | ~30 s, 3 min | iOS README |
| I11 | iOS 26 及以上使用 Liquid Glass 界面，更早系统用 ultraThinMaterial 外观；支持 VoiceOver、减弱动态效果、按钮形状 | Liquid Glass UI on iOS 26+, ultraThinMaterial look on earlier versions; VoiceOver, Reduce Motion and Button Shapes supported | | `ios-v0.4.2:apps/rc-ios/DEVLOG.md` (0.2.0 entry) |
| I12 | 局域网发现：没有 multicast 权限，App 向 Wi-Fi 网段（最大 /23）内的每台主机逐个发送发现请求；首次启动需允许「本地网络」权限，否则只能用连接码 | LAN discovery: without the multicast entitlement the app queries every host of its Wi-Fi subnet (up to /23); needs Local Network permission, otherwise only codes work | /23 | iOS README |
| I13 | 系统要求 iOS / iPadOS 16.0 及以上，arm64，iPhone 与 iPad | iOS / iPadOS 16.0+, arm64, iPhone and iPad | `deploymentTarget iOS 16.0`, `TARGETED_DEVICE_FAMILY 1,2` | `ios-v0.4.2:apps/rc-ios/project.yml` |
| I14 | App 界面只有中文 | App UI is Chinese only | | `ios-v0.4.2:apps/rc-ios/RemoteControl/**` (hardcoded zh strings, no `.lproj`) |

### 2.7 Networking and NAT traversal

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| N1 | 基于 iroh（QUIC），免账号、默认打洞直连 | Built on iroh (QUIC); no accounts, direct hole-punching by default | iroh 1.4.1 (vendored, patched) | README; `v0.5.7:vendor/iroh/PATCHES.md` |
| N2 | 同一局域网直连 1~5 ms | Direct LAN 1–5 ms | 1–5 ms | README connectivity table |
| N3 | **公网辅助连接**：默认使用 iroh 官方免费节点交换地址协助打洞，**不转发画面与键鼠**（可在「设置 → 网络与发现 → 公网辅助连接」关闭）。 | **Public Relay Assist**: Uses free public iroh nodes solely to exchange addresses for hole-punching — **never forwards screen video or input** (can be disabled in **Settings → Network & Discovery → Public Relay Assist**). | if only a public relay path remains, picture pauses; session ends after 10 s | README; `v0.5.7:apps/remote-control/src/host.rs` `PAUSE_LIMIT` |
| N4 | **[v0.5.7]** 选路按往返时间与丢包打分（每 1% 丢包按往返多 10% 计），**得分接近时优先直连**；只有明显更好的线路才接管（见 N11），而正在承载数据的直连要让给中转，中转必须好得更多（见 N20）。README 原句「直连始终优先于中转」是简化说法，`select.rs` 的测试 `the_better_path_wins_whatever_its_kind` 断言「3 秒的直连不胜过 200 ms 的中转」，网站不要使用 README 原句 | **[v0.5.7]** Paths are scored by RTT with loss counted in (each 1% loss = +10% RTT); **a direct path wins when scores are close**; a path takes over only when clearly better (N11), and a relay needs a larger margin to take the data off a direct path that carries it (N20). The README sentence "direct always preferred" simplifies the code (test: "a 3 s direct path does not beat a 200 ms relay"); the site must not use it | each 1% loss counts as +10% RTT; 4 s loss window | README; `v0.5.7:crates/rc-proto/src/select.rs` module docs + tests |
| N5 | 活跃会话每 500 ms 探测全部可用路径，约 2 秒内踢出失效路径并无缝切换，无需重连 | Active sessions probe all paths every 500 ms and drop dead paths within ~2 s without reconnecting | 500 ms, ~2 s | README; `select.rs`, `vendor/iroh/PATCHES.md` |
| N6 | 局域网发现：UDP 端口 47821，每 2 秒一次 | LAN discovery: UDP port 47821, every 2 s | 47821/UDP, 2 s | `v0.5.7:crates/rc-proto/src/discovery.rs`, `node.rs` `DISCOVERY_EVERY` |
| N7 | 连接码 `rc1…`：Base58（无 0、O、I、l，双击可整段选中）+ 4 字节 BLAKE3 校验；内含对方公钥、8 字节一次性令牌、全部自建中转地址（最多 8 个，接收方同时尝试）或公共节点编号、最多 3 个直连地址；1 小时内单次有效 | Connection code `rc1…`: Base58 (no 0, O, I, l, so a double-click selects it all) + 4-byte BLAKE3 checksum; carries the peer's public key, an 8-byte one-time token, all private relay URLs (up to 8, tried at once) or the public relay number, and up to 3 direct addresses; single use, valid 1 hour | 8-byte token, ≤8 relay URLs, ≤3 addrs, 1 h | `v0.5.7:crates/rc-ident/src/conn_code.rs`, `lib.rs`, `text.rs` |
| N8 | 中转码 `rcr1…`：中转地址（最多 4 个，可同时列 IPv4 与 IPv6）+ 16 字节分组密钥 | Relay code `rcr1…`: relay URLs (up to 4, IPv4 + IPv6) + 16-byte group claim key | ≤4 URLs, 16 B key | `v0.5.7:crates/rc-ident/src/relay_code.rs` |

Connectivity matrix: section 3.1.

### 2.8 Self-hosted relay and multi-relay failover

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| R1 | 单 Docker 镜像 `ghcr.io/peteroooooooo/rc-relay:latest`，多架构 `linux/amd64` 与 `linux/arm64` | Single Docker image `ghcr.io/peteroooooooo/rc-relay:latest`, multi-arch `linux/amd64` + `linux/arm64` | 2 archs | README §5; `v0.5.7:apps/rc-relay/deploy/docker-compose.yml` |
| R2 | rc-relay 是私有中转，仅转发自有设备的端到端加密流量 | Private relay forwarding end-to-end encrypted traffic exclusively for your devices | | `main:apps/rc-relay/README.md` / `.en.md` |
| R3 | 成员：粘贴同一中转码的电脑，可互相转发；可建多个中转码分组，分组之间隔离。访客：成员上报的「我的电脑」「信任设备」和当前「临时设备」，只能与对应成员互转 | Members: PCs that claimed the same relay code; multiple isolated code groups. Guests: a member's My Devices, Trusted Devices and active Temporary Devices, relaying only with that member | | rc-relay README |
| R4 | 电脑端同时连着所有已配置的自建中转，连接码里发布全部中转地址；无活跃会话时中转保持静默，不占带宽 | PCs stay connected to all configured relays and advertise all of them in connection codes; relays stay idle with no active session | | README 网络连通能力 |
| R5 | 首选中转：主选断开或丢包 ≥ 20% 时约 2.5~3 秒切到备用，恢复稳定 30 秒后自动切回；与「只走中转」组合可锁定流量便于测试 | Primary relay: fails over within ~2.5–3 s if it breaks or loses ≥ 20% packets, switches back after 30 s stable; with Relay only it pins traffic for testing | 20%, 2.5–3 s, 30 s | README; `select.rs` `PRIMARY_BAD_LOSS 0.2`, `PRIMARY_BACK_AFTER 30 s` |
| R14 | **[new in v0.5.7]** 一台自建中转在中转码里列了多个地址（例如 IPv6 和 IPv4）时，电脑每 5 秒测一次各地址的往返，只经其中一个地址保持连接：当前地址不再回应时，下一轮测速就换到能通的地址；另一个地址更快时，连续两轮更快才换，避免来回切 | **[new in v0.5.7]** When a relay code lists several addresses for one relay (e.g. IPv6 and IPv4), the PC measures them every 5 s and stays connected through one: if the current address stops answering it moves to a working one at the next round; a faster address takes over only after winning two rounds in a row, so it does not flap | probe every 5 s, 3 s timeout, 2 wins | `v0.5.7:apps/remote-control/src/node.rs` `fallback_loop` (`RELAY_PROBE_EVERY`, `RELAY_PROBE_WAIT`), `relay_active`; commit `deb232f` |
| R6 | UDP 快速通道低延迟转发 QUIC，UDP 被屏蔽时自动回退 TCP（UDP 2.5 秒无回包即判死并改走 TCP） | UDP fast path forwards QUIC with low latency; automatic TCP fallback when UDP is blocked (UDP declared dead after 2.5 s without replies) | 2.5 s | README; `v0.5.7:vendor/iroh/PATCHES.md` (2026-11-29 rewrite), `vendor/iroh-relay/src/udp_relay.rs` |
| R7 | 端口（见 6.1 说明）：`7843/TCP`（HTTPS 中转与控制）、`7843/UDP`（UDP 数据通道，与 HTTPS 同端口）、`7842/UDP`（QUIC 地址探测 / 辅助打洞）。网站上建议写「放行 7843/TCP、7843/UDP、7842/UDP」 | Ports (see note 6.1): `7843/TCP` (HTTPS relay & control), `7843/UDP` (UDP data path, same port as HTTPS), `7842/UDP` (QUIC address discovery / hole-punch assist). Site should say "open 7843/TCP, 7843/UDP and 7842/UDP" | | `main:apps/rc-relay/README.md`; `v0.5.7:apps/rc-relay/src/config.rs`; `udp_relay.rs` |
| R8 | 默认零配置：自动探测公网 IP 并生成自签证书，地址与证书指纹编码进中转码；动态 IP 设 `RC_RELAY_PUBLIC`（Cloudflare 需仅 DNS 灰云）；可挂自定义 TLS 证书，`cert_mode = "Reloading"` 续期无需重启 | Zero config by default: detects public IPs, self-signed cert, address + cert fingerprint in the relay code; dynamic IP via `RC_RELAY_PUBLIC` (DNS-only gray cloud on Cloudflare); custom TLS with `cert_mode = "Reloading"` reloads certs without restart | | rc-relay README |
| R9 | 终端管理界面 `docker exec -it rc-relay ui`：管理分组与在线设备，移除设备或踢出访客 1 秒内生效；快捷键 `n` 新建码，`c` 复制码，`r` 改名，`d` 删除/踢出，`u` 撤回；`rc-relay ui --demo` 用模拟数据预览 | TUI `docker exec -it rc-relay ui`: manage groups and online devices; removing a member or kicking a guest takes effect within 1 s; keys `n` new, `c` copy, `r` rename, `d` delete/kick, `u` undo; `rc-relay ui --demo` previews with mock data | 1 s | rc-relay README; screenshot `research/assets/relay-tui.png` |
| R10 | 连接码令牌经中转核销后，授权与对应成员临时转发 10 分钟 | A consumed connection-code token authorizes 10 min of temporary relaying with that member | 10 min | rc-relay README HTTP API (`POST /rc/meet`) |
| R11 | 也可跑在家里的树莓派、Linux 开发板或小服务器上；家里有公网 IPv4 时对所有网络有效；只有 IPv6 时只能给同样有 IPv6 的外网设备中转（手机 4G/5G 几乎都有，校园网多数有，公司网绝大多数没有） | Can run on a home Raspberry Pi, Linux SBC or mini server; with public IPv4 it works for all networks; IPv6-only serves only IPv6 networks (mobile 4G/5G almost always, campus mostly, corporate mostly not) | | `main:docs/guides/home-relay.md` / `.en.md` |
| R12 | 也可源码编译并用 systemd 部署（`cargo build --release -p rc-relay`，`deploy/rc-relay.service`） | Also builds from source with systemd (`cargo build --release -p rc-relay`, `deploy/rc-relay.service`) | | rc-relay README |

docker-compose snippet: section 3.5.

### 2.9 Network doctor

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| G1 | **网络诊断**：部署中转前可先在 **「设置 → 网络诊断」**（或命令行运行 `remote-control doctor`）一键检查 IPv6、防火墙、代理网卡与中转连通性，支持一键修复与脱敏复制诊断报告。 | **Network Diagnostics**: Before deploying a relay, run **Settings → Network Diagnostics** (or `remote-control doctor`) to check IPv6, firewall rules, TUN adapters, and relay reachability, with one-click fixes and sanitized report export. | | README |
| G2 | 一键修复项：开启公网辅助连接、一键开启 IPv6、一键放行防火墙、跳转配置自建中转 | One-click fixes: Enable Public Assist, Enable IPv6, Allow in Firewall, Configure Private Relay | 4 fix actions | `v0.5.7:apps/remote-control/src/doctor.rs` `FixAction` |
| G3 | 检测内容含：NAT 类型（圆锥 / 对称）、IPv6 直连 / NAT66、Windows 防火墙、代理或 TUN 干扰、公网辅助节点 UDP 可达、局域网发现、自建中转延迟及失败原因（超时 / DNS / 证书 / 端口拒绝 / 不可达） | Checks include NAT type (cone/symmetric), IPv6 direct / NAT66, Windows Firewall, proxy/TUN interference, public assist relay over UDP, LAN discovery, private relay latency and failure reason (timeout / DNS / TLS / refused / unreachable) | | `doctor.rs` titles |
| G4 | 关闭公网辅助连接时，诊断不会联系公共节点 | With public assist off, diagnostics never contact public relays | | `doctor.rs` header |
| G5 | Android 与 iOS 端也有网络检测（iOS 为只读、可复制报告） | Android and iOS also have a network check (iOS read-only with copyable report) | | commit `2c8f283` (v0.3.8 Android doctor); iOS README |

### 2.10 Background service

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| S1 | 「设置 → 后台服务 → 安装」启用（需管理员权限） | Settings → Background Service → Install (admin) | | README §3 |
| S2 | 支持开机自启、关闭窗口后台常驻，以及锁屏 / 登录界面 / UAC 弹窗控制（锁屏控制仅对「我的设备」生效） | Auto-start at boot, background presence after closing the window, and control across the lock screen, sign-in screen and UAC prompts (lock-screen control only for My Devices) | | README §3 |
| S3 | 服务直接运行当前 `.exe`，配置与密钥保存在 `%APPDATA%\remote-control`；托盘右键「退出」停止服务并下线 | Runs the current `.exe`; keys/config in `%APPDATA%\remote-control`; tray → Exit stops and goes offline | | README §3 |
| S4 | 接通电源时阻止睡眠（屏幕照常变暗），主控连上时点亮屏幕；不改系统电源设置 | On AC power the PC does not sleep (screen still dims); a connecting viewer wakes the screen; no power settings changed | | `v0.5.7:apps/remote-control/src/power.rs`; `set awake` |
| S5 | `host` 命令：不开窗口，只在后台保持在线、等待被连 | `host`: stay online without the window | | README CLI table |

### 2.11 Updates

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| P1 | **极致轻量与无打扰更新**：Windows 单 `.exe` 约 20 MB，免安装即用；支持在「设置 → 检查更新」手动更新（GitHub + CNB 国内源），平时不弹提示。 | **Ultra-Lightweight & Quiet Updates**: ~20 MB single portable `.exe` on Windows; manual in-app update checks in **Settings** (GitHub & CNB mirrors) with zero background popups. | ~20 MB (README); v0.5.7 exe is 23,209,472 B = 23.2 MB, so the site shows the size from release data, never "约 20 MB" | README |
| P2 | 更新清单 `latest.json` 用 Ed25519 签名（签名覆盖版本号与 SHA-256），下载后校验 SHA-256，只接受 HTTPS 下载地址；同时向 CNB 与 GitHub 请求清单，谁先返回用谁 | The `latest.json` manifest is Ed25519-signed (over version + SHA-256); the download is SHA-256-checked; HTTPS URLs only; CNB and GitHub manifests are fetched in parallel, first valid wins | 64-byte signature, 32-byte key | `v0.5.7:apps/remote-control/src/update.rs` |
| P3 | 命令行 `remote-control update`（`--check` 只检查，`-y` 免确认） | CLI `remote-control update` (`--check`, `-y`) | | `update.rs` `UpdateArgs` |
| P4 | Android：齿轮 →「检查更新」；iOS：侧载版不能自装 IPA，检查更新会在 Safari 打开 Release 页 | Android: gear → Check for updates; iOS: sideloaded builds cannot self-install, the check opens the Release page in Safari | | android guide; iOS README |

### 2.12 Batch deploy and CLI config

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| B1 | `remote-control set` 改的就是设置页里的各项，适合写进 `.bat` 或交给批量下发工具 | `remote-control set` changes the Settings page's options, for `.bat` files and deployment tools | 9 settings | README §6 |
| B2 | 所有机器用同一个中转码即可，中转面板里每台单独列出；电脑名不好认时加 `name 财务-01` | Every PC can use the same relay code; the relay lists each one; add `name Finance-01` | | README §6 |
| B3 | 只改写出的项，其余不变；软件开着时立即生效；任何一项写错都不做改动并返回非 0 退出码 | Only given settings change; a running lobby/service applies them at once; any wrong value → nothing changes, non-zero exit | | README §6 |
| B4 | 「只被控」会隐藏粘贴连接码、控制、终端和 AI 集成；只能用命令开关 | Host Only hides pasting codes, Control, Terminal and AI Integration; command line only | | README §6 |

`set` table and deploy.bat: sections 3.4 and 3.6.

### 2.13 Security and privacy model

| # | zh | en | Numbers | Source |
|---|---|---|---|---|
| X1 | 免账号：本地密钥 + 连接码 | No account: local keys + connection codes | | README comparison |
| X2 | 每台电脑一把设备密钥（iroh / Ed25519），存于 `%APPDATA%\remote-control`；会话窗口用临时密钥，并出示由设备密钥签名的 `rcd1…` 设备证明（Ed25519，有效期 12 小时） | One device key per PC (iroh, Ed25519) in `%APPDATA%\remote-control`; session windows use an ephemeral key plus an `rcd1…` device proof signed by the device key (Ed25519, 12 h) | 12 h | `v0.5.7:apps/remote-control/src/ident.rs`, `crates/rc-ident/src/proof.rs` |
| X3 | 公共节点只交换地址，画面与键鼠从不经过公共节点 | Public nodes only exchange addresses; video and input never pass through them | | README; `host.rs` |
| X4 | 自建中转只转发端到端加密流量 | Private relays forward only end-to-end encrypted traffic | | rc-relay README |
| X5 | 设备分三级：临时设备（每次需对方允许）、信任设备（「记住」后互存）、我的设备（免确认直连；锁屏控制与 AI 免确认仅限此级） | Three device tiers: Temporary (approve each time), Trusted (remembered), My Devices (prompt-free; lock-screen control and prompt-free AI only here) | | README §1, §3, §4 |
| X6 | 连接码单次有效、1 小时过期；被控端确认弹窗按回车不放行，倒计时到期即拒绝 | Codes are single-use and expire in 1 h; consent popup ignores Enter and refuses on timeout | 1 h | README; `consent.rs` |
| X7 | 网络诊断报告可脱敏复制 | Diagnostic reports export sanitized | | README |
| X8 | 开源，AGPL-3.0 许可证 | Open source, AGPL-3.0 | | `main:LICENSE`; README footer; commit `e68c36e` (2026-11-28) |

---

## 3. Verbatim tables and snippets

### 3.1 Network connectivity matrix

zh (`main:README.md` 网络连通能力):

| 网络环境 | 连接方式 |
|---|---|
| 同一局域网 / Wi-Fi | 局域网直连（1~5 ms） |
| 两端均有 IPv6 | IPv6 直连 |
| 任一端有公网 IP | 直连 |
| 普通家用宽带 ↔ 普通家用宽带 | NAT 打洞直连 |
| EasyTier / Tailscale 等虚拟局域网 | 经虚拟网卡直连 |
| 两端均为严格公司 / 校园网（对称 NAT） | **需自建中转** |
| 防火墙屏蔽所有 UDP | **需自建中转**（自动走 TCP） |

en (`main:README.en.md` Network Connectivity):

| Network Environment | Connection Method |
|---|---|
| Same LAN / Wi-Fi | Direct LAN (1–5 ms) |
| Both ends have IPv6 | Direct IPv6 |
| Either end has a public IP | Direct |
| Home broadband ↔ Home broadband | Direct NAT hole-punching |
| EasyTier / Tailscale / virtual LAN | Direct over virtual adapter |
| Both ends on strict corporate / campus symmetric NAT | **Requires private relay** |
| Firewall blocks all UDP | **Requires private relay** (via TCP) |

### 3.2 Comparison table (verbatim)

zh (`main:README.md` 与同类工具对比):

| | Remote Control | RustDesk | ToDesk / 向日葵 |
|---|---|---|---|
| **AI Agent / CLI** | 原生内置 `devices` / `shell` / `exec` / `cp` 与 Skill | 无内置远程终端 / AI Skill | 无内置远程终端 / AI Skill |
| **账号** | 不需要，本地密钥 + 连接码 | 不需要，ID + 密码 | 主控 / 无人值守需注册登录 |
| **形态** | 单 `.exe` 免装即用（可选装后台服务） | 安装包 / 便携版（可选装后台服务） | 安装包 / 绿色版 |
| **连接与中转** | 优先直连，公共节点仅协助打洞不转画面；打不通时走自建中转 | 优先直连，打不通时走免费公共中转或自建 `hbbs`+`hbbr` | 厂商服务器调度与中转，免费版有限制 |
| **平台** | Windows 10/11 被控与主控；Android 10+ 主控 | 全平台（桌面 + 移动） | 全平台（桌面 + 移动） |

en (`main:README.en.md` Comparison):

| | Remote Control | RustDesk | ToDesk / Sunlogin |
|---|---|---|---|
| **AI Agent / CLI** | Native `devices` / `shell` / `exec` / `cp` and Skill | No built-in remote shell / AI Skill | No built-in remote shell / AI Skill |
| **Account** | None; local keys + connection codes | None; ID + password | Account required for controller / unattended access |
| **Distribution** | Single portable `.exe` (optional background service) | Installer / portable (optional background service) | Installer / portable |
| **Connection & Relay** | Direct P2P first; public nodes never relay video; self-host relay if P2P fails | Direct P2P first; falls back to free public relays or self-hosted `hbbs+hbbr` | Vendor-routed relays; free tier has limits |
| **Platform** | Windows 10/11 (host and controller); Android 10+ (controller) | Cross-platform (desktop + mobile) | Cross-platform (desktop + mobile) |

Note: the README table predates the iOS prerelease. If the site adds iOS to the Platform row, mark it as a separate prerelease line (e.g. "iOS / iPadOS 16+ 主控（预发布）" / "iOS / iPadOS 16+ controller (prerelease)") and say the table is adapted from the README. In English the vendor is "Sunlogin" (README en) for 向日葵.

### 3.3 CLI commands

Examples (zh comments / en comments):

```powershell
remote-control devices                          # 查看在线设备 / List online devices
remote-control shell laptop                     # 进入远程交互式 PowerShell / Interactive remote PowerShell
remote-control exec laptop "git status"         # 执行远程命令 / Run a remote command
remote-control exec laptop --cwd D:\proj "git status"
remote-control cp .\report.pdf laptop:Desktop   # 上传文件或文件夹（参数对调即为下载）/ Upload file/folder (reverse args to download)
```

| 命令 / Command | 作用 | What it does |
|---|---|---|
| `remote-control` | 打开大厅窗口（不带命令时） | Open the lobby window (no command) |
| `devices` | 列出设备及在线状态 | List devices and whether they are online |
| `shell <设备>` / `shell <device>` | 进入远程交互式 PowerShell | Interactive remote PowerShell |
| `exec <设备> "<命令>"` / `exec <device> "<command>"` | 在远程执行一条命令并返回结果 | Run one command remotely and return its output |
| `cp <源> <目标>` / `cp <from> <to>` | 传文件或文件夹，远程一侧写成 `设备:路径` | Copy files or folders; write the remote side as `device:path` |
| `set <设置> <值> …` / `set <setting> <value> …` | 改设置 | Change settings |
| `install-service` / `uninstall-service` | 安装 / 卸载后台服务（需管理员） | Install / remove the background service (admin) |
| `service-status` | 查看后台服务是否在运行 | Show whether the background service is running |
| `doctor` | 诊断网络连通性、IPv6、防火墙与中转状态 | Diagnose network connectivity, IPv6, firewall, and relay status |
| `update` | 检查并安装新版本 | Check for and install a new version |
| `id` | 显示本机设备 ID | Show this device's ID |
| `host` | 不开窗口，只在后台保持在线、等待被连 | Stay online without the window, waiting to be connected to |

`remote-control <命令> --help` / `remote-control <command> --help` shows each command's options. Source: README §4.

### 3.4 `set` settings

```powershell
remote-control set relay rcr1… public off host-only on   # 加入自建中转、关闭公网辅助、只被控 / Join a private relay, turn off public assist, host only
remote-control set relay rcr1A… relay rcr1B…             # 多个中转 / Multiple relays: auto-picks the fastest relay, or set an optional primary in Settings
remote-control install-service                           # 安装后台服务（需管理员）/ Install the background service (admin)
```

| 设置 / Setting | 值 | Value | 对应界面里的 | In the window |
|---|---|---|---|---|
| `relay` | 中转码 `rcr1…` | relay code `rcr1…` | 自建中转 | Private Relays |
| `public` | `on` / `off` | `on` / `off` | 公网辅助连接 | Public Relay Assist |
| `lan` | `on` / `off` | `on` / `off` | 局域网发现 | LAN Discovery |
| `name` | 名称，写 `""` 表示用计算机名 | a name; `""` for the computer name | 设备名称 | Device Name |
| `language` | `auto` / `zh` / `en` | `auto` / `zh` / `en` | 语言 | Language |
| `boot` | `on` / `off` | `on` / `off` | 开机自启（需后台服务） | Start with Windows (background service) |
| `lock` | `on` / `off` | `on` / `off` | 允许锁屏控制（需后台服务） | Allow Lock Screen Control (background service) |
| `awake` | `on` / `off` | `on` / `off` | 接通电源时阻止睡眠（需后台服务） | Keep Awake on AC Power (background service) |
| `host-only` | `on` / `off` | `on` / `off` | 只被控（界面里没有，只能用命令改） | Host Only (not in the window; command line only) |

Source: README §6; validated in `v0.5.7:apps/remote-control/src/cli.rs` `set_requests` (same 9 keys).

### 3.5 docker-compose (README §5, identical in `apps/rc-relay/deploy/docker-compose.yml` minus comments)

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

Steps (README §5): 1) open the ports (see R7 / 6.1); 2) copy the relay code from `docker logs rc-relay` or `docker exec -it rc-relay ui`, paste into 「设置 → 自建中转」 / **Settings → Private Relays** on each PC; 3) `docker exec -it rc-relay ui` opens the TUI.

Dynamic IP / domain variant adds (home-relay guide):

```yaml
    environment:
      RC_RELAY_PUBLIC: "relay.example.com"
```

### 3.6 Batch deploy .bat

zh file name `部署.bat`, en file name `deploy.bat`; same content:

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on
"%~dp0remote-control.exe" install-service
pause
```

- zh: `%~dp0` 是 `.bat` 所在的文件夹，解压到哪里都能找到 exe。第二行安装后台服务（锁屏、登录界面、UAC 弹窗时也能连），需要右键「以管理员身份运行」，且要用这台电脑平时登录的账号。不需要后台服务就删掉这一行，直接双击即可。
- en: `%~dp0` is the folder the `.bat` is in, so it finds the exe wherever the zip is extracted. The second line installs the background service (reachable on the lock and login screens and UAC prompts). It needs **Run as administrator**, from the account that normally uses the PC. Without the service, delete that line and just double-click.

Packaging (README §6): put the `.bat` next to `remote-control.exe`, zip it, fill in the relay code, have each PC double-click.

### 3.7 Android gestures (`main:docs/guides/android.md` / `.en.md`)

Full-screen capsule:

| 按钮 | 作用 | Action |
|---|---|---|
| ← | 回到主页 | Back to the home page |
| 触控板 / 直触 | 切换两种触控模式 | Switch between trackpad mode and direct-touch mode |
| `1.0×` | 当前缩放倍数，放大后出现，点一下恢复原大小 | Current zoom; appears when zoomed, tap to reset |
| ⌨ | 打开快捷键栏和输入框，不自动弹出手机输入法；打字时左右轮盘保持可见 | Opens the shortcut bar and input box without popping up the phone IME; both wheels stay visible |
| ⟳ | 切换横竖屏 | Rotate between landscape and portrait |
| `…` | 连接信息（延迟、帧率、直连/中转）、画质（分辨率 / 帧率 / 码率上限）、「只走中转」、「显示帧率与延迟」 | Connection stats (latency, fps, Direct/Relay), quality (resolution / fps / bitrate cap), relay-only, "Show FPS & latency" |

Trackpad mode (触控板模式) — phone screen works like a laptop trackpad, moves a cursor; for precise clicks and dragging windows:

| 手势 | 效果 | Gesture | Result |
|---|---|---|---|
| 单指滑动 | 移动光标（松手即停，无惯性甩尾） | One-finger slide | Move the cursor (stops on lift, no inertial glide) |
| 单指轻点 | 左键单击 | One-finger tap | Left click |
| 双击抬手（快点两下并松开） | 左键双击 | Double-tap and lift | Left double-click |
| 双击不抬手拖动（点一下后立刻按住拖） | 按住左键拖动（不会误触发双击） | Tap, then immediately press and drag | Left-button drag (no accidental double-click) |
| 单指长按 0.35 秒后松开 | 右键单击（专职右键，不兼拖拽） | One-finger hold 0.35 s, then lift | Right click (never drags) |
| 双指轻点 | 右键单击 | Two-finger tap | Right click |
| 双指平行滑动（上下 / 左右，无论是否放大） | 滚动电脑页面 | Two-finger parallel slide (even when zoomed) | Scroll the PC page |
| 双指张开 / 捏合 | 缩放手机画布 | Two-finger spread / pinch | Zoom the local canvas |
| 三指轻点 | 打开 / 收起键盘快捷栏 | Three-finger tap | Show / hide the keyboard shortcut bar |

- 右下角滚动轮盘：轻点逐格滚、按住连续滚，不和双指缩放冲突 / Bottom-right scroll wheel: tap for one notch, hold for continuous scroll, no conflict with pinch.
- 放大后左下角移动轮盘：推动轮盘平移画面，光标固定不动 / Bottom-left pan wheel (zoomed): pans the viewport while the cursor stays anchored.

Direct-touch mode (直触模式) — finger lands where it touches, like a touchscreen laptop; for large buttons and browsing:

| 手势 | 效果 | Gesture | Result |
|---|---|---|---|
| 单指轻点 | 在手指位置左键单击 | One-finger tap | Left click at finger position |
| 单指按住直接拖 | 立即按住左键拖动（无需长按等待，拖到边缘自动滚动视野） | One-finger press and drag | Immediate left-button drag (no hold delay; auto-pans near edges) |
| 单指长按 0.35 秒后松开 / 双指轻点 | 右键单击（双指轻点作用在两指中点） | Hold 0.35 s then lift / Two-finger tap | Right click (two-finger tap at the midpoint) |
| 双指平行滑动（上下 / 左右，无论是否放大） | 滚动电脑页面（自动对齐两指中点所在窗口） | Two-finger parallel slide (even when zoomed) | Scroll the PC page (window at the midpoint) |
| 双指张开 / 捏合 | 缩放手机画布 | Two-finger spread / pinch | Zoom the local canvas |
| 三指轻点 | 打开 / 收起键盘快捷栏 | Three-finger tap | Show / hide the keyboard shortcut bar |

Tap feedback circles: 白色波纹 = 左键单击 / White ripple = left click; 黄色波纹 = 右键 / 长按到位 / Yellow ripple = right click / long-press ready.

Keyboard: text goes through a draft box + `Send` (`↵` sends Enter; empty box passes Backspace/Enter through); quick shortcuts `Copy` `Paste` `Undo` `All`; full PC keyboard; sticky modifiers (tap = next key, double-tap = hold, tap again = release).

---

## 4. Downloads

| Platform | Asset | Bytes | Display size | Requirements | Release |
|---|---|---|---|---|---|
| Windows (host + controller) | `remote-control.exe` | 23,209,472 | 23.2 MB (22.1 MiB); README prose still "约 20 MB / ~20 MB" | Windows 10/11; single portable exe, no installer. Hardware H.264/HEVC encoder preferred; since v0.5.7 it falls back to another GPU's encoder or Windows' software H.264 encoder (D4a) | `v0.5.7`, 2026-12-01 (UTC 10:06), Latest |
| Android (controller) | `remote-control.apk` | 7,414,956 | 7.4 MB (7.1 MiB); README prose still "约 5.2 MB / ~5.2 MB" | Android 10+ (API 29), arm64-v8a only | `v0.5.7` (versionCode 5007) |
| iOS / iPadOS (controller) | `remote-control.ipa` | 5,599,337 | 5.6 MB (5.3 MiB) | iOS / iPadOS 16.0+, iPhone and iPad, arm64; **unsigned**, must be signed and sideloaded | `ios-v0.4.2`, 2026-11-30 (UTC 15:48), **Pre-release** |
| Update manifest | `latest.json` | 837 | n/a | consumed by the app | `v0.5.7` |
| Relay server | Docker image `ghcr.io/peteroooooooo/rc-relay:latest` | n/a | n/a | Linux amd64 / arm64, Docker; ports 7843/TCP, 7843/UDP, 7842/UDP | GHCR |

Size note: the README's "约 20 MB" and "约 5.2 MB" no longer match (v0.5.7: 23.2 MB exe, 7.4 MB APK; the APK grew with the audio and virtual display code). Show sizes only from release data (`formatSize`, decimal MB, one decimal: 23.2 / 7.4 / 5.6). Do not write "约 20 MB" or "5.2 MB" anywhere; in prose say "单个 exe" / "one portable exe" without a number, or fill `{size}` from release data.

Android-only line: `android-v0.3.10` (2026-11-27, APK 5,875,896 B) is older than the APK in `v0.5.7`; do not link it as the current Android download.

URLs:

- Repo: https://github.com/Peteroooooooo/remote-control
- Releases: https://github.com/Peteroooooooo/remote-control/releases
- Latest Windows exe: https://github.com/Peteroooooooo/remote-control/releases/latest/download/remote-control.exe (pinned: `.../releases/download/v0.5.7/remote-control.exe`)
- Latest APK: https://github.com/Peteroooooooo/remote-control/releases/latest/download/remote-control.apk (pinned: `.../releases/download/v0.5.7/remote-control.apk`)
- iOS IPA (prerelease, GitHub `latest` skips prereleases, so pin the tag): https://github.com/Peteroooooooo/remote-control/releases/download/ios-v0.4.2/remote-control.ipa ; release page https://github.com/Peteroooooooo/remote-control/releases/tag/ios-v0.4.2
- CNB mirror (国内镜像) releases: https://cnb.cool/peteroooooooo/remote-control/-/releases
- CNB direct files (from `latest.json`): https://cnb.cool/peteroooooooo/remote-control/-/releases/download/v0.5.7/remote-control.exe , https://cnb.cool/peteroooooooo/remote-control/-/releases/download/v0.5.7/remote-control.apk ; manifest https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/latest.json (HTTP 200 on 2026-12-01). No iOS IPA on CNB is documented.
- Manifest on GitHub: https://github.com/Peteroooooooo/remote-control/releases/latest/download/latest.json (v0.5.7: exe SHA-256 `360e9dee…414cdcd`, APK SHA-256 `1ce001c8…2d2db19`, size and mirror URLs; usable at build time to render version, sizes and checksums)
- Online demo: https://peteroooooooo.github.io/remote-control/?lang=zh , https://peteroooooooo.github.io/remote-control/?lang=en (local copy `research/assets/index.html`)
- Android guide: https://github.com/Peteroooooooo/remote-control/blob/main/docs/guides/android.md (.en.md)
- Home relay guide: https://github.com/Peteroooooooo/remote-control/blob/main/docs/guides/home-relay.md (.en.md)
- Relay docs: https://github.com/Peteroooooooo/remote-control/blob/main/apps/rc-relay/README.md (README.en.md)
- License: AGPL-3.0, https://github.com/Peteroooooooo/remote-control/blob/main/LICENSE
- Community: LINUX DO https://linux.do (linked from the zh README only: 社区交流：LINUX DO)

iOS install steps (iOS README "Installing without a Mac"): sign the unsigned IPA with a free Apple ID using Sideloadly or AltStore (Windows or macOS), install over USB; the signature lasts 7 days and must be renewed; a paid Apple Developer account removes the 7-day limit and allows TestFlight. HANDOFF adds: enable Developer Mode on the device and trust the developer certificate.

Repo metadata (volatile; fetch at build time or omit): 37 stars, 9 forks on 2026-12-01. Release history: first release `v0.1.0` on 2026-11-18; 32 releases total by 2026-12-01 (23 Windows/Android `v*`, 7 `ios-v*` prereleases, 2 `android-v*`).

Screenshots available (upstream `docs/images/`, copied to `research/assets/`): `lobby-devices.png` (zh lobby), `lobby-devices-en.png` (en lobby), `android-hub.jpg` (landscape Android PC hub), `relay-tui.png` (relay TUI). No iOS screenshot exists upstream.

---

## 5. Things the site must NOT claim

1. **No macOS or Linux host, and no macOS/Linux controller.** Windows 10/11 is the only desktop platform (host and controller). Linux appears only as the relay server OS.
2. **Phones and tablets are controllers only.** Android and iOS devices cannot be controlled.
3. **iOS is a prerelease, unsigned IPA.** It is not on the App Store or TestFlight; it needs sideloading (free Apple ID signature lasts 7 days). Do not show App Store badges. Do not call it "stable" or "official app store release". The HANDOFF notes 0.2.0/0.3.0 were not tested on a real iPad; avoid "tested on all iPads" type claims.
4. **[v0.5.7] No audio on iOS.** Since v0.5.7 the Windows viewer and the Android controller play the PC's sound (U6–U8); the iOS prerelease (ios-v0.4.2) has none ("iOS has no audio yet"). Do not say "phones have audio" without naming Android, and do not say audio is Windows-only any more.
5. **Mobile apps have no terminal, `exec`, `cp`, AI Skill, or file/clipboard sync.** These are Windows CLI / Windows viewer features. Android uses the local clipboard only to paste connection codes and copy the network report; nothing syncs with the PC clipboard. (Android does have audio and virtual display control since v0.5.7; iOS has neither.)
6. **AI Skill targets Claude Code and Codex only**, and it operates **Windows** PCs. Do not list other agents (Cursor, Copilot, etc.) or say it controls phones.
7. **Not account-free in the sense of "no keys"**: say "no account"; trust is by local keys and codes. Do not claim "zero-knowledge" or name a specific cipher suite as the project's own claim. "End-to-end encrypted" is stated by the relay README; the transport is iroh QUIC. TLS 1.3 is iroh's design, not stated in this repo's docs; if used, attribute it to iroh.
8. **Public iroh nodes are not "no third party at all"**: by default public iroh nodes help exchange addresses (can be turned off). Say they never carry video or input, not that no external server is contacted.
9. **Strict symmetric NAT on both ends and UDP-blocked networks need a self-hosted relay.** Do not claim "connects anywhere without setup" or "100% hole-punching success".
10. **No vendor-hosted relay service, no cloud account, no web console, no SLA, no paid tier.** Relays are self-hosted.
11. **No gamepad passthrough and no HDR streaming.** HDR displays are tone-mapped to SDR. An earlier README said it is not meant for professional game streaming with gamepad/HDR and recommended Moonlight + Sunshine (commit `61372cd`, later removed). Do not market it as a game-streaming tool.
12. **144 fps is the menu maximum**, not a guaranteed rate; auto fps follows the viewer screen's refresh rate. "1–5 ms" applies to the same LAN only. 11 ms Present-to-screen is one developer measurement on a 120 Hz laptop.
13. **[v0.5.7] Software encoding is a narrow fallback.** Since v0.5.7 (`e414cae`) a host whose GPU encoder cannot be opened tries another GPU's hardware encoder, then Windows' built-in software H.264 encoder (D4a). Allowed: "falls back to another GPU's encoder, then to Windows' software H.264 encoder". Not allowed: "works without a GPU", "no GPU needed", "GPU-less VMs/servers", any performance claim for the software path (fps, latency, CPU use: none is stated upstream), or that sharp text (4:4:4) works in software. Hardware HEVC/H.264 is still the normal path; keep "硬件编解码" as the headline mechanism.
14. **[v0.5.7] Virtual displays: say exactly what ships.** They exist on the Windows host only (Settings → Virtual Displays, `remote-control vdisplay`, the viewer's display menu, and the Android controller's menu; section 2.2a). Limits: up to 4, 1280×720–3840×2160, 60–240 Hz; the driver install needs admin rights or the background service. Using another device as a side screen is the app's own wording (V1): the controller (Windows viewer or Android) shows the PC's virtual display like any other host display. No iOS support. Still not shipped: 10-finger multi-touch (do not advertise multi-touch). Nothing on `main` is unreleased now (`main` = `v0.5.7`).
15. **Lock-screen / login-screen / UAC control and Ctrl+Alt+Del need the background service** (admin install), and lock-screen control applies only to My Devices.
16. **No auto-update in the background.** Updates are manual ("平时不弹提示"). iOS cannot self-update.
17. **Not on PATH, no installer, no MSI/winget/Chocolatey/Microsoft Store/Google Play/F-Droid listing.** Distribution is GitHub Releases + CNB mirror.
18. **Android: arm64 only** (no 32-bit ARM, no x86 builds); Android 10+. **App UIs on Android and iOS are Chinese only**; only the Windows app, relay TUI, docs and demo have English.
19. **No user counts, testimonials, awards, press quotes, benchmarks vs competitors** beyond the README comparison table. The comparison table is the README's own wording; do not add rows or claims about RustDesk / ToDesk / Sunlogin beyond it.
20. **The online demo is a web mock-up of the lobby**, not a live remote session. Label it as interactive preview (网页交互预览). Its host-speaker chips predate v0.5.7's slider (X9).
21. **Codes:** connection codes are single-use and expire after 1 hour; do not describe them as permanent IDs. Device IDs are shown by `remote-control id`.
22. **License is AGPL-3.0** (switched 2026-11-28). Do not write MIT/Apache or "free for any commercial use without conditions".
23. **Relay ports:** do not repeat only "7842/UDP fast path + 7843/TCP" from the main README without also listing 7843/UDP (see 6.1).
24. **[v0.5.7] Sizes and versions come from release data.** Never hard-code "约 20 MB", "~20 MB", "5.2 MB", "20.8 MB", "5.4 MB" or a version number in copy; use `{size}` / `{version}` filled from `release` (FALLBACK = v0.5.7: 23.2 MB exe, 7.4 MB APK, 5.6 MB IPA).

---

## 6. Notes for copywriters

### 6.1 Relay port discrepancy

- `main:README.md` / `README.en.md`: "UDP 快速通道（`7842/UDP`），被屏蔽时自动回退 `7843/TCP`" and setup step "放行 `7843/TCP` 和 `7842/UDP`".
- `main:apps/rc-relay/README.md` and source: `7843/TCP` + `7843/UDP` = relay & control with UDP data acceleration on the same port (`vendor/iroh-relay/src/udp_relay.rs`: "forward datagrams over UDP on the same port"); `7842/UDP` = QUIC address discovery / hole-punch assist (`apps/rc-relay/src/config.rs` `quic_bind_addr = "[::]:7842"  # QUIC address discovery`). The compose file's non-host mapping is `7843:7843/tcp`, `7843:7843/udp`, `7842:7842/udp`.
- Site wording: 「服务器放行 7843/TCP、7843/UDP 和 7842/UDP」 / "Open 7843/TCP, 7843/UDP and 7842/UDP". When describing the fast path, say "UDP fast path with automatic TCP fallback" without pinning it to 7842.

### 6.2 Terms (use one per concept)

| Concept | zh | en |
|---|---|---|
| Lobby window | 大厅 | lobby |
| Device tiers | 临时设备 / 信任设备 / 我的设备 | Temporary Devices / Trusted Devices / My Devices |
| Connection code | 连接码 (`rc1…`) | connection code (`rc1…`) |
| Relay code | 中转码 (`rcr1…`) | relay code (`rcr1…`) |
| Private relay | 自建中转 | private relay (README also says self-hosted relay) |
| Public assist | 公网辅助连接 | Public Relay Assist |
| Primary relay | 首选中转 | primary relay |
| Relay only | 只走中转 | Relay only |
| Host only | 只被控 | Host Only |
| Network doctor | 网络诊断（Windows）/ 网络检测（移动端） | Network Diagnostics / network check |
| Background service | 后台服务 | background service |
| Android hub | 电脑导播台 | PC Hub |
| Sharp text | 文字清晰模式（4:4:4） | 4:4:4 crisp text mode |

### 6.3 Timeline of notable capabilities (from `git log upstream/main`)

- 2026-11-18 `v0.1.0`; relay groups, guest isolation, instant kick sync, background service running the opened exe with data in AppData.
- 2026-11-19 file/folder clipboard; per-device picture menu (resolution, fps, bitrate, sharp text).
- 2026-11-22 English localization; dual-source manual self-update (GitHub + CNB); D3D11 lobby host.
- 2026-11-24/25 probe-based rate control, relay-only route, `set` command, host-only, deploy.bat docs.
- 2026-11-26 `v0.3.5` audio RED, input stall guard, HDR tone mapping, multi-relay fix.
- 2026-11-27 Android controller app (`v0.3.6`), network doctor (`v0.3.8`).
- 2026-11-28 `v0.5.0` lobby polish, smaller Windows binary, AGPL-3.0; first iOS prerelease `ios-v0.1.0`.
- 2026-11-29 `v0.5.5` network/relay overhaul, Android background keep-alive and touchpad gestures; `v0.5.6` Android networking aligned with Windows.
- 2026-11-30 iOS `ios-v0.4.0`–`0.4.2` (Android v0.5.6 parity, Pencil tilt, rotation layout).
- 2026-12-01 `v0.5.7`: virtual displays with bundled SudoVDA driver (Windows host; Windows and Android controllers), Android audio playback and audio menu, host speaker 0–100% volume slider, encoder fallbacks (other GPU, then software H.264), relay address failover for multi-address relays, path selection keeps a loaded direct path (N20) and remembers loss (N21), FEC cap 100%, shared BBR congestion control on Android, many Android and session fixes.

---

## 7. Source-verified additions (design lead, 2026-12-01)

Every row below was read at `tags/v0.5.6` and re-read at `tags/v0.5.7` (or the named tag/file) with
`git -C /d/AI/github/remote-control-ios show tags/v0.5.7:<path>`; changed rows carry **[v0.5.7]**. They back the simulators,
transcripts and copy in `DESIGN.md`. Strings in backticks are verbatim (Rust escapes removed).

### 7.1 Path selection and session timing

| # | Fact | Numbers | Source |
|---|---|---|---|
| N9 | Score = RTT × (1 + 10 × loss); loss is measured over the last 4 s and only counts once at least 20 packets were sent in that window (fewer packets: loss counts as 0) | `LOSS_WEIGHT 10`, `WINDOW 4 s`, `WINDOW_SAMPLE 20` | `crates/rc-proto/src/select.rs` |
| N10 | A session path that received nothing for 1.5 s is stale (8 s outside sessions); a stale path is taken only when nothing else is open | `STALE_AFTER_SESSION 1.5 s`, `STALE_AFTER 8 s` | `select.rs` |
| N11 | `clearly_better(a, b)`: a + max(10% × b, 5 ms) < b. The current path is kept unless another is clearly better; a direct path replaces a relay unless the relay is clearly better than it ("about as good: direct"). **[v0.5.7]** When the current path is direct and the best other is a relay, `relay_beats_direct` (N20) is used instead of `clearly_better` | `SWITCH_SHARE 0.10`, `SWITCH_MIN 5 ms` | `select.rs` `clearly_better`, `relay_beats_direct`, `choose` |
| N12 | Module doc: "direct paths win when about as good; public relays never carry data while anything else is open. A primary relay, if set, carries the data whenever a relay does, while it works; when it fails the best other relay takes over, and the primary comes back after working again for 30 s." The primary counts as failed at ≥ 20% loss in the window or when stale | `PRIMARY_BAD_LOSS 0.2`, `PRIMARY_BACK_AFTER 30 s` | `select.rs` |
| N13 | **[v0.5.7]** Nine unit tests in `select.rs`: seven on `choose` (`the_better_path_wins_whatever_its_kind`, `about_as_good_goes_direct_and_otherwise_stays`, `a_loaded_direct_path_is_not_left_for_a_slightly_faster_relay` [new], `a_public_relay_only_while_nothing_else_is_open`, `without_a_primary_the_best_relay_wins`, `a_dead_path_loses_to_a_live_one`, `the_primary_relay_carries_the_data_while_it_works`), `sparse_pings_decay_loss_instead_of_ping_ponging_at_5s` [new, N21] and `duplicate_four_tuple_prefers_active_session_over_idle_lobby` [new; merges two connections on one network path, e.g. Android's lobby and session sharing an endpoint]. The site's TS port reruns the seven `choose` tests and the decay test (8); the merge test has no counterpart in the lab | 9 tests (v0.5.6: 6) | `select.rs` `mod tests` |
| N14 | Session connections (ALPN `rc/desktop/3`): every path, direct and relay, is pinged every 500 ms; direct-path idle timeout 2 s; a session path with no packets for 2 s is closed while another path receives (`DEAD_PATH_AFTER`); the selector is asked again every 1 s (`RESELECT_INTERVAL`); hole punching retries every 5 s and a recovered direct path takes over again by the normal rules; a relay that went dark is left within about 2.5 s. Lobby connections (`rc/meet/1`) are not pinged this way | 500 ms, 2 s, 2 s, 1 s, 5 s, ~2.5 s | `vendor/iroh/PATCHES.md` (rows for `set_fast_failover_alpns`, 2026-11-29 reselect) |
| N15 | Host side: if only a public-relay path is left, the picture pauses; the session ends unless another path returns within 10 s | `PAUSE_LIMIT 10 s` | `apps/remote-control/src/host.rs` |
| N16 | LAN discovery: UDP packets `RCD1` on port 47821, broadcast to 255.255.255.255 plus subnet broadcasts | 47821 | `crates/rc-proto/src/discovery.rs` |
| N20 | **[new in v0.5.7]** `relay_beats_direct(a, b)`: a + max(35% × b, 30 ms) < b. Leaving a direct path that carries the data for a relay takes this larger margin, because the loaded direct path's round trip includes the sender's own video queue and an idle relay's does not (source comment: a LAN relay at 2 ms took a Wi-Fi direct path at 10–22 ms, and each switch restarted the rate from 8 Mbps). Test: 18 ms direct stays against a 2 ms relay; 80 ms direct is left for it; from a 20 ms relay, an 18 ms direct is taken (about as good) | `DIRECT_TO_RELAY_SHARE 0.35`, `DIRECT_TO_RELAY_MIN 30 ms` | `v0.5.7:crates/rc-proto/src/select.rs` |
| N21 | **[new in v0.5.7]** Loss memory: with fewer than 20 packets in the 4 s window (a path that only gets pings, e.g. after the data left it), its last loss measured with ≥ 20 packets is kept and halves every 15 s (below 0.1% it counts as 0); if at least 4 packets were sent in the window and some were lost, that ping loss counts when higher. So a lossy path is not retaken every few seconds, and a primary relay that keeps losing pings stays failed (in v0.5.6 such a path's loss counted as 0 and the primary was retried every 30 s) | `LOSS_DECAY_HALF_LIFE_SECS 15`, `LOSS_FLOOR 0.001`, `d_sent >= 4` | `v0.5.7:crates/rc-proto/src/select.rs` `Track::record` |
| N22 | **[v0.5.7]** The selector takes the remote device from iroh's selection context instead of from a relay path, so the primary relay's 30 s hold-off also applies when only direct or public paths are left after its path closed | | `select.rs` `Prefer::select`; `vendor/iroh/PATCHES.md` (2026-12-01 row ③) |
| R13 | Relay UDP fast path (2026-11-29 rewrite): while active it sends READY every 1 s; no reply for 2.5 s (2–3 READYs) = dead, data moves to TCP at once; back on TCP it re-probes from 100 ms, doubling to 5 s; datagrams over 1380 B go over TCP; the fast path idles (data over TCP) when no `rc/desktop/3` session is open | 1 s, 2.5 s, 100 ms → 5 s, 1380 B | `vendor/iroh/PATCHES.md` |

### 7.2 Connection and relay codes

| # | Fact | Numbers | Source |
|---|---|---|---|
| N17 | `rc1` payload v2: version byte `2`, 32-byte key, 8-byte token, where-to-find tag (`0` nowhere; `1` own relays: URL count, then length + UTF-8 per URL, max 8, primary first, receiver tries all at once; `2` + public relay number), address count (max 3), then per address `4` + 4-byte IPv4 or `6` + 16-byte IPv6, then port (big endian). Text = `rc1` + Base58(payload ‖ first 4 bytes of BLAKE3(prefix ‖ payload)) | `MAX_RELAY_URLS 8`, `MAX_ADDRS 3`, check 4 B | `crates/rc-ident/src/conn_code.rs`, `text.rs` |
| N18 | Base58 alphabet `123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz` (no 0, O, I, l). Decoding errors: wrong prefix → `WrongPrefix`; a character outside the alphabet → `NotBase58`; any changed character or missing piece → `Checksum` (test `any_single_changed_character_is_caught`) | | `text.rs` |
| N19 | `rcr1` payload: version `1`, URL count (1–4, so IPv4 and IPv6 can both be listed), per URL length + UTF-8, 16-byte claim key. Module doc: the group key "makes any computer that presents it an owner of the relay, until the code is deleted on the relay" | ≤ 4 URLs, 16 B | `crates/rc-ident/src/relay_code.rs` |

### 7.3 Terminal, `exec`, `cp`, `devices`, `set`

| # | Fact | Source |
|---|---|---|
| A7 | ALPNs: desktop session `rc/desktop/3`, lobby `rc/meet/1`, terminal `rc/term/1` | `PATCHES.md`; `apps/remote-control/src/term.rs` |
| A8 | Terminal frame types: `WAITING 2`, `READY 3`, `INPUT 10`, `OUTPUT 20`, `STDERR 21`, `EXIT 22`, `FILE 30`, `DATA 31`, `DIR 32` | `term.rs` |
| A9 | `devices` prints `{name:<16} {status:<12} {id}` per device (id = full device key); status is `checking`, `online`, `offline`, `unreachable` or `refused:<reason>`; empty list prints `no devices` | `apps/remote-control/src/cli.rs` `devices`; `node.rs` `fn row` |
| A10 | Waiting for a Trusted Device's user, on stderr: zh `等对方在弹窗里点【允许控制】……` / en `Waiting for the remote user to click "Allow Control" in the popup...` | `term.rs` (WAITING frame) |
| A11 | `cp` prints on stderr (`eprintln!`): en `Copied {files} file(s), {size}` / zh `已复制 {files} 个文件，共 {size}`; size is 1024-based with one decimal (`KB`, `MB`, `GB`; below 1 KB: `{n} bytes` / `{n} 字节`) | `term.rs` `cp`, `size_text` |
| A12 | `exec`/`shell` connect timeout 15 s, then the error `Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)` / `连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）`, printed as `remote-control: {error}` on stderr with exit code 255 | `term.rs` `connect`; `main.rs` `exit_with` |
| A13 | `EXEC_HELP` exit status: N for `exit N`, the failing program's exit code (or 1) if the last command fails, 0 otherwise; local/connection errors (unreachable, refused, etc.) exit 255 with the reason on stderr. Examples: `remote-control exec laptop "Get-ComputerInfo \| Select-Object OsName, OsVersion"`, `remote-control exec laptop --cwd D:\proj "git status"`, `Get-Content a.ps1 \| remote-control exec laptop "$input \| Out-String \| Invoke-Expression"` | `term.rs` `EXEC_HELP` |
| A14 | `CP_HELP`: one side local, the other `device:path` (a single letter + colon is a local drive); relative remote paths start at the remote user's home, `~` = home; an existing destination folder receives the items; folders copy recursively; same-name files are overwritten. Examples `remote-control cp .\report.pdf laptop:Desktop`, `remote-control cp laptop:D:\logs .\laptop-logs` | `term.rs` `CP_HELP` |
| A15 | The Skill text (`const SKILL`, English): `name: remote-control`; description `Run commands on, inspect, fix, and copy files to or from the user's other Windows computers (the devices in the remote-control lobby, e.g. a laptop or a family member's PC). Use when the user asks to do anything on another computer.`; device = name (case-insensitive, any unique partial match) or ID; each `exec` is a fresh non-interactive PowerShell starting in the remote home folder; "Wrap the command in single quotes in bash (to prevent `$` expansion) and in PowerShell as well."; "On the first connection to a trusted device, a prompt appears on the remote screen asking the user to allow control (waits up to 30 seconds; a notice is printed to `stderr`). Subsequent commands within 60 seconds do not prompt again."; a banner at the top of the remote screen shows it is being controlled. Skill examples: `remote-control exec <device> --cwd 'D:\proj' 'git status'`, `remote-control cp '<device>:D:\logs' .\logs` | `term.rs` `SKILL` |
| A16 | Control banner on the controlled PC (any session, including `exec`/`cp`): zh `「{name}」正在控制 00:12` + `断开`; en `{name} is controlling this PC` + `Disconnect`; shows in full for a moment, then folds into a thin red tab at the top edge; only its Disconnect button ends the session | `apps/remote-control/src/ctlbar.rs` |
| B5 | `set` errors (nothing is applied): `` `{key}` is on or off, not `{value}` ``, `` `language` is auto, zh or en, not `{value}` ``, `` `{value}` is not a relay code (relay codes start with rcr1; copy it again from the relay) ``, `` unknown setting `{key}` (one of relay, public, lan, name, language, boot, lock, awake, host-only) ``. `set` returns the error from `main`, so Rust prints `Error: {message}` on stderr and the exit code is 1 | `cli.rs` `set_requests`; `main.rs` |

### 7.4 Video, FEC, rate control, consent popup

| # | Fact | Numbers | Source |
|---|---|---|---|
| D8a | **[v0.5.7]** Parity share `fec_pct = clamp(ceil(10 + 3 × loss% + burst), 10, 100)` percent of the data shards ("5% loss gives 25%"). The cap rose from 50% to 100% in v0.5.7: "As much parity as data at most: at 30% random loss (cross-border UDP) half as much still lost about one 20-shard frame in four" | 10–100% (v0.5.6: 10–50%) | `crates/rc-stream/src/rate.rs` `fec_pct`, `RateConfig::new` |
| D8b | **[v0.5.7]** Fewest parity shards per frame = max(2, longest recent run of lost shards, up to 8, fading 0.1 shard/s). Each frame that fails despite FEC adds 10 percentage points of burst parity (max 30), fading 2 points per second. Neither rises while frames are queueing at the sender (queue ≥ 50 ms, a backlog, or just after a rate cut): runs lost then are a full buffer, not loss (`RUN_QUEUE_MS 50`) | `MIN_PARITY 2`, `RUN_MAX 8`, `RUN_DECAY 0.1`, `BURST_STEP 10`, `BURST_MAX 30`, `BURST_DECAY 2` | `rate.rs` |
| D8c | Datagrams are at most 1400 B (`min(path max, 1400)`); each shard carries a 15-byte header, so shard payload = (1400 − 15) rounded down to even = 1,384 B; the viewer asks for missing shards with `T_RESEND` (up to 256 per request) when parity is not enough | `MAX_DATAGRAM 1400`, `SHARD_HDR 15`, `RESEND_MAX 256` | `apps/remote-control/src/video_tx.rs`; `crates/rc-stream/src/wire.rs` |
| D8d | Reed-Solomon crate `reed-solomon-simd` 3.1.0 | | `crates/rc-stream/Cargo.toml` |
| D8e | Loss in bursts on a link that still delivers what was offered is not treated as congestion: a lower rate does not stop the bursts (5% loss in runs of 8: cut from 20 to 2.4 Mbps, 8 s to climb back), so bursts raise the FEC share instead; random loss raises it too | | `rate.rs` module doc |
| D20 | Without sharp text the encoder takes NV12 (4:2:0); `yuv444` encodes 4:4:4 "so coloured text stays sharp" | | `apps/remote-control/src/encode.rs` |
| D18a | Consent popup (440×164): heading zh `「{name}」请求控制本机` / en `{name} wants to control this PC`; second line `信任设备` / `Trusted device`, `临时设备 · 经连接码` / `Temporary device · via code`, `临时设备 · 来自局域网` / `Temporary device · on LAN`; amber countdown bar; buttons `允许` / `Allow` and `拒绝` / `Deny`; `{n} 秒后自动拒绝` / `Auto-deny in {n}s`; clicks in the first 300 ms are ignored | `COOLDOWN 300 ms` | `apps/remote-control/src/consent.rs` |

### 7.5 Doctor CLI output (`doctor.rs` `run_cli`, `to_plain_text`)

- First line: zh `正在检测网络环境，请稍候（约 3~5 秒）…` / en `Checking network environment (3–5 s)…`.
- Header: `Remote Control {version} — 网络诊断报告 ({ms} ms)` / `Remote Control {version} — Network Diagnostics ({ms} ms)`, then `[LEVEL] {headline}`, then a two-space-indented summary joined with ` · ` (parts such as `圆锥 NAT` / `Cone NAT`, `IPv6 可直连` / `IPv6 Direct`, `公网辅助 {ms} ms` / `Public assist {ms} ms`, `自建中转 {ms} ms` / `Relay {ms} ms`).
- Items sorted ERR → WARN → OK → INFO with tags `[ERR] `, `[WARN]`, `[OK]  `, `[INFO]`, a space and the title; detail and guidance lines are indented 7 spaces, guidance prefixed `建议:` / `Fix:`.
- Headlines: `网络状态良好，支持 P2P 直连` / `Network looks great — ready for direct P2P`; `网络基本可用，有 {n} 项限制或优化建议` / `Mostly good, with {n} item(s) to note`.
- Titles used by the site: `圆锥型 NAT（具备 P2P 穿透条件）` / `Cone NAT (eligible for P2P hole-punching)` with detail `外网映射：{addr}` / `Mapped external address: {addr}`; `Windows 防火墙已放行` / `Windows Firewall allows this app`; `局域网环境正常` / `LAN environment OK` with detail `局域网发现已开启，网络配置文件为专用/域网络` / `LAN discovery enabled; network profile is Private/Domain`; `检测到代理 TUN / VPN 虚拟网卡` / `Proxy TUN / VPN virtual adapter detected` with detail `默认路由正经过虚拟网卡：{name}` / `Default route goes through virtual adapter: {name}` and guidance zh `本程序默认绕过系统代理，但 TUN / VPN 网卡可能接管 UDP 穿透与中转流量。请在代理软件中将 remote-control.exe 设为直连（Clash/Mihomo 可点击下方复制规则；v2rayN 请在「设置 → 路由设置」添加进程直连）。若你已配好进程直连且下方直连/中转结果正常，可忽略此提示。` / en `Remote Control ignores system HTTP proxies, but TUN/VPN adapters may hijack UDP hole-punching and relay traffic. Exclude remote-control.exe in your proxy app. If you already configured process bypass and the results below look good, you can ignore this.`
- The plain-text report never includes device keys or relay certificate pins / tokens.

### 7.6 UI strings, downloads, demo

| # | Fact | Source |
|---|---|---|
| UI1 | Lobby/viewer strings: `在线 · {ms} ms · 直连` / `Online · {ms} ms · Direct`, path `经自建中转` / `Private Relay`; viewer badge `直连 · {ms} ms` / `Direct · {ms} ms`; relay states `已连接（首选）` / `Connected (Primary)`, `临时接管（首选不可用）` / `Failover active (Primary unavailable)`, `连接失败` / `Connection failed`, `备用 · 首选不可用时接管` / `Standby · Takes over if primary is unavailable`; lobby sidebar `自建中转 relay-a 已连 / relay-b 备用` / `Private Relays relay-a Active / relay-b Standby`; group notes `连入本机免确认` / `Auto-accept incoming`, `连入本机需确认` / `Prompt on incoming`, `关窗口后移除` / `Removed when closed` | `research/assets/index.html` i18n; `lobby-devices(-en).png` |
| UI2 | Demo notepad text (remote desktop mock): zh `README.md — 记事本` / `- 画面优先走两端直连` / `- 剪贴板在会话内自动同步` / `- 装上后台服务后，锁屏、登录界面与 UAC 弹窗下照常控制`; en `README.md — Notepad` / `- Video prefers direct P2P connection` / `- Clipboard syncs automatically during the session` / `- With Background Service installed, lock screen, sign-in & UAC prompts remain controllable` | `research/assets/index.html` `notepadText` |
| P5 | **[v0.5.7]** GitHub release assets carry SHA-256 digests (API field `digest`): `remote-control.exe` v0.5.7 `360e9deef955f8f394e30a0b112f86dc95f131cdd8b2a22bcede97b6a414cdcd` (23,209,472 B), `remote-control.apk` v0.5.7 `1ce001c8fa24ecef53fba82c56df6927ec7beb6dac9bbe7d0537ff9092d2db19` (7,414,956 B), `latest.json` v0.5.7 837 B (`sha256:8fd64988…333b9f887`), `remote-control.ipa` ios-v0.4.2 `df4cb86b77c69735bb1677d9bdc518dab3684191e584198155a1ce343940c329`. (v0.5.6 for reference: exe `7e97c9e9…f091e0f` 20,812,800 B, APK `ff21cf1d…65011df` 5,372,308 B.) `latest.json` fields: `version`, `sha256`, `urls` (CNB first, GitHub second), `sig`, `android { code, sha256, size, urls }`; the CNB copy is reachable from mainland networks | GitHub API, 2026-12-01 after the v0.5.7 release |
| X9 | **[v0.5.7]** The upstream demo (`docs/index.html` = `/demo/`, unchanged since `e307a5b`, 2026-11-30, and identical at v0.5.7) shows guided step "5. 虚拟屏 / Virtual Displays", Settings → Virtual Displays, the viewer's display menu with New virtual display, and `vdisplay` CLI output; all of these ship in v0.5.7 (section 2.2a). One detail is older than v0.5.7: its viewer audio menu shows the host speaker as two chips (`正常出声` / `静音`), while v0.5.7 has a 0–100% slider (U7). Do not use demo screenshots as evidence for the host speaker control. Demo links still carry `shared.demoCaveat` (now a plain "web mock-up" note) | `public/demo/index.html` (= `tags/v0.5.7:docs/index.html`, byte-identical) |
| UI3 | Viewer picture menu rows and chips: `分辨率` / `Resolution` (`自动` `原生` `1440p` `1080p` `720p`), `帧率` / `Frame rate` (`自动` `30` `60` `120` `144`), `码率` / `Bitrate` (`自动` `5M` `10M` `20M` `40M` `80M`), `文字` / `Text` (`标准` / `Standard`, `清晰` / `Sharp`; row shown only when both ends can do 4:4:4), `线路` / `Route` (`自动` / `Auto`, `只走中转` / `Relay only`); footer `现在 {w}×{h} · {fps} 帧/秒 · 最高 {m} Mbps` (+ ` · 文字清晰`) / `Now {w}×{h} · {fps} fps · max {m} Mbps` (+ ` · Sharp text`) | `apps/remote-control/src/toolbar.rs`, `quality.rs` |
