# Android Controller Guide

<p><a href="android.md">简体中文</a> · <strong>English</strong></p>

Control a Windows PC from an Android phone or tablet. The PC runs `remote-control.exe` as usual; the phone only controls, it cannot be controlled.

- Install: download the latest `remote-control.apk` (~7.2 MB) from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases). Requires Android 10+ on 64-bit ARM (arm64).
- Update: gear icon (top right) → **Check for Updates**. The app only checks when you tap it and never shows prompts on its own. Some systems (e.g. ColorOS) show risk warnings and ask for the lock-screen password during install; that is system behavior.
- Appearance & Language: gear icon → **Appearance & Language** supports **System / Light / Dark** themes and **System / 中文 / English** UI.

> [!IMPORTANT]
> **Version Compatibility**: Major releases are **not guaranteed to stay compatible with older versions**. When updating across major versions, please **update all Windows PCs, Android devices, and self-hosted `rc-relay` servers together** to avoid connection failures or mid-session disconnects.

---

## 1. Connecting

- **Same LAN**: PCs appear under **Available PCs** automatically. Tap one to connect; the PC asks for permission.
- **Across networks (paste or QR scan)**: on the PC, click **Copy Connection Code** or the split QR button to display a QR code / copy a share image. On the phone tap **+** to paste an `rc1…` code, or **scan the QR code offline (`zxing-cpp`, no Google Play Services required) / pick a QR image from your gallery** (long-press **+** to open the scanner directly).
- **Self-hosted relay**: tap **+** and paste or scan an `rcr1…` relay code. PCs on the same relay become reachable. With multiple relays configured, the app automatically picks the best one by RTT and loss; you can also choose an optional **Primary Relay** in Settings (automatically fails over if the primary degrades and switches back after 30 s stable; combining a primary relay with **Relay only** pins traffic to that relay for testing).
- **Cancel while waiting**: pressing Back once while waiting for approval on the PC cancels immediately and dismisses the prompt on the PC.
- **Remember**: tap **Remember** on a device card; once the PC agrees, both sides keep each other. From then on, tap to connect whenever the PC is online (also with the lobby window closed, if the background service is installed). The `···` button on a card re-checks the connection or forgets the device.
- **Device name**: gear → **Device Name**. This is the name the PC shows for this phone; leave it empty to use the phone model.

## 2. After connecting

You land on the PC's home page (**Liquid Glass PC Hub**): the top bar shows the PC name, connection route & latency (`Direct / Relay · ms`), and a multi-display switcher (with a `+` button to add a virtual display), with a live desktop preview, running window cards, and a macOS-style app Dock below.

- Tap the desktop preview to control the whole desktop full screen.
- Tap a window card or Dock app icon once to bring it to the front in the preview; tap it again (or double-tap) to open it full screen.
- The system back gesture returns from full screen to the home page. On the home page, back once more shows a hint; swipe again to disconnect and return to the PC list.
- **Background keep-alive**: while connected, a foreground notification (with a **Disconnect** action when expanded) keeps the session alive when you switch to another app while the PC pauses video. Returning within 3 minutes resumes immediately without reconnecting; staying away for more than 3 minutes disconnects cleanly. On the device list there is no notification and no background redialing.

<p align="center">
  <img src="../images/android-hub-en.png" width="760" alt="Android PC Hub" />
</p>

## 3. The capsule at the top of full screen

| Button | Action |
|---|---|
| ← | Back to the home page |
| Trackpad / Touch | Switch between trackpad mode and direct-touch mode (below) |
| `1.0×` | Current zoom; appears when zoomed, tap to reset |
| ⌨ | Opens the shortcut bar and input box without automatically popping up the phone IME (tap **Phone KB** / **PC KB** or the input box as needed); both wheels remain visible while typing |
| ⟳ | Rotate between landscape and portrait |
| `…` | Connection stats (latency, fps, Direct/Relay), quality (resolution / fps / bitrate cap), Displays & **Privacy Screen** (**My Devices** only, with auto-enable on connect), Relay only, and "Show FPS & latency" (persistent corner HUD) |

## 4. Trackpad mode

The phone screen works like a laptop trackpad and moves a mouse cursor. Best for precise clicks and dragging windows.

| Gesture | Result |
|---|---|
| One-finger slide | Move the cursor (stops immediately on lift, no inertial glide) |
| One-finger tap | Left click |
| Double-tap and lift (two quick taps) | Left double-click (e.g. maximize a title bar, open a file) |
| Tap, then immediately press and drag | Left-button drag (move windows, drag files, select regions — without triggering a double-click) |
| One-finger hold for 0.35 s, then lift | Right click (dedicated to right-click, never drags) |
| Two-finger tap | Right click |
| Two-finger parallel slide (vertical / horizontal, even when zoomed) | Scroll the PC page |
| Two-finger spread / pinch | Zoom the local canvas (with subtle viewport framing while zooming) |
| Three-finger tap | Show / hide the keyboard shortcut bar |

- **Bottom-right scroll wheel**: a hollow click-wheel ring handles one-handed vertical and horizontal scrolling—tap for one notch, hold for continuous scroll—without conflicting with two-finger zoom.
- **Bottom-left pan wheel (when zoomed in)**: pushing it pans the zoomed viewport while the cursor stays anchored on screen, making small buttons easy to hit.

## 5. Direct-touch mode

Your finger lands exactly where it touches on the PC screen, like a touchscreen laptop. Best for large buttons and browsing.

| Gesture | Result |
|---|---|
| One-finger tap | Left click at finger position |
| One-finger press and drag | Immediate left-button drag (drag files, windows, or selections with no hold delay; auto-pans near screen edges) |
| One-finger hold for 0.35 s then lift / Two-finger tap | Right click (two-finger tap acts at the midpoint of both fingers) |
| Two-finger parallel slide (vertical / horizontal, even when zoomed) | Scroll the PC page (aligned to the window at the two-finger midpoint) |
| Two-finger spread / pinch | Zoom the local canvas |
| Three-finger tap | Show / hide the keyboard shortcut bar |

When zoomed in, the **bottom-left pan wheel** also appears (pans the viewport only, without moving the PC mouse); the **bottom-right scroll wheel** handles one-handed scrolling (aligned to your last tap region). Styluses work, including the eraser end.

## 6. What the circles mean

Each tap shows a circle under your finger telling you what the PC received:

| Circle | Meaning |
|---|---|
| White ripple | Left click |
| Yellow ripple | Right click / long-press ready |

## 7. Keyboard and shortcuts

Tap ⌨ on the capsule or tap with three fingers to open the translucent top shortcut bar and input box without automatically popping up the phone IME. Choose the **phone keyboard** (keeping your current default IME and layout) or expand the **full PC keyboard**; both wheels stay visible while typing:

- **Text input**: type in the top draft box and tap `Send` (or the keyboard send action) to send text to the PC; tap `↵` to send Enter directly. When the box is empty, Backspace and Enter pass through to the PC immediately.
- **Quick shortcuts**: `Copy`, `Paste`, `Undo`, `All`.
- **Full PC keyboard**: expand for `Esc`, `Tab`, F1–F12, arrows, `Home` / `End`, `Del`, etc.
- **`Ctrl` / `Alt` / `Shift` / `Win`**: tap once (light blue) to apply to the next key only, e.g. `Ctrl` then `C`. Double-tap (solid blue) to keep it held; tap again to release.
