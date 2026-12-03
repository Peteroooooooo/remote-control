# Remote control (console plugin `remote_control`)

A plugin for the [SLAM & AutoNav console](https://github.com/Leonhart999/slam-autonav-console) (`robot_console`)
that installs and manages [Remote Control](https://github.com/Peteroooooooo/remote-control) on the Windows PC the
console runs on. Remote Control is a single-exe P2P remote desktop for Windows 10/11 (Apache-2.0); once it is
installed and online, a phone app or another Windows PC can view and control this computer.

The console runs inside WSL on that PC and reaches Windows through WSL interop. On a plain Linux machine (a robot,
the Docker release) the page only says that the plugin cannot be used there.

## What the page does

- **Install**: downloads `remote-control.exe` named by the upstream release manifest (`latest.json`), checks its
  SHA-256 and puts it into `%LOCALAPPDATA%\Programs\remote-control` (or the folder set in the plugin settings).
  An existing copy is found automatically (the `exe_path` setting, the install folder, `PATH`, or the running
  program), so nothing is downloaded when Remote Control is already there.
- **This PC**: version (with an update check and `remote-control update -y`), background service state, online
  state, device name and ID. Opens the Remote Control window on the Windows desktop; installs or removes the
  background service (`install-service` / `uninstall-service`, started elevated: someone at the PC confirms the
  UAC prompt).
- **Connect a phone**: issues a one-hour, single-use connection code and shows it as text and as a QR code; the
  phone scans the QR code, and the text is pasted into the phone app. Codes can be revoked.
- **Devices**: the device list with online state, role (my computer / trusted) and latency.
- **Settings**: device name, LAN discovery, public relay assist, start-up, lock-screen control and stay-awake, the
  same options as the Settings page of the Remote Control window (`remote-control set ...`).

The plugin links to the [official Android APK for Remote Control v0.3.8](https://github.com/Peteroooooooo/remote-control/releases/download/v0.3.8/remote-control.apk); it does not repackage the APK or display the desktop in the browser. The app needs Android 10+ on ARM64. On the same LAN select the PC from Available computers. Across networks, tap **+**, paste the PC connection code, tap **Add** and select the PC (see the [upstream Android guide](https://github.com/Peteroooooooo/remote-control/blob/v0.3.8/docs/android.en.md)). Windows updates still verify the signed top-level version and executable hash; the Android asset is separate.

## Safety

The console has no login. Everything that changes something (install, update, service, settings, codes, opening
the window) is accepted only from a browser on the same PC (loopback client) and only without a foreign `Origin`
header, so other computers and other websites cannot use it. The setting *Allow other computers* lifts the first
check; leave it off while the console is reachable from the network.

## Settings

| Key | Use |
|---|---|
| `exe_path` | Windows or WSL path of `remote-control.exe`; empty = find it automatically |
| `install_dir` | Windows folder for a new install; empty = `%LOCALAPPDATA%\Programs\remote-control` |
| `proxy` | HTTP proxy for the download and the update check; empty = the environment |
| `allow_non_local` | accept changes from other computers (off) |

## Routes (`/api/ext/remote_control/`)

`GET status?refresh=1`, `POST check_update`, `POST install` (job), `POST update` (job), `POST service
{action: install|uninstall}` (job), `POST launch`, `POST code`, `POST code/revoke {token}`, `PUT config
{name?, lan?, public?, boot?, lock?, awake?}`, plus the console's job routes.

`ctl peek`, `ctl code` and `ctl revoke` are requests of the program's internal control channel (what its lobby
window uses). When a newer Remote Control changes them, the page falls back to `devices` for the device list,
and generating codes stops working until the plugin is updated.

## Develop

```bash
cd web && npm install && npm run build        # type-checks and writes ../ui/plugin.js + plugin.css
cd ../.. && python3 -m pytest -p no:anyio remote_control/tests -q     # in the console venv (FastAPI)
python3 package.py remote_control              # dist/remote_control-<version>.zip + market entry
```

`web/src/shared/` is a copy of the console's shared plugin kit (`plugins/_shared/web`). The tests run without
Windows and without network: `tests/fake_bin` holds stand-ins for `remote-control.exe` and `powershell.exe`.
