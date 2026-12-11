<div align="center">
  <img src="apps/remote-control/assets/icon.svg" width="84" alt="Remote Control" />
  <h1>Remote Control</h1>
  <p><a href="README.md">简体中文</a> · <strong>English</strong></p>
  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Android%2010%2B%20%7C%20iOS%2016%2B%20(Beta)-475569?style=flat-square" alt="Platform" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-64748b?style=flat-square" alt="License" /></a>
  </p>
  <p><strong>Single-exe, P2P-first Windows remote desktop, terminal &amp; AI Agent control tool</strong></p>
  <p>Rust &amp; iroh · No accounts · 144 fps / 4:4:4 · Virtual &amp; Privacy Display · Xbox Gamepad · Self-hosted relay</p>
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
> **Updating & Compatibility**: Major releases are **not guaranteed to stay backward-compatible**. When upgrading across major versions, please **update all Windows PCs, Android devices, and self-hosted `rc-relay` servers together** — mixing old and new versions may cause connection failures or mid-session disconnects.

---

## Key Highlights

- **High-FPS Desktop & Virtual Displays**: GPU-accelerated up to 144 fps with 4:4:4 crisp text and lossless audio; supports virtual screens for headless PCs (with per-host remember & auto-restore), per-monitor Windows DPI scaling (opt-in memory, auto-restored on disconnect), pop-out multi-monitor windows, cross-monitor window pulling, automatic relative game mouse, file clipboard sync, and lock-screen control.
- **Privacy Screen**: One click blanks the remote monitor and locks local mouse and keyboard input against onlookers, with optional auto-enable on connect.
- **Xbox 360 Gamepad Support**: Physical controller passthrough on Windows, plus Bluetooth / USB-C controllers and a customizable on-screen virtual gamepad on Android (up to 4 slots with rumble; ViGEmBus driver installed on demand on the host).
- **Android PC Hub (~7.4 MB)**: Live multi-display and window hub with cross-monitor window pulling; full screen supports Trackpad / Direct-Touch modes, opt-in native multitouch, stylus, Bluetooth / external mouse (with relative game mouse), per-monitor scaling, and a floating quick keyboard & shortcut bar. See the [Android Guide](docs/guides/android.en.md).
- **Native AI Agent & CLI**: One-click Skill install lets Claude Code and Codex run commands, transfer files, capture screenshots, and drive Windows desktop apps—even when locked or headless with the background service installed.
- **Single Portable Exe, Zero Accounts**: One ~28 MB Windows `.exe` (optional drivers installed on demand) with light, dark, and custom glass themes plus QR code sharing.
- **P2P-First & Self-Hosted Relays**: Built on QUIC for direct connections and steadier weak-network streaming; supports self-hosted relays with automatic best-route switching.
- **End-to-End Encrypted & Built-in Diagnostics**: Full end-to-end encryption plus one-click Network Diagnostics.

---

## Comparison

| | Remote Control | RustDesk | Sunshine + Moonlight / Apollo | UU Remote | ToDesk / Sunlogin |
| --- | --- | --- | --- | --- | --- |
| **Platforms** | Windows 10/11 (x86_64) + Android 10+ (controller only); iOS 16+ is sideload beta | Cross-platform (incl. Web client) | Cross-platform (Apollo host is Windows-only; Artemis is its Android client) | Cross-platform | Cross-platform |
| **Account, License & Pricing** | No account · Open-source (AGPL-3.0) · Free | No account · Open-source · Free core (Pro paid) | No account · Open-source · Free | Login required · Closed-source · Free tier + paid VIP for 144 fps / virtual display | Account required · Closed-source · Free tier + paid tiers for high quality / peripherals |
| **Connection & Relay** | P2P first · Self-hosted `rc-relay` required when P2P fails (no free public relay) | P2P first · Free public relays or self-hosted `hbbs`+`hbbr` | LAN / port-forward / VPN (no official relay) | Vendor multi-route public relays (out of the box) | Vendor public relays (out of the box); Sunlogin also has hardware wake ecosystem |
| **Video & Audio** | Up to 144 fps · 4:4:4 (Win-to-Win) · 24-bit lossless; no true HDR / AV1 / mic passthrough | Up to 120 fps · 4:4:4 · AV1 | 120+ fps · 4:4:4 · AV1 & True HDR | Free: HD 30 fps (incl. mic); VIP: 4K 144 fps / 4:4:4 / HDR | ToDesk free: 1080p 30 fps; paid: 4K 144 Hz / 4:4:4 / HDR |
| **Virtual & Multi-Display** | Built-in virtual display driver (on-demand, with remember/restore) + Privacy Screen + per-monitor scaling + pop-out windows + window pulling | Virtual display (IDD) + Privacy Mode + multi-monitor switching | Apollo auto-creates per-client virtual displays (with HDR); stock Sunshine needs separate driver | Free: basic privacy screen; VIP: virtual display / wireless secondary / multi-to-multi | Virtual display, privacy screen, multi-monitor (mostly paid tiers) |
| **Mobile UX** | Android only: PC Hub + Dock + Trackpad / Direct-Touch / native multitouch + external game mouse + floating keyboard | Standard full-screen + trackpad mode | Stock Moonlight is full-screen; Artemis adds trackpad / direct-touch / local cursor / custom buttons | Full-screen + game overlay (VIP adds 500+ keymaps & external KB/mouse) | Full-screen + trackpad / Bluetooth KB & mouse / game overlay (some paid) |
| **Gamepad Support** | Virtual Xbox 360 (up to 4 slots, physical passthrough + Android virtual pad + rumble; requires ViGEmBus) | No | Native multi-gamepad (incl. DualShock 4 emulation, gyro & rumble) + virtual pad | Free tier includes physical & virtual gamepad (VIP adds 500+ KB/M-to-touch cloud profiles) | Gamepad & peripheral mapping (mostly paid tiers) |
| **Transport & Network** | QUIC + dynamic FEC + UDP/TCP self-hosted relay | TCP / KCP / WebRTC direct (incl. Web direct in 1.5.0) + self-hosted TCP relay | Raw UDP + fixed FEC (LAN / good-network focused) | Proprietary + commercial backbone | Proprietary + commercial backbone |
| **AI Agent / CLI** | Native CLI + remote GUI control (Windows hosts only, bundled Skill, no account, works headless) | No official AI/GUI CLI (community third-party MCPs exist) | No | Free `uuyc-cli` (Win/Mac device list, connect, persistent shell; no remote GUI control, requires logged-in client) | No official CLI (ToDesk has GUI remote terminal) |

> Note: Based on public documentation and releases as of December 2026. Products evolve quickly—PRs and Issues to correct anything outdated are welcome.

**When is another tool a better fit?**

- Need **macOS, Linux, or iOS hosts / full cross-platform coverage** → **RustDesk** or commercial remote desktop tools.
- Primary goal is **AAA game streaming (true HDR, AV1, PlayStation gyro/touchpad)** → **Sunshine / Apollo + Moonlight / Artemis**.
- Want **zero relay setup** with commercial public relays, cloud KB/M game keymaps, or smart-plug hardware wake → **UU Remote, ToDesk, or Sunlogin**.

---

## Current Limitations

- **Narrow platform coverage**: Desktop only supports **Windows 10/11 (x86_64)** — no macOS, Linux desktop, Windows ARM64, or web client (Linux is server-only for `rc-relay`). Mobile officially supports **Android 10+ (arm64) as a controller** (cannot be controlled), with no official iOS / iPadOS release (a sideload-only test build is maintained on the `ios` branch).
- **Basic hole-punching only, no free public relay**: Built-in `iroh` NAT traversal is kept intentionally lightweight, and public nodes only exchange addresses without forwarding media. On restrictive networks, try [EasyTier](https://github.com/EasyTier/EasyTier) first; if it still cannot punch through, **self-host `rc-relay`**.
- **Limited gaming & peripheral ecosystem**: Gamepad support emulates Xbox 360 (XInput) only—no gyro, PlayStation native features, or preset cloud keymaps for KB/M-only games—and the host relies on the officially EOL third-party ViGEmBus kernel driver (which strict anti-cheat games may block). No true HDR passthrough (HDR hosts are tone-mapped to SDR), no AV1 encoding, and no USB or printer redirection; HEVC 4:4:4 currently requires hardware support on both Windows ends.
- **One-way audio & single active controller**: Audio streams from the remote PC to you (no mic passthrough); only one controller can connect at a time (Windows can pop out multiple remote monitors into separate windows simultaneously, while Android views one at a time and switches between them), with no Wake-on-LAN.

---

## Network Performance & Self-Hosted Relay

| Network Environment | Connection Method |
| --- | --- |
| Same LAN / Wi-Fi | Direct LAN (1–5 ms) |
| Both IPv6 / Either public IP / Home broadband | Direct / NAT hole-punching |
| [EasyTier](https://github.com/EasyTier/EasyTier) / Tailscale / virtual LAN | Direct over virtual adapter |
| Strict symmetric NAT on both sides | **Try EasyTier first; self-host relay if still blocked** |
| Firewall blocks all UDP | **Self-hosted relay required** (auto TCP fallback) |

> [!TIP]
> **Recommended order for complex networks: Built-in P2P → [EasyTier](https://github.com/EasyTier/EasyTier) → Self-hosted Relay**
> Public nodes only exchange addresses for hole-punching and never relay video or input. If direct connection fails, try [EasyTier](https://github.com/EasyTier/EasyTier) first; if still blocked, deploy a self-hosted `rc-relay`.

The Windows node prefers UDP port `47820` so paired devices can reconnect at a stable LAN or VPN address. If the port is unavailable, Windows assigns a free port. This does not fix the router’s public NAT port.

- **Weak-network & cross-border optimization**: Runs end-to-end over QUIC with congestion control and dynamic FEC to stay smooth and low-latency over mobile hotspots and unstable links.
- **UDP fast path & multi-relay failover**: `rc-relay` prefers `7843/UDP` (auto-falling back to TCP when blocked) and supports multiple relays with automatic best-route selection and failover.
- **Network Diagnostics**: Run **Settings → Network Diagnostics** or `remote-control doctor` to check IPv6, firewall, and relay reachability in one click.

---

## Quick Start

### 1. Remote Desktop

Download `remote-control.exe` from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) and run it on both PCs.

PCs on the same LAN appear automatically—click **Control** to connect. Across networks, copy the host's connection code (or QR code) and press `Ctrl+V` on the controller. Click **Remember** and mark frequent PCs as **My Devices** for prompt-free access. Virtual displays (with auto-restore on reconnect), per-monitor scaling, pop-out windows, cross-monitor window pulling, and Privacy Screen (blanks the remote monitor and locks local input) are all in the toolbar's **Displays** menu.

### 2. Control a PC from Your Phone / Tablet

Install `remote-control.apk` (~7.4 MB, Android 10+, arm64). LAN PCs appear automatically; across networks, tap **+** to paste a code or **scan a QR code offline / pick a QR image from your gallery** (no Google Play Services required; long-press **+** for direct scan).

- Connects into the **PC Hub** (live preview + display switcher + running window cards + cross-monitor window pulling + bottom Dock): tap once to focus, tap again for full screen. Full screen includes **Trackpad & Direct-Touch modes**, opt-in **native multitouch**, two-finger scroll, stylus, **Bluetooth / external mouse** (with relative game mouse; pointer capture may vary across Android vendor ROMs), **per-monitor scaling**, a **floating quick keyboard & shortcut bar**, and **physical / customizable on-screen Xbox 360 gamepads** — see the [Android Guide](docs/guides/android.en.md) for details.

<p align="center">
  <img src="docs/images/android-hub-en.png" width="760" alt="Android PC Hub" />
</p>

### 3. Background Service

Enable in **Settings → Background Service → Install** (admin): adds boot auto-start, background presence, and lock-screen / sign-in / UAC control (lock-screen applies to **My Devices** only). Config lives in `%APPDATA%\remote-control`.

### 4. AI Agent & CLI

Install via **Settings → AI Integration → AI Skills → Install** on the controller PC so Claude Code / Codex can write code, troubleshoot, or drive desktop apps across your Windows PCs (**My Devices** run without prompts, and commands still work while locked or headless). For safety, even with the background service installed, commands run as a standard user by default and only elevate when `--admin` is passed (disable elevation on a host with `remote-control set ai-admin off`). Every call is logged locally for auditing.

The exe is not added to PATH; pass its full path on the CLI (in PowerShell: `& "D:\path\remote-control.exe" devices`):

```powershell
remote-control devices                                  # List online devices (supports --json)
remote-control shell laptop                             # Interactive remote PowerShell
remote-control exec laptop "git status"                 # Run a command (--shell / --stdin / --detach / --timeout)
remote-control cp .\src laptop:Desktop --exclude target # Copy files/folders (with excludes; reverse to download)
remote-control windows laptop --filter Notepad --wait 5 # List windows or wait for one to appear
remote-control shot laptop                              # Capture screenshot (JPEG by default; window/region/vdisplay)
remote-control ui tree laptop --hwnd 12345              # Inspect UI tree and drive apps via invoke/click/type
```

<details>
<summary>All CLI commands</summary>

| Command | What it does |
|---|---|
| `remote-control` | Open the lobby window |
| `devices` | List devices and online status (`--json`) |
| `code` | Print a one-time connection code `rc1…` (`--json`); add `--batch` on a controller to issue a reusable batch enrollment code (`--ttl` / `--max-devices` / `--revoke`) |
| `shell <device>` | Interactive remote PowerShell |
| `exec <device> "<command>"` | Run a remote command (`--shell`, `--stdin`, `-f`, `--timeout`, `--detach`, `--admin`) |
| `cp <from> <to>` | Copy files/folders (`--exclude`, `--max-size`, `device:path` for remote side) |
| `windows <device>` | List remote windows (`--filter`, `--wait`, `--json`) |
| `shot <device> [out]` | Capture remote screen (JPEG by default; `--hwnd`, `--monitor`, `--region`, `--vdisplay`, `--format`) |
| `ui <action> <device>` | Drive remote GUI (`tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`) |
| `deploy --config <file>` | Provision settings and install the service from `deploy.toml` |
| `set <setting> <value> …` | Change settings, see [section 6](#6-command-line-setup--batch-deployment) |
| `install-service` / `uninstall-service` | Install / remove background service (admin) |
| `service-status` | Show background service status |
| `doctor` | Diagnose IPv6, firewall, TUN, and relays |
| `update` | Check for and install updates |
| `id` / `host` | Print device ID / stay online headless |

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

1. Open `7843/TCP`, `7843/UDP` (relay & UDP fast path), and `7842/UDP` (NAT hole-punching) in your firewall / cloud security group.
2. Copy the relay code from `docker logs rc-relay` or `docker exec -it rc-relay ui` into **Settings → Private Relays**.
3. For Raspberry Pi / home broadband setups see [Home Broadband Relay Guide](docs/guides/home-relay.en.md); for custom domains & TLS see [apps/rc-relay/README.en.md](apps/rc-relay/README.en.md).

   ![Relay TUI](docs/images/relay-tui.png)

### 6. Command-Line Setup & Batch Deployment

Supports zero-prompt batch enrollment, remote config / relay updates, and one-click fleet upgrades.

- **GUI (share to run on target PCs)**: Enable the Fleet panel on your controller with `remote-control set fleet on`, then export `deploy.toml` (or copy the PowerShell command) and run it on target PCs to install the service and auto-enroll with zero prompts on either side.
- **CLI deployment**:

```powershell
# Controller: issue a reusable batch code rcb1… (default 24h / 50 devices; revoke anytime with --revoke)
remote-control code --batch

# Host: configure and install the background service (omit relay rcr1… on LAN-only setups)
remote-control set relay rcr1… public off host-only on allow <batch-code>
remote-control install-service
```

> Batch enrollment is **one-way** (the controller can connect, change config, and upgrade without prompts; hosts cannot control the controller). Exclude `%APPDATA%\remote-control\device.key` when capturing golden OS images.

<details>
<summary>All <code>set</code> options &amp; batch <code>deploy.bat</code> template</summary>

| Setting | Value | In the window / Notes |
|---|---|---|
| `relay` | relay code `rcr1…` | Private Relays (repeatable, auto-selects best route) |
| `allow` | `rcb1…` / `rc1…` / 64-char device ID | Recommend `rcb1…` batch code (auto-adds to controller across LAN/WAN); device ID only enables local auto-accept |
| `revoke` | device ID or `rc1…` code | Revoke controller authorization and disconnect active sessions |
| `public` / `lan` | `on` / `off` | Public Relay Assist / LAN Discovery |
| `name` | name (`""` for computer name) | Device Name |
| `language` | `auto` / `zh` / `en` | Language |
| `boot` / `lock` / `awake` | `on` / `off` | Auto-start / Lock-screen / Keep awake (service) |
| `host-only` | `on` / `off` | Host Only (hides controller UI) |
| `fleet` | `on` / `off` | Show / hide Fleet & remote-config UI in Settings |
| `ai-admin` | `on` / `off` | Allow AI / CLI `--admin` elevation (on by default, requires service) |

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

- Check **Settings → Check for Updates** or run `remote-control update` to upgrade manually (GitHub + CNB mirrors).
- Licensed under AGPL-3.0, see [LICENSE](LICENSE). Community: [GitHub Discussions](https://github.com/Peteroooooooo/remote-control/discussions) · [Telegram](https://t.me/+ajbWIp_ct8kwNzc0).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.
