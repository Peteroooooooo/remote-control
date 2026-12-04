<div align="center">
  <img src="apps/remote-control/assets/icon.svg" width="84" alt="Remote Control" />
  <h1>Remote Control</h1>
  <p><a href="README.md">简体中文</a> · <strong>English</strong></p>
  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Android%2010%2B%20%7C%20iOS%2016%2B%20(Beta)-475569?style=flat-square" alt="Platform" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-64748b?style=flat-square" alt="License" /></a>
  </p>
  <p><strong>Single-exe, P2P-first Windows remote desktop, terminal &amp; AI Agent control tool</strong></p>
  <p>Rust &amp; iroh · No accounts · 144 fps / 4:4:4 · Virtual &amp; Privacy Display · Self-hosted relay only</p>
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

- **Native AI Agent & CLI**: One-click Skill install lets Claude Code / Codex run commands and copy files across Windows PCs (even when locked or headless), plus inspect windows, capture screenshots, and drive desktop apps directly via `windows`, `shot`, and `ui` — with pooled connection reuse for fast calls, normal-user permissions by default, and opt-in elevation.
- **High-FPS Desktop & Virtual Displays**: GPU hardware codec, up to 144 fps, HEVC 4:4:4 crisp text (Windows), and lossless 24-bit PCM audio; built-in SudoVDA virtual display driver (one-click install when needed), cross-display window pulling, clipboard file/folder sync, and lock-screen / UAC control.
- **Privacy Screen**: One click blanks the host's physical monitors and locks out local mouse and keyboard input so nobody nearby can see or touch your session (available to **My Devices** only, with optional per-PC auto-enable on connect). If the connection drops for more than 12 seconds, Windows locks itself before turning the screens back on; crashes or reboots also recover displays automatically, and desktop icons stay where you left them.
- **Android PC Hub (~7.2 MB)**: Liquid Glass hub + macOS-style Dock + display switcher; supports **Trackpad & Direct-Touch modes**, two-finger scroll, stylus input, and 3-minute background keep-alive. See [Android Guide](docs/guides/android.en.md).
- **Native Glass UI, Portable Single Exe**: Native Windows 11 Acrylic / Mica Light, Dark, and custom ambient themes + QR share card; ~23 MB single `.exe`, zero accounts, no update nags.
- **Weak-Network Resilience & Multi-Relay Failover**: Built on QUIC with floored BBRv3 congestion control plus FEC and fast retransmission for steadier streams over mobile hotspots and cross-border links; self-hosted `rc-relay` adds a UDP fast path and fast multi-relay failover.
- **End-to-End Encrypted + Built-in Doctor**: QUIC TLS with local Ed25519 keys everywhere; built-in **Network Diagnostics** (`remote-control doctor`) inspects IPv6, NAT, firewall, and relays in one click.

---

## Comparison

| | Remote Control | RustDesk | Sunshine + Moonlight / Apollo | UU Remote | ToDesk / Sunlogin |
| --- | --- | --- | --- | --- | --- |
| **AI Agent / CLI** | **Native CLI + Remote GUI control (`exec`/`cp`/`windows`/`shot`/`ui` + Skill)** | None | None | None | None |
| **Video & Audio** | 144 fps · 4:4:4 · 24-bit lossless | Up to 120 fps · 4:4:4 | **120+ fps · 4:4:4 · True HDR** | Up to 4K 144 fps (paid tier) | Free tier caps quality / FPS |
| **Virtual & Multi-Display** | Built-in SudoVDA (on-demand install) + Privacy Screen + window pulling | Supported (IDD) | Supported (Apollo bundles SudoVDA; stock Sunshine needs driver) | Supported (paid tier) | Paid tier only |
| **Mobile UX** | PC Hub + Dock + **Trackpad / Direct-Touch modes** | Standard full-screen | Standard full-screen | Full-screen + game overlay | Standard full-screen |
| **Gamepad Support** | No | No | **Native multi-gamepad** | **Native gamepad / virtual pad** | Paid tier only |
| **Account & License** | No account · Open-source | No account · Open-source | No account · Open-source | Phone login · Closed-source | Account required · Closed-source / free limits |
| **Connection & Relay** | P2P first · **Self-hosted `rc-relay` only (no free relay)** | P2P first · free public or `hbbs`+`hbbr` | LAN / port-forward / VPN | Vendor servers | Vendor servers |
| **Transport & Weak Net** | **QUIC + dynamic FEC / congestion control + UDP relay** | TCP / KCP / WebRTC, no FEC (`hbbr` TCP-only) | Raw UDP + fixed FEC (no congestion control, LAN-focused) | Proprietary | Proprietary |
| **Platforms** | Windows 10/11 + Android 10+ / iOS 16+ (beta, controller only) | **Cross-platform** | **Cross-platform** | **Cross-platform** | **Cross-platform** |

---

## Current Limitations

- **Narrow platform coverage**: Desktop only supports **Windows 10/11 (x86_64)** — no macOS, Linux desktop, Windows ARM64, or web client (Linux is server-only for `rc-relay`). Mobile officially supports **Android 10+ (arm64) as a controller** (cannot be controlled), with no official iOS / iPadOS release (a sideload-only test build is maintained on the `ios` branch).
- **Basic hole-punching only, no free public relay**: Built-in `iroh` NAT traversal is kept intentionally lightweight, and public nodes only exchange addresses without forwarding media. On restrictive networks, try [EasyTier](https://github.com/EasyTier/EasyTier) first; if it still cannot punch through, **self-host `rc-relay`**.
- **Limited gaming & peripheral support**: No gamepad passthrough, no true HDR passthrough (HDR hosts are tone-mapped to SDR), no AV1 encoding, and no USB or printer redirection; HEVC 4:4:4 currently requires hardware support on both Windows ends.
- **One-way audio & single-window view**: Audio streams host → controller only (no mic passthrough); only one controller can drive a host at a time, and each viewer window shows one screen at a time (no tiled multi-monitor windows), with no Wake-on-LAN.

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
> To keep Remote Control clean and lightweight, it only bundles **basic NAT hole-punching** via `iroh` rather than a full mesh VPN stack. If direct connection fails on a restrictive network, **try the open-source [EasyTier](https://github.com/EasyTier/EasyTier) first** (once linked, Remote Control connects directly over the virtual adapter); if even EasyTier cannot punch through, deploy a self-hosted `rc-relay`.

- **Public nodes never relay traffic — private relay must be self-hosted**: Default public iroh nodes only exchange addresses for hole-punching (can be disabled in Settings) and never touch video or input. When P2P fails, **there is no free public media relay — you must run `rc-relay` yourself**.
- **Built for weak & cross-border links**: Everything runs over QUIC to avoid TCP head-of-line blocking, using floored BBRv3 (prevents rate collapse on a still desktop) and active probing to distinguish random packet loss from real congestion. Under hotspot or cross-border loss, it raises video Reed-Solomon FEC and audio RED redundancy instead of blindly tanking bitrate, and drops stale frames rather than queueing latency.
- **UDP relay fast path + fast multi-relay failover**: `rc-relay` prefers a **`7843/UDP` fast path** to avoid TCP-over-TCP head-of-line blocking, seamlessly falling back to `7843/TCP` when UDP is blocked (`7842/UDP` assists hole-punching), with concurrent IPv4/IPv6 dialing. Clients connect to all configured relays simultaneously, probe paths every 500 ms, fall back from a dropped direct path in ~2 s, pick by RTT/loss, and fail over an optional **Primary relay** in ~2.5 s (switching back after 30 s stable).
- **Network Diagnostics**: Run **Settings → Network Diagnostics** or `remote-control doctor` to check IPv6, firewall, TUN adapters, and relay reachability.

---

## Quick Start

### 1. Remote Desktop & Virtual Displays

Download `remote-control.exe` from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) and run it on both PCs:

- **LAN**: Click **Control** under **Temporary Devices** and wait for approval.
- **Across Networks**: Click **Copy Connection Code** (or the split QR button to show a QR code / copy a share card), then press `Ctrl+V` on the controller. Codes are single-use and valid for 1 hour.
- **Frequent Devices**: Click **Remember** to pair as **Trusted Devices**; promote to **My Devices** (`···` menu) for prompt-free double-click access.
- **Virtual Displays & Window Pulling**: Install the driver and create virtual screens on headless PCs in **Settings → Virtual Displays** or the viewer toolbar's display menu, and pull windows from other displays with one click.
- **Privacy Screen**: Available for **My Devices** only. Toggle it in one click from the **Displays** menu in the desktop toolbar or Android menu (requires the SudoVDA virtual display driver), or turn on **Auto-enable on connect** per PC so it blanks the host screen automatically every time you connect. Turning it on hides the desktop and blocks local mouse/keyboard input, then restores screens and desktop icon positions when turned off; if you disconnect for more than 12 seconds, Windows locks first before bringing the monitors back—and crashes or reboots recover displays automatically too.

### 2. Control a PC from Your Phone / Tablet

Install `remote-control.apk` (~7.2 MB, Android 10+, arm64). LAN PCs appear automatically; across networks, tap **+** to paste a code or **scan a QR code offline / pick a QR image from your gallery** (no Google Play Services required; long-press **+** for direct scan).

- Connects into the **PC Hub** (live preview + display switcher + running window cards + bottom Dock): tap once to focus, tap again for full screen. Full screen includes **Trackpad & Direct-Touch modes**, two-finger scroll, and stylus support — see the [Android Guide](docs/guides/android.en.md) for all gestures.

<p align="center">
  <img src="docs/images/android-hub-en.png" width="760" alt="Android PC Hub" />
</p>

### 3. Background Service

Enable in **Settings → Background Service → Install** (admin): adds boot auto-start, background presence, and lock-screen / sign-in / UAC control (lock-screen applies to **My Devices** only). Config lives in `%APPDATA%\remote-control`.

### 4. AI Agent & CLI

Install via **Settings → AI Integration → AI Skills → Install** on the controller PC so Claude Code / Codex can write code, troubleshoot, or drive desktop apps across your Windows PCs (**My Devices** run without prompts, and commands still work while locked or headless). For safety, even with the background service installed, commands run as a standard user by default — opt in to admin elevation on the host with `remote-control set ai-admin on` and pass `--admin`. Every call is logged locally for auditing.

The exe is not added to PATH; pass its full path on the CLI (in PowerShell: `& "D:\path\remote-control.exe" devices`):

```powershell
remote-control devices                                  # List online devices (supports --json)
remote-control shell laptop                             # Interactive remote PowerShell
remote-control exec laptop "git status"                 # Run a command (--shell / --stdin / --detach / --timeout)
remote-control cp .\src laptop:Desktop --exclude target # Copy files/folders (with excludes; reverse to download)
remote-control windows laptop --filter Notepad --wait 5 # List windows or wait for one to appear
remote-control shot laptop                              # Capture screenshot (JPEG by default; window/region/vdisplay)
remote-control ui laptop tree --hwnd 12345              # Inspect UI tree and drive apps via invoke/click/type
```

<details>
<summary>All CLI commands</summary>

| Command | What it does |
|---|---|
| `remote-control` | Open the lobby window |
| `devices` | List devices and online status (`--json`) |
| `shell <device>` | Interactive remote PowerShell |
| `exec <device> "<command>"` | Run a remote command (`--shell`, `--stdin`, `-f`, `--timeout`, `--detach`, `--admin`) |
| `cp <from> <to>` | Copy files/folders (`--exclude`, `--max-size`, `device:path` for remote side) |
| `windows <device>` | List remote windows (`--filter`, `--wait`, `--json`) |
| `shot <device> [out]` | Capture remote screen (JPEG by default; `--hwnd`, `--monitor`, `--region`, `--vdisplay`, `--format`) |
| `ui <device> <action>` | Drive remote GUI (`tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`) |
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

```powershell
remote-control set relay rcr1… public off host-only on   # Join private relay, disable public assist, host only
remote-control set allow <controller-id-or-rc1-code>     # Authorize controller for auto-accept (repeatable)
remote-control set relay rcr1A… relay rcr1B…             # Multiple relays with auto-selection
remote-control install-service                           # Install background service (admin)
```

<details>
<summary>All <code>set</code> options &amp; batch <code>deploy.bat</code> template</summary>

| Setting | Value | In the window / Notes |
|---|---|---|
| `relay` | relay code `rcr1…` | Private Relays |
| `allow` | 64-char hex device ID or `rc1…` code | Authorize controller as "My PC" (auto-accept); repeatable, hot-reloaded without restarting the service |
| `revoke` | device ID or `rc1…` code | Revoke controller authorization and disconnect active sessions |
| `public` / `lan` | `on` / `off` | Public Relay Assist / LAN Discovery |
| `name` | name (`""` for computer name) | Device Name |
| `language` | `auto` / `zh` / `en` | Language |
| `boot` / `lock` / `awake` | `on` / `off` | Auto-start / Lock-screen / Keep awake (service) |
| `host-only` | `on` / `off` | Host Only (CLI-only, hides controller UI) |
| `ai-admin` | `on` / `off` | Allow AI / CLI `--admin` elevation (off by default, requires service) |

> Copy your controller's 64-char Device ID under **Settings → This Device → Device ID** (PC or Android), run `remote-control id` on the controller PC, or pass its `rc1…` connection code.

Place `deploy.bat` next to `remote-control.exe` (**Run as administrator** if installing the service):

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on allow <controller-id-or-rc1-code>
"%~dp0remote-control.exe" install-service
pause
```

To authorize additional ops machines or revoke an old one later (live, no service restart needed):

```powershell
remote-control set allow <second-controller-id-or-rc1-code>
remote-control set revoke <old-controller-id>
```

</details>

---

## Updating & License

- Check **Settings → Check for Updates** or run `remote-control update` whenever you want to upgrade (GitHub + CNB mirrors), with zero background popups. **On major releases, update all Windows PCs, Android devices, and self-hosted relays together.**
- Licensed under AGPL-3.0, see [LICENSE](LICENSE).
