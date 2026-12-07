# Remote Control for iOS / iPadOS

A controller app for iPhone and iPad, ported from the Android app (`apps/rc-android`). It
controls a Windows PC running `remote-control.exe`; the phone or tablet is only the controller.

The network engine is the same Rust code as on Android: `crates/rc-ios` puts a C ABI over the
engine in `crates/rc-android` (LAN discovery, `rc/meet/1` handshake, QUIC session, input). The UI
is SwiftUI + UIKit, video is decoded by VideoToolbox through `AVSampleBufferDisplayLayer`.
Use the **v1.0.4+ (or v0.5.7+) Windows host** with iOS 0.5.5. Upstream removed legacy message layouts and
native touch injection in this protocol revision. Compatibility with v0.5.6 or older hosts
is not guaranteed; upgrading the iOS app does not upgrade the PC.

## What works (iOS 0.5.5, host v1.0.4+)

- Computer list: LAN computers show up by themselves (with a Local Network permission check
  and Settings shortcut if access was denied); `rc1…` connection codes and `rcr1…` relay codes
  can be scanned with the camera or pasted, then confirmed with Add. The scanner has a
  framing guide and a torch control on supported devices. Device actions include remember,
  agree, refuse, forget, and retry (including `unreachable` and live direct-upgrade status).
- Hub after connecting: live desktop preview, stable-order cards for the PC's running windows
  with thumbnails and app icons, a dock that floats one app's windows to the top, monitor
  switch, floating remember-request banner, and double-tap back guard while live. Tap a card to
  bring the window to the front, tap it again to enter fullscreen zoomed to that window.
- Fullscreen desktop with H.264 / HEVC hardware decode, auto-dimming toolbar with zoom scale
  badge (`2.0×`), live connection readout, picture presets (resolution / frame rate / bitrate
  cap), relay-only switch, fps / latency badge, and rotation lock.
- Monitor management: switch physical monitors, create a controller-sized or custom virtual
  monitor, and close virtual monitors after confirming the selected display. A host with no connected display can report the
  problem and offer driver installation or display creation before the first video frame.
- Sound is opt-in. Set this device’s playback volume independently of the Windows speaker volume;
  choose Opus or lossless PCM and mono or stereo. Audio output uses `AVAudioEngine`.
- Touch input with the Android gesture state machines (`Logic/TouchGestureLogic.swift`):
  laptop-style trackpad (double click, tap-and-drag, long press = right click, two-finger
  scroll) and direct touch (tap, immediate drag, two-finger scroll). Both physical and virtual
  monitors use mouse-based finger gestures; Apple Pencil is a separate pen input. Pinch to zoom
  locally, pan the zoomed desktop with the bottom-left wheel, or scroll with the bottom-right wheel.
- Key bar with UIKit draft box (works with Chinese input methods, forwards Backspace / Esc /
  Tab / forward-Delete and modifier chords), shortcut keys, the full PC keyboard, sticky Ctrl /
  Alt / Shift / Win (double tap or VoiceOver action locks), and automatic viewport lift to keep
  the typing focus above the soft keyboard. The system keyboard only comes up on request.
- Settings: device name, persistent system / light / dark appearance, primary self-hosted
  relay, collapsible read-only network check with a copyable report, and manual check for newer
  `ios-v*` releases on GitHub.
- For a 3D viewport, choose **More → Lock External Mouse** with a mouse connected and the iPad app full screen. Press **Esc** or tap **Unlock Mouse** to return to normal input. See the [hardware checks](TESTING-MOUSE-LOCK.md).
- In fullscreen, use **More → Picture in Picture** to keep watching the live desktop in a system
  window while using another app. PiP never starts automatically and does not turn on remote sound.
  Without active PiP, the host pauses the picture in the background. Closing PiP while away starts
  the usual three-minute disconnect timeout; iOS may suspend the app sooner. See the
  [PiP device checklist](TESTING-PIP.md).
- iPad extras: hardware keyboard keys repeat while held and defer Cmd→Win to avoid system
  shortcut leaks, the Magic Keyboard trackpad or a mouse drives the PC pointer (primary /
  secondary / middle / side buttons, edge auto-pan when zoomed, two-finger scroll at cursor),
  Apple Pencil owns the gesture while touching with coalesced 240 Hz samples, pressure, tilt,
  cancel support, and double-tap eraser toggle.
- Siri / Spotlight / Shortcuts: mutually remembered computers appear as Chinese Siri phrases and
  Spotlight actions for opening the default display or restoring the recent workspace. The app
  persists only a local membership UUID, computer ID, stable display ID, and a salted window
  fingerprint; it never persists credentials, relay URLs, or HWNDs. Entry actions bring the app to
  the foreground and wait for the existing consent, current-display, and first-frame gates. If the
  host no longer reports a unique matching display or window, the action stops safely in the live
  preview.

Sideloaded iOS builds cannot self-install IPAs, so the update check opens the GitHub Release
page in Safari.

## LAN discovery on iOS

iOS drops UDP broadcasts unless the app holds the multicast entitlement, which Apple grants on
request to paid developer accounts. The app therefore also sends the discovery query to every
host of its Wi-Fi subnet (up to /23), which only needs the local network permission. On first
launch iOS asks for that permission; without it only connection codes work.

## Build

Needs macOS with Xcode 26 SDK (for Liquid Glass `#available(iOS 26.0, *)` APIs; deployment
target remains iOS 16.0), [rustup](https://rustup.rs) and
[XcodeGen](https://github.com/yonaskolb/XcodeGen):

```sh
apps/rc-ios/scripts/build-core.sh          # Rust engine -> apps/rc-ios/build/RcCore.xcframework
cd apps/rc-ios && xcodegen generate        # -> RemoteControl.xcodeproj
open RemoteControl.xcodeproj               # pick your team under Signing, then run
```

`build-core.sh` detects the host architecture (`aarch64-apple-ios-sim` on Apple Silicon Macs,
`x86_64-apple-ios` on Intel Macs); override with `IOS_SIM_TARGET=...` if needed.

The `iOS` GitHub Actions workflow runs Rust tests, runs Swift logic tests (`RemoteControlLogicTests`
scheme) on a simulator, builds `RcCore.xcframework`, and uploads an unsigned `remote-control.ipa`
as the `remote-control-ios-unsigned` artifact. Verify the downloaded file with
`python3 -I scripts/verify-ipa.py <ipa> 0.5.5 <run-number>` from this directory.
For device/host acceptance scenarios, see the [session recovery and display switching checklist](TESTING-SESSION.md),
[the 0.5.0 test checklist](TESTING-0.5.0.md), and [the QR scanner checklist](TESTING-QR.md).

## Installing without a Mac

The unsigned IPA has to be signed before iOS installs it. With a free Apple ID, tools such as
Sideloadly or AltStore (Windows or macOS) sign it with that ID and install it over USB; the
signature then lasts 7 days and has to be renewed. A paid Apple Developer account removes the
7-day limit and allows TestFlight.
