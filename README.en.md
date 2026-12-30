<p align="right"><a href="README.md">简体中文</a> · <strong>English</strong></p>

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
  <p><strong>Open-source, account-free cross-platform remote desktop, terminal &amp; AI Agent control tool</strong></p>
  <p>Rust &amp; iroh · Windows / macOS / Linux Cross-Control · 4K / 144 fps / 4:4:4 · Tabbed Sessions &amp; Pop-Out Windows<br />Two-Way File Transfer · Virtual &amp; Privacy Display · Xbox Gamepad &amp; Virtual KBM · Plugin/Bundled EasyTier &amp; Self-Hosted Relay</p>
  <p>
    <a href="https://github.com/Peteroooooooo/remote-control/releases/latest"><strong>Download (GitHub)</strong></a> ·
    <a href="https://cnb.cool/peteroooooooo/remote-control/-/releases"><strong>CNB Mirror</strong></a>
  </p>
  <p>
    <a href="https://peteroooooooo.github.io/remote-control/?lang=en"><strong>Live Demo →</strong></a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/lobby-devices-en-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/lobby-devices-en-light.png" />
    <img src="docs/images/lobby-devices-en.png" width="800" alt="Remote Control Lobby" />
  </picture>
</div>

> [!IMPORTANT]
> **Updating & Compatibility**: Major releases are **not guaranteed to stay backward-compatible**. When upgrading across major versions, please **update all desktops, mobile apps, and self-hosted `rc-relay` servers together** — mixing old and new versions may cause connection failures or disconnects.

---

## Key Highlights

- **High-FPS Cross-Platform Desktop**: Windows, macOS, and Linux cross-control with H.264 / HEVC / HEVC 4:4:4 from 15 to 144 fps at up to 4K (Windows adds Intel oneVPL/QSV and built-in OpenH264 software fallback with auto FPS capped at 30 on software encode) and Opus / PCM24 system audio (even when muted on Windows and macOS; macOS 14.2+ uses Process Tap with ScreenCaptureKit fallback on 13+).
- **Tabbed Sessions & Multi-Monitor**: Windows, macOS, and Linux viewers support multi-tab session isolation, display detach / dock-back into independent pop-out windows, and window pulling; up to 4 virtual displays (Windows SudoVDA 60–240Hz, macOS native virtual displays), per-device clipboard sync toggle, up to 16 custom local hotkey passthrough bindings, boss key, and glass themes.
- **Privacy Screen & Remote Unlock**: One click hides the remote screen and locks local input, with auto-enable on connect and auto-lock on disconnect (Windows overlay / physical screen-off, macOS privacy cover, Linux `/sys/class/backlight` dimming).
- **Mobile & Tablet PC Hub**: Android, iOS, and HarmonyOS NEXT control all desktop hosts with Trackpad (with long-press right-click), Direct-Touch, pinch zoom, zoomed edge overscroll for soft keyboard avoidance, external KBM / game mouse, PiP, Apple Pencil, virtual gamepads, and Virtual KBM; Android supports side cutout avoidance ([Android](docs/guides/android.en.md) · [iOS](docs/guides/ios.en.md)).
- **Two-Way File & Text Transfer**: Direct transfers across all 6 platforms (public relays never carry file data) with resume, offline queues, accept prompts, and instant lock / revocation protection; per-device clipboard sync toggle across platforms.
- **Xbox Gamepad**: Windows hosts support ViGEm Xbox 360 gamepads with rumble (up to 4 slots); Windows / macOS / Android / iOS forward physical controllers, and Android / HarmonyOS NEXT add on-screen virtual gamepads.
- **Native AI Agent & CLI**: One-click Skill install lets Claude Code / Codex **see the screen and drive GUI apps** (Windows UIA3, macOS AX, Linux AT-SPI2 + Wayland/X11) or **run remote shell commands and file transfers** (including Linux headless).
- **Weak-Network Ready & EasyTier**: End-to-end encrypted over QUIC + BBRv3 with dynamic FEC; EasyTier is an on-demand plugin on desktop & Android and pre-bundled on iOS & HarmonyOS NEXT, supporting self-hosted EasyTier relays, secure mode, `#pubkey=` pinning, and IPv6 toggle—plus self-hosted `rc-relay` with isolated multi-relay sync and Network Diagnostics.

---

## Comparison

| | Remote Control | RustDesk | Sunshine / Apollo + Moonlight | UU Remote |
| --- | --- | --- | --- | --- |
| **Platforms** | Win / macOS / Linux (host & control); Android / iOS / HarmonyOS NEXT (controller only) | All platforms (incl. Web) | All platforms (Apollo host is Win-only) | All platforms |
| **Account & Pricing** | No account · Open-source & free | No account · Open-source (Pro paid) | No account · Open-source & free | Login required · Closed-source (VIP for high quality) |
| **Connection** | Direct first · Plugin/bundled EasyTier · Self-hostable relay | Direct first · Public or self-hosted relays | LAN / own VPN (no relay) | Built-in commercial relays |
| **Video & Audio** | 4K 144 fps · 4:4:4 · Opus / PCM24 audio (no HDR / mic) | 120 fps · 4:4:4 · AV1 | 120+ fps · 4:4:4 · AV1 & True HDR | Free: 30 fps (with mic); VIP: 4K 144 fps / HDR |
| **Displays & Privacy** | Tabbed / pop-out windows on all 3 desktops; Win / macOS virtual displays; privacy on all 3 (backlight on Linux) | Virtual display + Privacy Mode + multi-monitor | Apollo auto virtual displays (with HDR) | Free privacy screen; VIP virtual & secondary displays |
| **Mobile UX** | PC Hub + Trackpad/Touch; Android/HarmonyOS virtual pad & KBM; iOS PiP, Pencil & physical pad | Full-screen + trackpad/touch | Full-screen; Artemis adds trackpad/touch | Full-screen + game overlay (VIP cloud keymaps) |
| **Gamepad** | Xbox 360 + rumble (Win host; Win/macOS/Android/iOS physical passthrough + Android/HarmonyOS virtual pad) | No | Multi-gamepad (incl. PS gyro) + virtual pad | Free physical & virtual gamepad |
| **AI / CLI** | Native CLI (shell, files, GUI control on all 3 desktops) for Claude Code / Codex | No official CLI (third-party MCPs) | No | Built-in `uuyc-cli` (devices & shell) |

> Note: Based on public information as of December 2026. PRs and Issues to correct anything outdated are welcome.

**When is another tool a better fit?**

- Need **mobile hosting / web client**, or store-distributed commercial suites → **RustDesk**.
- Primary goal is **AAA game streaming** (true HDR, AV1, PlayStation gyro) → **Sunshine / Apollo + Moonlight / Artemis**.
- Want **built-in commercial relay servers**, cloud game keymaps, kernel anti-cheat compatibility, or mic passthrough → **UU Remote**.

---

## Platform Matrix & Current Limitations

### Desktop (Host + Controller)

| Capability | Windows | macOS | Linux Desktop |
| --- | --- | --- | --- |
| **Min OS** | Win10+ | macOS 13+ (`shot` 14+) | Ubuntu 24.04 (X11+Wayland); legacy glibc 2.28 (X11 only) |
| **Encode (host)** | H.264 / HEVC / 4:4:4 (QSV / MF / OpenH264) | H.264 / HEVC / 4:4:4 (Apple Silicon) | H.264 / HEVC |
| **Tabs / Detach** | Yes | Yes | Yes |
| **Virtual Display (up to 4)** | Yes (SudoVDA) | Yes (native virtual display) | No |
| **Privacy Screen** | Overlay / physical off | Privacy cover | Backlight only (`/sys/class/backlight`) |
| **Remote Unlock** | Yes | Unlocked-session lock screen only (rate-limited) | Helper or in-process PAM fallback |
| **Gamepad** | ViGEm (4 slots) + passthrough | Controller passthrough only | No |
| **AI GUI Control** | UIA3 (`--bg` / `--vdisplay`) | AX (`shot` 14+, no `--bg`) | AT-SPI2 + Wayland/X11 (no `--bg` / `--vdisplay`) |
| **EasyTier** | Plugin | Plugin | Plugin |
| **In-App Update** | Yes | Yes (writable `.app`) | Disabled (pkg manager) |

> **Linux Headless**: glibc 2.28+, Host / CLI only (terminal & file transfer); omits GUI, virtual display, privacy screen, AI GUI control, EasyTier, and in-app updates.

### Mobile (Controller Only)

| Capability | Android | iOS / iPadOS | HarmonyOS NEXT |
| --- | --- | --- | --- |
| **Min OS** | Android 10+ (API 29, arm64) | iOS 16+ (arm64) | HarmonyOS 5.0+ (API 12, target 23, arm64) |
| **Virtual Display / Privacy / Unlock** | All supported (request / toggle / trigger) | All supported (request / toggle / trigger) | All supported (request / toggle / trigger) |
| **Gamepad** | Physical + Virtual | Physical only (up to 4) | Physical + Virtual |
| **EasyTier** | Plugin (SHA-256) | Bundled | Bundled |
| **In-App Update** | Yes | No (IPA / AltStore) | No (unsigned HAP) |

- **General limits**: No Windows ARM64, web client, AV1 / VP9 encoding, true HDR, mic passthrough, USB / printer redirection, multi-controller sessions, or Wake-on-LAN; user-mode input may be blocked by strict anti-cheat games.
- **macOS differences**: No host-side virtual gamepads, FileVault pre-login / logged-out LoginWindow, physical display remote DPI scaling, touch injection, or batch deployment; `shot` needs macOS 14+, Process Tap pre-mute audio needs macOS 14.2+ (13+ falls back to ScreenCaptureKit).
- **Linux differences**: Desktop needs system FFmpeg and graphics libs; no virtual displays, physical screen-off, or gamepads (backlight privacy does not cover external monitors without `/sys/class/backlight`); Wayland is single-monitor, text-only clipboard, GNOME/KDE input only.
- **Mobile differences**: iOS lacks on-screen virtual gamepads / Virtual KBM, suspends after ~30 s in background, and does not support 4:4:4 color mode; HarmonyOS NEXT lacks game-mouse pointer lock, folder picker, system share-sheet receive, and passive clipboard sync (explicit paste control available).

---

## Network Performance & Self-Hosted Relay

| Network Environment | Connection Method |
| --- | --- |
| Same LAN / Wi-Fi | Direct LAN (1–5 ms; discovery on `47821/UDP`, node on `47820/UDP`) |
| Home broadband / IPv6 or public IP | Direct / automatic hole-punching |
| Strict corporate or campus networks | **Enable EasyTier** (plugin on desktop/Android, bundled on iOS/HarmonyOS; manual mesh on Linux headless) |
| Still blocked, UDP blocked, or want steadiest link | **Self-host `rc-relay`** (`7843/UDP` fast path, auto TCP fallback) |

> [!TIP]
> **Can't connect across networks? Try in order: Direct → EasyTier → Self-Hosted Relay**
>
> - **Public node limits**: Public n0 relays only handle discovery and fallback—they **never carry file transfers** (file transfers reject or cancel after a 7 s direct-upgrade grace window if no direct or self-hosted relay path is active). EasyTier public peers **only discover devices** and cannot carry video or audio; if the plugin shows discovered peers with `0 direct`, sessions may close with `no direct path (code 8)`.
> - **EasyTier advanced options**: Use the same room name and password (or scan `rcet1:` QR, max 512 chars). When direct fails, add a **self-hosted EasyTier relay** with optional secure mode, 32-byte Base64 `#pubkey=` pinning (requires secure mode), and IPv6 toggle.
> - **Lowest latency / all platforms**: Deploy your own `rc-relay` ([Section 5](#5-deploy-a-private-relay-required-when-p2p-fails)). Multi-relay setups support auto-selection, failover, and isolated per-relay sync workers so slow nodes never stall healthy relays.

- **Weak-network & cross-border optimization**: QUIC + BBRv3 prioritizing control and audio with dynamic Reed-Solomon FEC.
- **Network Diagnostics**: **Settings → Network Diagnostics** or `remote-control doctor` (desktop & mobile) checks IPv6, firewall, relay reachability, and Fake-IP anomalies; desktop also checks HTTP `Date` clock skew (≥10 min) and split-route exits.

---

## Quick Start

All packages are published on [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) and [CNB Mirror](https://cnb.cool/peteroooooooo/remote-control/-/releases).

### 1. Remote Desktop (Windows / macOS / Linux)

- **Windows**: Download and run `remote-control.exe` directly; install the background service ([Section 3](#3-background-service--auto-start)) for admin windows, UAC, `Ctrl+Alt+Del`, or lock-screen control.
- **macOS (13+)**: Download `remote-control-macos-arm64.zip` or `remote-control-macos-x86_64.zip` and move `Remote Control.app` to `/Applications`; CI supports fixed self-signed certificates for TCC persistence across upgrades—see [macOS Guide (Chinese)](docs/guides/macos.md).
- **Linux (amd64 / arm64)**: Available as `remote-control-desktop_<ver>_<arch>.deb` (Ubuntu 24.04, X11 + Wayland), `remote-control-desktop_<ver>_<arch>-legacy.deb` (Debian 11/12 & Ubuntu 20.04+, X11), and `remote-control-headless_<ver>_<arch>.tar.gz` (terminal & file transfer)—see [Linux Packaging Guide](apps/remote-control/src/linux/PACKAGING.md).

LAN devices appear automatically—click **Control** to connect; across networks, copy the connection code (or QR) and press `Ctrl+V` / `⌘V`. Click **Remember** and mark as **My Devices** for prompt-free access; the lobby includes a tabbed-session toggle and open-in-new-window, while the toolbar provides display detach / dock-back, virtual displays, scaling, window pulling, and Privacy Screen.

### 2. Control a Computer from Your Phone / Tablet (Android / iOS / HarmonyOS NEXT)

All three apps control **Windows, macOS, and Linux** (auto-switching to Mac keymaps on Mac hosts) with two-way file and text transfer:

- **Android (10+, arm64)**: Install `remote-control.apk` for PC Hub, offline QR scan, Trackpad/Direct-Touch, soft-keyboard overscroll avoidance, side cutout avoidance, external KBM / game mouse, virtual gamepads, and Virtual KBM (presets, layout editor, radial wheel, turbo, gyro, share codes)—see [Android Guide](docs/guides/android.en.md).
- **iOS / iPadOS (16+)**: Sideload `remote-control-ios-unsigned.ipa` or subscribe to the official AltStore / SideStore source (`https://github.com/Peteroooooooo/remote-control/releases/latest/download/altstore-source.json` / [CNB Mirror](https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/altstore-source.json)) for PC Hub, Liquid Glass (iOS 26+), PiP, Apple Pencil, native multitouch, physical gamepad passthrough, and Shortcuts—see [iOS Guide](docs/guides/ios.en.md).
- **HarmonyOS NEXT (5.0+ / API 12+, target 23, arm64)**: Self-sign `remote-control-harmonyos-v<ver>-unsigned.hap` via DevEco Studio or HDC for PC Hub, multitouch, native glass effects, external KBM, virtual gamepads, Virtual KBM, and pre-bundled EasyTier.

> [!TIP]
> **Android External Keyboard & Game Mouse**: 3D camera lock and menus **switch automatically**; toggle **Game Mouse** in Control Center or press `Ctrl+Alt+Shift+G` if needed. Tap `Esc` to send to PC; **hold `Esc` for 1 second** to release the pointer.

<p align="center">
  <img src="docs/images/android-hub-en.png" width="760" alt="Android PC Hub" />
</p>

<p align="center">
  <img src="docs/images/android-gamepad.png" width="376" alt="Android On-Screen Virtual Gamepad" />
  &nbsp;
  <img src="docs/images/android-kbm.png" width="376" alt="Android Virtual KBM" />
  <br />
  <sub>Left: On-Screen Virtual Gamepad (Xbox 360 with rumble &amp; custom layout) · Right: Virtual KBM (FPS / MMO presets, radial menu, turbo, gyro &amp; share codes)</sub>
</p>

### 3. Background Service & Auto-Start

- **Windows**: **Settings → Background Service → Install** (admin) for boot auto-start, background hosting, and admin / UAC / lock-screen control (lock-screen is **My Devices** only); config in `%APPDATA%\remote-control`.
- **macOS**: Enable **Start at Login** (or `remote-control set boot on`) for a user LaunchAgent in the menu bar (hides Dock icon when lobby closes); data in `~/Library/Application Support/remote-control`. Supports unlocked-session remote unlock (Accessibility + **My Devices**), not FileVault pre-login or logged-out LoginWindow.
- **Linux**: Desktop supports XDG autostart, tray, and `remote-control host` / `systemd --user`; lock-screen unlock includes an in-process PAM fallback, or install the root systemd helper via `remote-control install-unlock-helper`; headless servers use the `headless` package.

### 4. AI Agent & CLI

Install via **Settings → AI Integration → AI Skills → Install** on the controller for Claude Code / Codex:

- **Direct desktop GUI control (Win / macOS / Linux desktop hosts)**: See the screen, inspect UI trees, and **click, type, scroll, and switch windows** directly (Windows service works locked/headless; macOS needs an unlocked desktop, macOS 14+ for `shot`, no `--bg`; Linux uses AT-SPI2 + Wayland/X11, no `--bg` or `--vdisplay`).
- **Remote shell & file transfer (all desktop & Linux headless)**: Open remote shells, run commands, and copy files/folders both ways.

Security: **My Devices** run unattended; other devices prompt once with a 10-minute idle grace window (revoked on lock/disconnect). Standard user by default with local logs; `--admin` is Windows service + **My Devices** only (disable with `remote-control set ai-admin off`).

```powershell
# 1. Direct desktop GUI control (Win / macOS / Linux desktop host)
remote-control shot laptop                              # Capture the screen
remote-control windows laptop --filter Notepad --wait 5 # Find a window
remote-control ui tree laptop --hwnd 12345              # Inspect UI controls, then click or type

# 2. Remote shell & file transfer (all desktop & Linux headless)
remote-control devices                                  # List online devices
remote-control shell laptop                             # Open a remote shell
remote-control exec laptop "git status"                 # Run a command
remote-control cp .\src laptop:Desktop --exclude target # Copy files/folders (reverse to download)
```

<details>
<summary>All CLI commands</summary>

| Command | What it does |
| --- | --- |
| `remote-control` / `lobby` | Open the lobby window (desktop only) |
| `devices` | List devices and online status (`--key` / `--scan` / `--json` on Win / macOS) |
| `view <device>` | Open a remote desktop session window directly (desktop only) |
| `code` | Print one-time code `rc1…` (Win / macOS, `--json`); `--batch` issues reusable enrollment code (`--ttl` / `--max-devices` / `--revoke`) |
| `shell <device>` | Interactive remote shell (PowerShell / zsh / login shell) |
| `exec <device> "<command>"` | Run a remote command (`--cwd` / `--shell` / `--stdin` / `-f` / `--timeout 120` / `--detach` / `--max-output` / `--json`; `--admin` Win only) |
| `cp <from> <to>` | Copy files/folders (`--exclude` / `--max-size`; `--admin` Win only, `device:path` for remote) |
| `windows <device>` | List remote windows (`--filter` / `--wait` / `--json`) |
| `shot <device> [out]` | Capture remote screen (JPEG default; `--hwnd` / `--monitor` / `--region` / `--max-width` / `--quality` / `--format`; `--vdisplay` non-Linux) |
| `ui <action> <device>` | Drive remote GUI (`tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`; `--bg` Win only, `--vdisplay` non-Linux) |
| `vdisplay [--key] <action>` | Manage virtual displays (Win / macOS: `status` / `add` / `list` / `close`; driver `install` / `uninstall` Win only) |
| `deploy --config <file>` | Provision settings and install service from `deploy.toml` (Win only; `--key` / `--no-service`) |
| `set [--key] <setting> <value> …` | Change settings (Win / macOS), see [section 6](#6-command-line-setup--batch-deployment-batch-deploy-windows-hosts-only) |
| `install-service` / `uninstall-service` / `restart-service` | Install / remove / restart background service (Win only, admin; `install-service` accepts `--allow`) |
| `service-status` | Show background service status (Win only) |
| `install-unlock-helper` / `uninstall-unlock-helper` | Install / remove lock-screen unlock helper (Linux desktop, `pkexec` / root) |
| `doctor` | Network diagnostics (desktop only, omitted on Linux headless) |
| `update` | Check and install updates (`--check` / `-y`; auto-replace on Win and writable macOS `.app`) |
| `id [--key]` / `host` | Print device ID / stay online headless |

> Note: On Windows, pass the full path to `remote-control.exe`. Linux omits `code`, `vdisplay`, `set`, `deploy`, and Windows service subcommands (`devices` takes no flags and `update` directs to package-manager upgrades); Linux headless also omits `lobby`, `view`, `doctor`, and `install/uninstall-unlock-helper`, while still exposing `windows` / `shot` / `ui` as a client targeting remote desktop hosts.

</details>

### 5. Deploy a Private Relay (Required When P2P Fails)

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

1. Open `7843/TCP`, `7843/UDP` (relay & UDP fast path), and `7842/UDP` (NAT hole-punching).
2. Copy the relay code `rcr1…` from `docker logs rc-relay` or `docker exec -it rc-relay ui` (supports `--demo` and `n` / `c` / `r` / `d` / `u` shortcuts) into **Settings → Private Relays**.
3. For Raspberry Pi / home broadband see [Home Broadband Relay Guide](docs/guides/home-relay.en.md); for custom domains & TLS see [apps/rc-relay/README.en.md](apps/rc-relay/README.en.md).

   <img src="docs/images/relay-tui.png" alt="Self-hosted Relay TUI" />

### 6. Command-Line Setup & Batch Deployment (Batch Deploy Windows Hosts Only)

Zero-prompt batch enrollment, remote config / relay updates, and one-click fleet upgrades for Windows hosts—see [Batch Deployment & Fleet Ops Guide (Chinese)](docs/guides/remote-deploy.md) (basic `set` and `set boot` also work on macOS).

- **GUI**: Run `remote-control set fleet on` on the controller, export `deploy.toml` (or copy the PowerShell command), and run on target PCs to install the service and auto-enroll with zero prompts.
- **CLI**:

```powershell
# Controller: issue a reusable batch code rcb1… (default 24h / 50 devices; 1–720h / 1–5000; revoke with --revoke)
remote-control code --batch

# Host: configure and install the background service (omit relay rcr1… on LAN-only setups)
remote-control set relay rcr1… public off host-only on allow <batch-code>
remote-control install-service
```

> Batch enrollment is **one-way** (hosts cannot control the controller). Exclude `%APPDATA%\remote-control\device.key` from golden OS images.

<details>
<summary>All <code>set</code> options &amp; batch <code>deploy.bat</code> template</summary>

| Setting | Value | Notes |
| --- | --- | --- |
| `relay` | `rcr1…` | Private Relays (repeatable, auto-selects best route) |
| `allow` | `rcb1…` / `rc1…` / 64-char ID | Recommend `rcb1…` batch code (auto-adds across LAN/WAN); device ID only enables local auto-accept |
| `revoke` | ID or `rc1…` | Revoke controller access and disconnect |
| `public` / `lan` | `on` / `off` | Public Relay Assist / LAN Discovery |
| `name` | name (`""` for computer name) | Device Name |
| `language` | `auto` / `zh` / `en` | Language |
| `boot` / `lock` / `awake` | `on` / `off` | Auto-start (macOS LaunchAgent) / Lock-screen / Keep awake (last two Win service) |
| `host-only` | `on` / `off` | Host Only (hides controller UI) |
| `fleet` | `on` / `off` | Show / hide Fleet & remote-config UI |
| `ai-admin` | `on` / `off` | Allow AI / CLI `--admin` elevation (on by default, Win service) |

Place `deploy.bat` next to `remote-control.exe` (**Run as administrator**):

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on allow <batch-code>
"%~dp0remote-control.exe" install-service
pause
```

</details>

---

## Updating & License

- **In-app auto-update (GitHub + CNB mirrors)**: Windows, Android, and macOS support **Settings → Check for Updates** or `remote-control update` (macOS replaces writable `.app` bundles outside App Translocation).
- **Manual upgrades**: Upgrade Linux `.deb` or replace `.tar.gz`; re-sideload iOS `.ipa` or update via the AltStore / SideStore source; re-sign HarmonyOS NEXT `.hap`.
- Licensed under AGPL-3.0, see [LICENSE](LICENSE). Community: [QQ Group](https://qm.qq.com/q/lFZXQWzKuW) · [Telegram](https://t.me/+ajbWIp_ct8kwNzc0) · [LINUX DO](https://linux.do/t/topic/3382510).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.
