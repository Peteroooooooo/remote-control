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
    <a href="https://cnb.cool/peteroooooooo/remote-control/-/releases"><strong>CNB Mirror</strong></a> ·
    <a href="https://peteroooooooo.github.io/remote-control/?lang=en"><strong>Live Demo →</strong></a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/lobby-devices-en-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/lobby-devices-en-light.png" />
    <img src="docs/images/lobby-devices-en.png" width="800" alt="Remote Control Lobby" />
  </picture>
</div>

> [!IMPORTANT]
> **Updating**: Major versions are **not backward-compatible**—update **desktops, mobile, and `rc-relay`** together.

---

## Key Highlights

- **High-FPS & Hi-Fi Audio**: Win / macOS / Linux up to 4K 144 fps, 4:4:4, and lossless Hi-Fi (PCM24).
- **Tabs & Multi-Monitor**: Multi-tab sessions, pop-out windows, virtual displays, privacy, and unlock.
- **Mobile & Tablet PC Hub**: [Android](docs/guides/android.en.md) / [iOS](docs/guides/ios.en.md) / HarmonyOS with trackpad, touch, virtual KBM, and PiP.
- **Gamepad & Gaming**: Xbox 360 rumble, physical passthrough, and Android / HarmonyOS virtual pads.
- **Direct File & Clipboard**: E2E transfers across 6 platforms with resume, offline queue, and clipboard sync.
- **AI Agent & CLI**: One-click Skill for Claude Code / Codex—remote shells, files, and desktop GUI control.
- **Weak-Network Traversal**: Direct-first with EasyTier & `rc-relay`, backed by QUIC + BBRv3 + dynamic FEC.

---

## Performance Across Network Conditions

> **#1 in effective FPS across all 5 stages — in a league of its own under weak & cross-border networks**: Sustains **39.5–42.9 fps** under 10% burst loss and 150 ms cross-border latency — **2.0×–2.1× Parsec** and **1.8×–5.2× RustDesk**.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-en-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/bench-en-light.svg" />
    <img src="docs/images/bench-en-light.svg" width="840" alt="Effective Content FPS Comparison Across Network Conditions" />
  </picture>
</p>

<details>
<summary>Full benchmark table, freeze ratios, blackout recovery & test setup (2026-12-30)</summary>

Values show **effective content FPS / freeze ratio** (30 s per stage, measured via external optical frame-by-frame decoding):

| Scenario (Network Profile) | Remote Control | Parsec | RustDesk | Sunshine + Moonlight |
| --- | :---: | :---: | :---: | :---: |
| **LAN Baseline** (0% loss · unshaped) | **57.2** / 0.0% | 56.8 / 0.0% | 29.5 / 0.0% | 54.4 / 0.0% |
| **Mild Weaknet** (8M · 5% loss · 30ms) | **44.8** / 4.3% | 28.5 / 30.7% | 27.4 / **1.5%** | 9.1 / 81.7% |
| **Heavy Weaknet** (6M · 10% burst · 40ms) | **39.5** / 10.9% | 19.7 / 58.4% | 21.6 / **10.5%** | 0.3 / 99.3% |
| **Cross-Border** (6M · 5% loss · 150ms) | **42.9** / **9.7%** | 20.0 / 50.3% | 8.2 / 61.8% | 0.1 / 99.9% |
| **2s Blackout** (12M · 30ms · 2s drop) | **43.5** / 11.6% | 36.9 / 15.8% | 22.1 / **8.1%** | 0.2 / 99.4% |
| **Blackout Recovery** (time to first frame) | 1.65 s | 1.12 s | **1.07 s** | No recovery |

- **Notes**: A uniform 20 Mbps cap tests adaptive congestion control when bandwidth drops suddenly. **Moonlight** targets fixed-bitrate LAN game streaming without dynamic ABR, so it stalls when link bandwidth falls below its configured bitrate (manually lowering bitrate helps). **RustDesk** was configured with `H.265` and `custom-fps=60` (observed LAN ceiling ~30 fps) and excels in low-latency freeze control and blackout recovery. Metrics measure smoothness and freeze resistance only, not VMAF/SSIM visual quality.
- **Topology**: Host (Windows + WinDivert traffic shaping) → separate physical Viewer (Windows, Intel Arc QSV 60 fps zero-copy recording, `ff_drop ≤ 3` frames across 150 s).
- **Optical decoding**: 30 s 1080p60 GPU-rendered stress footage with a 19-cell Gray-code frame strip and sync beacon in the bottom band; overall decode rate ≥ 95.0% across all four tools.
- **5-stage gauntlet** (`seed=20261230`, 30 s per stage):
  - `Stage 0`: Unshaped LAN baseline
  - `Stage 1`: 8 Mbps, 5% loss, 30 ms delay, 120 ms queue
  - `Stage 2`: 6 Mbps, 10% burst loss (`burst=2`), 40 ms delay, 150 ms queue
  - `Stage 3`: 6 Mbps, 5% loss, 150 ms delay, 180 ms queue
  - `Stage 4`: 10 s (12M / 30ms / 0%) → 2 s 100% blackout → 18 s (12M / 30ms / 2%)
- **Reproduce**: Full benchmark harness, WinDivert network shaper, optical decoder, and raw results are open-sourced at [remote-desktop-arena](https://github.com/Peteroooooooo/remote-desktop-arena).

</details>

---

## Comparison

| | Remote Control | RustDesk | Sunshine / Apollo + Moonlight | Parsec | UU Remote |
| --- | --- | --- | --- | --- | --- |
| **Platforms** | 3 desktops (host & client); 3 mobile OSes (client) | Desktop + Android (host & client); iOS / Web (client) | Desktop hosts (Apollo Win-only); all clients | Win / Mac (host & client); Linux / Android / Web (client) | Win / Mac (Linux beta); mobile / Web (client) |
| **Account & Pricing** | No account · Open-source & free | No account · Open-source (Pro paid) | No account · Open-source & free | Login · Closed-source (Warp paid) | Login · Closed-source (VIP paid) |
| **Connection** | Direct · EasyTier · Self-hosted relay | Direct · Public / self-hosted relay | LAN / own VPN | P2P direct (relay on Teams only) | Built-in commercial relays |
| **Video & Audio** | 4K 144 fps · 4:4:4 · Hi-Fi | 4K 120 fps · 4:4:4 · AV1 | 4K 120+ fps · 4:4:4 · AV1 / HDR | 4K high-FPS (4:4:4 on Warp) | Free 1080p 30 fps · VIP 4K 144 / HDR |
| **Displays & Privacy** | Tabs / pop-out · Virtual · Privacy | Multi-monitor · Virtual · Privacy | Apollo virtual display (HDR) | Multi-monitor / virtual / privacy on Warp | Free privacy · VIP virtual display |
| **Mobile UX** | PC Hub · Trackpad/Touch · Virtual KBM / Gyro | Full-screen · Trackpad/Touch | Full-screen (Artemis adds trackpad) | Basic Android touch only | Full-screen · Game overlay (VIP) |
| **Gamepad** | Physical + virtual pad (rumble) | No | Multi-pad (PS gyro) + virtual | Multi-pad + co-op multiplayer | Physical + virtual pad |
| **AI / CLI** | Native CLI + desktop GUI control | Unofficial (community MCP) | No | No | `uuyc-cli` (devices / shell) |

> Note: Based on public information as of December 2026. PRs and Issues to correct anything outdated are welcome.

**When is another tool a better fit?**

- Need **mobile hosting / web client**, or store-distributed commercial suites → **RustDesk**.
- Primary goal is **AAA game streaming** (true HDR, AV1, PlayStation gyro) → **Sunshine / Apollo + Moonlight / Artemis**.
- Need **multi-user co-op / couch multiplayer**, drawing tablet pressure passthrough, or a web client → **Parsec**.
- Want **built-in commercial relay servers**, cloud game keymaps, kernel anti-cheat compatibility, or mic passthrough → **UU Remote**.

---

## Network Performance & Self-Hosted Relay

| Network Environment | Connection Method |
| --- | --- |
| Same LAN / Wi-Fi | Direct LAN (1–5 ms; `47820`/`47821 UDP`) |
| Home broadband / IPv6 / public IP | Direct / auto hole-punching |
| Strict corporate / campus network | **Enable EasyTier** (desktop/Android plugin, iOS/HarmonyOS built-in) |
| Blocked UDP or steadiest route | **Self-host `rc-relay`** (`7843/UDP` fast path, auto TCP fallback) |

> [!TIP]
> **Can't connect across networks? Try in order: Direct → EasyTier → Self-Hosted Relay**
>
> - **Public node limits**: Public relays handle discovery only (**no file transfers**); EasyTier public peers don't relay video.
> - **EasyTier**: Use the same room name & password (or QR); add a **self-hosted EasyTier relay** (with secure mode) if needed.
> - **Self-hosted `rc-relay`**: Lowest latency on all platforms ([Section 5](#5-deploy-a-private-relay-required-when-p2p-fails)), with auto-selection and failover.

- **Network Diagnostics**: **Settings → Network Diagnostics** or `remote-control doctor` checks IPv6, firewall, relays, and proxies.

---

## Quick Start

All packages are published on [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) and [CNB Mirror](https://cnb.cool/peteroooooooo/remote-control/-/releases).

### 1. Remote Desktop (Windows / macOS / Linux)

- **Windows**: Run `remote-control.exe` directly; install the service ([Section 3](#3-background-service--auto-start)) for UAC and lock-screen control.
- **macOS (13+)**: Unzip and move to `/Applications`; see [macOS Guide (Chinese)](docs/guides/macos.md) for permissions and keymaps.
- **Linux (amd64 / arm64)**: Use `.deb` to share a signed-in desktop, not the system login screen. For command-line servers, use `headless`. See the [Linux Packaging Guide](apps/remote-control/src/linux/PACKAGING.md).

LAN devices appear automatically; across networks, paste a code or scan QR, and mark **My Devices** for prompt-free access.

### 2. Control a Computer from Your Phone / Tablet (Android / iOS / HarmonyOS NEXT)

- **Android (10+)**: Install `remote-control.apk` for game mouse, virtual pad & KBM—see [Android Guide](docs/guides/android.en.md).
- **iOS / iPadOS (16+)**: Sideload `.ipa` or add AltStore [GitHub](https://github.com/Peteroooooooo/remote-control/releases/latest/download/altstore-source.json) / [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/altstore-source.json) source ([iOS Guide](docs/guides/ios.en.md)).
- **HarmonyOS NEXT (5.0+)**: Self-sign `.hap` via DevEco Studio or HDC, with built-in EasyTier.

> [!TIP]
> **Android Game Mouse**: Auto-switches 3D camera & menus; press `Ctrl+Alt+Shift+G` to toggle, **hold `Esc` 1s** to release.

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

- **Windows**: **Settings → Background Service → Install** (admin) for auto-start, UAC, and lock-screen control.
- **macOS**: Enable **Start at Login** (LaunchAgent in menu bar) with remote unlock for unlocked-session lock screens.
- **Linux**: In **Settings → Background**, enable **Start at Login**, then **Lock screen on auto-start** if desired. If the OS logs in automatically, the desktop remains accessible locally until it locks.

### 4. AI Agent & CLI

Install via **Settings → AI Integration → AI Skills → Install** so Claude Code / Codex can drive desktop GUIs or shells:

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
| `set [--key] <setting> <value> …` | Change settings (Win / macOS), see [section 6](#6-command-line-setup--batch-deployment) |
| `install-service` / `uninstall-service` / `restart-service` | Install / remove / restart background service (Win only, admin; `install-service` accepts `--allow`) |
| `service-status` | Show background service status (Win only) |
| `install-unlock-helper` / `uninstall-unlock-helper` | Install / remove lock-screen unlock helper (Linux desktop, `pkexec` / root) |
| `doctor` | Network diagnostics (desktop only, omitted on Linux headless) |
| `update` | Check and install updates (`--check` / `-y`; auto-replace on Win and writable macOS `.app`) |
| `id [--key]` / `host` | Print device ID / stay online headless |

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

1. Open `7843/TCP`, `7843/UDP` (relay & fast path), and `7842/UDP` (NAT hole-punching).
2. Copy `rcr1…` from `docker logs rc-relay` or `docker exec -it rc-relay ui` into **Settings → Private Relays**.
3. Home broadband / Pi: [Home Relay Guide](docs/guides/home-relay.en.md); custom domain & TLS: [apps/rc-relay/README.en.md](apps/rc-relay/README.en.md).

   <img src="docs/images/relay-tui.png" alt="Self-hosted Relay TUI" />

### 6. Command-Line Setup & Batch Deployment

Batch enrollment, remote config, relay sync, and upgrades for **Win / macOS / Linux**—full commands in [Batch Deploy Guide](docs/guides/remote-deploy.md).

- **GUI**: Open **Settings → Advanced · Batch Deploy & Fleet Ops**, pick target OS (Win / macOS / Linux desktop or headless) & permissions.
- **One-click**: Copy the generated PowerShell / shell command to run on target hosts (Windows can also export `deploy.toml`).
- **CLI** (Windows example; full cross-platform commands in the guide above):

```powershell
# Controller: issue a reusable batch code rcb1… (default 24h / 50 devices; 1–720h / 1–5000; revoke with --revoke)
remote-control code --batch

# Host: configure and install the background service (omit relay rcr1… on LAN-only setups)
remote-control set relay rcr1… public off host-only on allow <batch-code>
remote-control install-service
```

> Batch enrollment is **one-way**; exclude `%APPDATA%\remote-control\device.key` from golden OS images.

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
| `boot` / `lock` / `awake` | `on` / `off` | Start with the Windows service or at desktop login on macOS / Linux; allow lock-screen connections (Windows service or signed-in macOS / Linux desktop); keep awake on AC power (Windows / macOS) |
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

- **Auto-update (GitHub + CNB)**: Win / macOS / Android support in-app updates or `remote-control update`.
- **Manual upgrade**: Upgrade Linux `.deb` / `.tar.gz`; update iOS via AltStore or re-sign `.ipa`; re-sign HarmonyOS `.hap`.
- Licensed under AGPL-3.0, see [LICENSE](LICENSE). Community: [QQ Group](https://qm.qq.com/q/lFZXQWzKuW) · [Telegram](https://t.me/+ajbWIp_ct8kwNzc0) · [LINUX DO](https://linux.do/t/topic/3382510).
- **Feedback & Contributing**: Ideas, use cases, and bug reports are welcome via [Issues](https://github.com/Peteroooooooo/remote-control/issues); direct code PRs are not recommended due to rapid iteration — see [CONTRIBUTING.md](.github/CONTRIBUTING.md).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.
