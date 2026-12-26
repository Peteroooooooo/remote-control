<div align="center">
  <img src="apps/remote-control/assets/icon.svg" width="84" alt="Remote Control" />
  <h1>rcY · Remote Control</h1>
  <p><a href="README.md">简体中文</a> · <strong>English</strong></p>
  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20macOS%2013%2B%20(Beta)%20%7C%20Linux%20(Beta)%20%7C%20Android%2010%2B%20%7C%20iOS%2016%2B%20(Beta)-475569?style=flat-square" alt="Platform" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-64748b?style=flat-square" alt="License" /></a>
  </p>
  <p><strong>Open-source, account-free cross-platform remote desktop, terminal &amp; AI Agent control tool</strong></p>
  <p>Rust &amp; iroh · Windows / macOS / Linux Cross-Control · 4K / 144 fps / 4:4:4 · Two-Way File Transfer<br />Virtual &amp; Privacy Display · Xbox Gamepad &amp; Virtual KBM · Self-hosted relay</p>
  <p>
    <a href="https://github.com/YChen0317/rcY/releases"><strong>rcY Releases</strong></a> ·
    <a href="docs/RCY_MOD_GUIDE.md">rcY Guide</a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/lobby-devices-en-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/lobby-devices-en-light.png" />
    <img src="docs/images/lobby-devices-en.png" width="800" alt="Remote Control Lobby" />
  </picture>
</div>

**rcY 1.4.0-rc.1** targets Windows x64 hosts with Windows x64, macOS ARM64 and Android ARM64 controllers. Look for the matching pre-release on [rcY Releases](https://github.com/YChen0317/rcY/releases). Check the assets listed for that version. Upstream builds lack the rcY extensions.

On Windows and Mac, open **Plugins** for [KVM, Remote SSH and Remote Files & Sync](plugins/README.md). Upgrade both ends together to keep SSH sessions independent of desktop drag and drop. Android can remember virtual displays and scaling. See the [rcY guide](docs/RCY_MOD_GUIDE.md) and [release checklist](docs/RELEASE_CHECKLIST.md), both in Chinese.

> [!IMPORTANT]
> **Before upgrading**, back up settings, indexes and destination files. One-way sync overwrites matching paths and leaves deletions local. Legacy watches stay paused even with `enabled: true`. Review the destination and choose **Start watching** to resume them on startup. Cross-version connections can fail, so check any self-hosted relay too.

---

## Key Highlights

- **High-FPS Cross-Platform Desktop**: Windows, macOS (Beta), and Linux (Beta, X11 / Wayland & headless) can all host and control—up to 144 fps, 4:4:4 crisp text, lossless audio (including muted-host capture on Windows/macOS), two-way file clipboard, custom hotkeys & boss key (quick hide), and cross-monitor window pulling. Windows hosts also support virtual displays (60–240Hz), per-monitor scaling, pop-out windows, game mouse, and lock-screen control.
- **Two-Way File & Text Transfer**: Send files, folders, and text across Windows, macOS, Linux, Android, and iOS with resumable transfers, offline queued delivery, accept/decline prompts, custom save folders, and live lock-screen/permission revocation.
- **Privacy Screen** hides the Windows or macOS host display, blocks local input and can attempt to lock on disconnect. Windows recovery may reveal an unlocked desktop if locking fails. Test with someone present at the host.
- **Mobile & Tablet PC Hub**: Both Android and iOS (Beta) control Windows, macOS, and Linux with a live desktop & window hub, Trackpad / Direct-Touch modes, floating keyboard, and external mouse/keyboard. Android adds two-way clipboard sync, virtual display refresh-rate selection, native multitouch, virtual gamepads, and Virtual KBM with FPS/MMO presets, custom layout editor, radial shortcuts, turbo, gyro aiming, and share codes ([Android Guide](docs/guides/android.en.md)); iOS adds Picture-in-Picture and Apple Pencil ([iOS Guide](docs/guides/ios.en.md)).
- **Xbox Gamepad**: Windows hosts support physical controller passthrough and Android on-screen virtual gamepads (up to 4 slots with rumble).
- **Native AI Agent & CLI**: One-click Skill install lets Claude Code and Codex do two things across your machines—**directly click and drive desktop apps like a human** (screenshots, UI element recognition, clicking & typing without needing a CLI) and **run remote shell commands & file transfers**.
- **Lightweight & Account-Free**: One ~24 MB portable Windows exe, a native macOS app ([macOS Guide (Chinese)](docs/guides/macos.md)), and Linux `desktop` / `desktop-legacy` (`.deb`) & `headless` (`.tar.gz`) packages—no sign-in required, with custom themes and QR pairing.
- **Steady on Weak Networks & Built-in EasyTier Plugin**: End-to-end encrypted over QUIC so hotspots and cross-border links stay smooth. When direct connections are blocked, Windows and Android can install the built-in **EasyTier** plugin in one click (enter the same room name and password, or scan the room QR code), or self-host `rc-relay` with automatic multi-relay failover and built-in Network Diagnostics.

---

## Comparison

| | Remote Control | RustDesk | Sunshine / Apollo + Moonlight | UU Remote | ToDesk / Sunlogin |
| --- | --- | --- | --- | --- | --- |
| **Platforms** | Win + macOS / Linux (Beta); Android + iOS (Beta, controller only) | All platforms (incl. Web) | All platforms (Apollo host is Win-only) | All platforms | All platforms |
| **Account & Pricing** | No account · Open-source & free | No account · Open-source (Pro paid) | No account · Open-source & free | Login required · Closed-source (VIP for high quality) | Account required · Closed-source (paid tiers) |
| **Connection** | Direct first · Built-in EasyTier plugin (Win / Android) · Self-hostable relay | Direct first · Free public relays or self-hosted | LAN / own VPN (no relay) | Built-in commercial relays | Built-in relays; Sunlogin adds wake hardware |
| **Video & Audio** | Up to 4K 144 fps · 4:4:4 · High-bitrate Opus audio (no HDR / mic) | Up to 120 fps · 4:4:4 · AV1 | 120+ fps · 4:4:4 · AV1 & True HDR | Free: 30 fps (with mic); VIP: 4K 144 fps / HDR | Free: 1080p 30 fps; Paid: 4K 144 Hz / HDR |
| **Displays & Privacy** | Privacy Screen + window pulling; virtual screens & scaling Win-only | Virtual display + Privacy Mode + multi-monitor | Apollo auto virtual displays (with HDR) | Free privacy screen; VIP virtual & secondary displays | Virtual display & privacy screen (mostly paid) |
| **Mobile UX** | PC Hub + Trackpad/Touch; Android adds virtual gamepad & custom Virtual KBM, iOS adds PiP & Pencil | Full-screen + trackpad/touch | Full-screen; Artemis adds trackpad/touch | Full-screen + game overlay (VIP cloud keymaps) | Full-screen + trackpad / Bluetooth KB & mouse |
| **Gamepad** | Xbox 360 + rumble (Win host only) | No | Multi-gamepad (incl. PS gyro) + virtual pad | Free physical & virtual gamepad | Gamepad mapping (mostly paid) |
| **AI / CLI** | Native CLI (shell, files, GUI control) for Claude Code / Codex | No official CLI (third-party MCPs exist) | No | Built-in `uuyc-cli` (devices & shell) | No official CLI |

> Note: Based on public information as of December 2026. PRs and Issues to correct anything outdated are welcome.

**When is another tool a better fit?**

- Need **mobile hosting / web client**, or a **notarized, out-of-the-box commercial macOS / Linux suite** → **RustDesk** or commercial tools.
- Primary goal is **AAA game streaming** (true HDR, AV1, PlayStation gyro) → **Sunshine / Apollo + Moonlight / Artemis**.
- Want **built-in commercial relay servers**, cloud game keymaps, kernel-level anti-cheat game compatibility, or wake hardware → **UU Remote, ToDesk, or Sunlogin**.

---

## Current Limitations

- **Platforms & Beta**: No Windows ARM64 or web client yet; mobile devices can only control computers, not be controlled. macOS, Linux, and iOS are currently in Beta—macOS and Linux do not yet support virtual displays, gamepads, or auto-updates (Linux desktop also lacks Privacy Screen and relies on system FFmpeg / PipeWire or X11 libraries), and iOS requires sideloading.
- **No official free relay servers**: Relies on direct connections and hole-punching by default. On strict corporate or campus networks, Windows and Android can install the built-in [EasyTier](https://github.com/EasyTier/EasyTier) plugin right inside **Plugins** (just use the same room name and password); on macOS, Linux, or iOS, set up EasyTier manually or self-host `rc-relay`.
- **Video & peripherals**: No true HDR, AV1 encoding, or USB / printer redirection; gamepad support emulates Xbox 360 on Windows hosts only (no PS gyro and no official cloud game-keymap library; Android supports local custom Virtual KBM with share codes); uses OS user-mode input without kernel drivers, so strict anti-cheat games may block input.
- **Audio & sessions**: Audio streams one way from the remote computer (no mic passthrough); only one controller can connect at a time, and Wake-on-LAN is not supported.

---

## Network Performance & Self-Hosted Relay

| Network Environment | Connection Method |
| --- | --- |
| Same LAN / Wi-Fi | Direct LAN (1–5 ms) |
| Home broadband / IPv6 or public IP | Direct / automatic hole-punching |
| Strict corporate or campus networks | **Enable the built-in EasyTier plugin** (Win / Android); manual mesh on other platforms |
| Still blocked, UDP blocked by firewall, or want the steadiest link | **Self-host `rc-relay`** (auto TCP fallback if UDP is blocked) |

> [!TIP]
> **Can't connect across networks? Try in this order: Direct → EasyTier Plugin → Self-Hosted Relay**
>
> - **No free public relay**: Public nodes only help devices find each other—video, audio, and input never pass through them.
> - **Easiest fix (Windows / Android)**: Open **Plugins → EasyTier** inside the app, click **Install**, and enter the **same room name and password** on each device (or scan the room QR code). Devices discover and connect to each other automatically—direct first, falling back to public or custom peers when blocked, with no separate third-party app to install.
> - **Lowest latency / all platforms**: Deploy your own `rc-relay` server ([Section 5](#5-deploy-a-private-relay-required-when-p2p-fails)) for dedicated bandwidth and full macOS / Linux / iOS support.

Desktop nodes prefer UDP port `47820` so paired devices can reconnect at a stable LAN or VPN address. If the port is unavailable, the OS assigns a free port. This does not fix the router's public NAT port.

- **Weak-network & cross-border optimization**: Runs end-to-end over QUIC with congestion control and dynamic FEC to stay smooth and low-latency over mobile hotspots and unstable links.
- **UDP fast path & multi-relay failover**: `rc-relay` prefers `7843/UDP` (auto-falling back to TCP when blocked) and supports multiple relays with automatic best-route selection and failover.
- **Network Diagnostics**: Run **Settings → Network Diagnostics** or `remote-control doctor` to check IPv6, firewall, and relay reachability in one click.

---

## Quick Start

### 1. Remote Desktop (Windows / macOS / Linux)

- **Windows x64** — Download `remote-control.exe` from [rcY Releases](https://github.com/YChen0317/rcY/releases) and run it directly. Double-clicking runs as a standard user. To control elevated/admin windows (Task Manager, installers, etc.), see UAC prompts, send `Ctrl+Alt+Del`, or unlock the lock screen, install the background service ([Section 3](#3-background-service--auto-start)).
- **macOS 13+ (Beta)** — Extract `remote-control-macos-arm64.zip` and move `Remote Control.app` to `/Applications`. Intel Macs need a separate build or a release with an `x86_64` asset. See the [macOS Guide](docs/guides/macos.md) for permissions and keymaps.
- **Linux (Beta, amd64 / arm64)** — Choose a separate `linux` or `all` build. Use `desktop` for X11 and Wayland Portal, `desktop-legacy` for X11 on older systems, or `headless` for a command-line host. See [Linux Packaging](apps/remote-control/src/linux/PACKAGING.md).

Computers on the same LAN appear automatically—click **Control** to connect. Across networks, copy the host's connection code (or QR code) and press `Ctrl+V` / `⌘V` on the controller. Click **Remember** and mark frequent devices as **My Devices** for prompt-free access; virtual displays (60–240Hz), per-monitor scaling, pop-out windows (Windows hosts only), window pulling, muted-host audio capture (Windows/macOS), Privacy Screen, and custom hotkeys / boss key (quick hide) are available in the toolbar menus and Settings.

### 2. Control a Computer from Your Phone / Tablet (Android & iOS Beta)

Both mobile apps control **Windows, macOS, and Linux** hosts (automatically switching to Mac keymaps and shortcuts on Mac hosts) and exchange files, photos, and text both ways:

- **Android 10+ ARM64** — Install the signed `remote-control.apk` from the matching release for LAN discovery, offline QR scan, PC Hub, two-way clipboard sync, Trackpad / Direct-Touch modes, virtual display refresh-rate selector, external keyboard & game mouse, virtual gamepads, and Virtual KBM (built-in FPS/MMO presets, custom layout editor, radial shortcuts, turbo, gyro aiming, share-code import/export)—see the [Android Guide](docs/guides/android.en.md).
- **iOS / iPadOS (Beta, iOS 16+)** — Choose a separate `ios` or `all` build and sign the IPA before sideloading for PC Hub, live Picture-in-Picture (PiP), Apple Pencil, and iPad external keyboard & mouse—see the [iOS Guide](docs/guides/ios.en.md).

> [!TIP]
> **Android External Keyboard & Game Mouse**: Plug in or pair a Bluetooth/USB keyboard and mouse to control your PC directly. 3D camera lock and in-game menus **switch automatically** by default; if a game won't turn the camera, toggle **Game Mouse** in Control Center or press `Ctrl+Alt+Shift+G` to take over manually. Tap `Esc` to send it to the PC (open menus / cancel), or **hold `Esc` for 1 second** to force-release the pointer.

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

- **Windows**: Enable in **Settings → Background Service → Install** (admin) for boot auto-start, background presence, and elevated/admin windows, UAC, sign-in, and lock-screen control (lock-screen applies to **My Devices** only). Config lives in `%APPDATA%\remote-control`.
- **macOS (Beta)**: No system daemon—enable **Start at Login** in Settings to install a per-user LaunchAgent that runs hidden in the menu bar. Data lives in `~/Library/Application Support/remote-control`; pre-login (FileVault), sign-out login window, and lock-screen capture are not supported.
- **Linux (Beta)**: Supports windowless hosting via `remote-control host` or `systemd --user`; headless servers can install the `headless` package for remote shell and file transfers.

### 4. AI Agent & CLI

Install via **Settings → AI Integration → AI Skills → Install** on the controller so Claude Code / Codex can work across your machines (**My Devices** run without prompts). It covers two things:

- **Direct desktop GUI control (no CLI needed, Windows hosts)**: AI can see the screen, read buttons and inputs inside any window, and **click, type, scroll, and switch windows** directly—handy for GUI apps that have no command-line interface, even on a locked or headless PC.
- **Remote shell & file transfer (Windows / macOS / Linux)**: Open a remote shell, run commands, and copy files or folders both ways.

For safety, actions run as a standard user by default and every call is logged locally; elevation requires `--admin` (or disable it completely with `remote-control set ai-admin off`).

Common commands (on Windows, pass the full path to `remote-control.exe`):

```powershell
# 1. Direct desktop GUI control (Windows host)
remote-control shot laptop                              # Capture the screen
remote-control windows laptop --filter Notepad --wait 5 # Find a window
remote-control ui tree laptop --hwnd 12345              # Inspect UI buttons/controls, then click or type directly

# 2. Remote shell & file transfer (Windows / macOS / Linux)
remote-control devices                                  # List online devices
remote-control shell laptop                             # Open a remote shell
remote-control exec laptop "git status"                 # Run a command
remote-control cp .\src laptop:Desktop --exclude target # Copy files/folders (reverse to download)
```

<details>
<summary>All CLI commands</summary>

| Command | What it does |
|---|---|
| `remote-control` | Open the lobby window |
| `devices` | List devices and online status (`--json`) |
| `view <device>` | Open a remote desktop session window directly |
| `code` | Print a one-time connection code `rc1…` (`--json`); add `--batch` on a controller to issue a reusable batch enrollment code (`--ttl` / `--max-devices` / `--revoke`) |
| `shell <device>` | Interactive remote shell (PowerShell on Windows, zsh on macOS, login shell on Linux) |
| `exec <device> "<command>"` | Run a remote command (`--shell`, `--stdin`, `-f`, `--timeout`, `--detach`; `--admin` Windows only) |
| `cp <from> <to>` | Copy files/folders (`--exclude`, `--max-size`, `device:path` for remote side) |
| `windows <device>` | List remote windows (`--filter`, `--wait`, `--json`) |
| `shot <device> [out]` | Capture remote screen (Windows host only; JPEG by default; `--hwnd`, `--monitor`, `--region`, `--vdisplay`, `--format`) |
| `ui <action> <device>` | Drive remote GUI (Windows host only; `tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`) |
| `vdisplay <action>` | Manage local virtual displays and driver (Windows only; `status` / `install` / `uninstall` / `add` / `list` / `close`) |
| `deploy --config <file>` | Provision settings and install the service from `deploy.toml` (Windows only) |
| `set <setting> <value> …` | Change settings, see [section 6](#6-command-line-setup--batch-deployment-windows-hosts-only) |
| `install-service` / `uninstall-service` | Install / remove background service (Windows only, admin) |
| `service-status` | Show background service status (Windows only) |
| `doctor` | Diagnose IPv6, firewall, TUN, and relays |
| `kvm` / `rcy-config` | Configure KVM, allowed networks and session settings. Press `F12` to return locally |
| `wsl-ssh-config` / `wsl-proxy` / `wsl-tunnel` | Generate settings and reach WSL on a Windows host through OpenSSH or a local port |
| `sync <device> <folder>` | Push changes one way. `--watch` monitors changes and `--verify` recomputes hashes before sending differences |
| `update` | Desktop self-update is disabled in rcY. Download builds manually |
| `id` / `host` | Print device ID / stay online headless |

</details>

### 5. Deploy a Private Relay (Required When P2P Fails)

The relay uses separate `relay-v*` tags. The example uses `latest` for stable images. If only a release candidate is available, check that its relay image has been published and use the matching image tag, such as `1.4.0-rc.1`.

```yaml
services:
  rc-relay:
    image: ghcr.io/ychen0317/rc-relay:latest
    container_name: rc-relay
    restart: unless-stopped
    network_mode: host
    volumes:
      - rc-relay:/var/lib/rc-relay

volumes:
  rc-relay:
```

1. Open `7843/TCP`, `7843/UDP` (relay & UDP fast path), and `7842/UDP` (NAT hole-punching) in your firewall / cloud security group.
2. Copy the relay code `rcr1…` from `docker logs rc-relay` or `docker exec -it rc-relay ui` into **Settings → Private Relays** (or include it in `deploy.toml` / `set relay` for batch deployment).
3. For Raspberry Pi / home broadband setups see [Home Broadband Relay Guide](docs/guides/home-relay.en.md); for custom domains & TLS see [apps/rc-relay/README.en.md](apps/rc-relay/README.en.md).

   <img src="docs/images/relay-tui.png" alt="Self-hosted Relay TUI" />

### 6. Command-Line Setup & Batch Deployment (Windows Hosts Only)

Windows supports batch enrollment and remote changes to settings and relays. Remote upgrades are disabled in rcY. See the [Batch Deployment & Fleet Ops Guide (Chinese)](docs/guides/remote-deploy.md).

- **GUI (share to run on target PCs)**: Enable the Fleet panel on your controller with `remote-control set fleet on`, then export `deploy.toml` (or copy the PowerShell command) and run it on target PCs to install the service and auto-enroll with zero prompts on either side.
- **CLI deployment**:

```powershell
# Controller: issue a reusable batch code rcb1… (default 24h / 50 devices; revoke anytime with --revoke)
remote-control code --batch

# Host: configure and install the background service (omit relay rcr1… on LAN-only setups)
remote-control set relay rcr1… public off host-only on allow <batch-code>
remote-control install-service
```

> Batch enrollment is **one-way** (only the controller can connect and change settings without prompts). Exclude `%APPDATA%\remote-control\device.key` when capturing golden OS images.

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

- Get desktop builds from [rcY Releases](https://github.com/YChen0317/rcY/releases). Windows builds have no Authenticode signature. macOS bundles use ad hoc signing and are not notarized. Desktop self-update is disabled until rcY ships signed updates.
- Verify the download against `SHA256SUMS`. Before switching builds, stop sync, exit the app and stop any related background services. Keep the old build and a matching configuration backup. To roll back, restore both and recover overwritten files separately. See [Upgrade and rollback (Chinese)](docs/RCY_MOD_GUIDE.md#升級與回退).
- The Android release uses `com.rc.android`. In-app updates check stable releases and require the same certificate and a higher version code. `1.4.0-rc.1` uses `100400001`, below `100400099` for `1.4.0`. A package signed by a different key cannot replace the installed app. Uninstalling clears app data. Use `com.rc.android.debug` for side-by-side testing.
- EasyTier is an optional external plugin. Windows and Android still use the [upstream plugin](https://github.com/Peteroooooooo/rc-easytier-plugin) and its CNB mirror. These sources distribute only the plugin.
- rcY is a fork of [Remote Control](https://github.com/Peteroooooooo/remote-control) under [AGPL-3.0](LICENSE). Find the corresponding source under [rcY tags](https://github.com/YChen0317/rcY/tags).
