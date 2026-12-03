# SLAM & AutoNav console plugin

[`remote_control/`](remote_control) is a plugin for the [SLAM & AutoNav console](https://github.com/Leonhart999/slam-autonav-console)
(`robot_console`, a FastAPI + Vue 3 web console for ROS 2 Humble SLAM and navigation), built on
[Remote Control](https://github.com/Peteroooooooo/remote-control) of this fork.

It installs and manages `remote-control.exe` on the Windows PC the console runs on (the console runs in WSL), so a
phone app or another Windows PC can control that computer: download and install, open the window, background
service, connection codes with a QR code, device list and settings. See [`remote_control/README.md`](remote_control/README.md).

## Install

- From the console's plugin market (*Plugins → Plugin market*), or
- copy `remote_control/` into the console's plugin folder (default `~/robot_console_data/plugins`), press *Rescan*
  on the *Plugins* page, enable the plugin and restart the console. It needs no Python packages.

## Develop

```bash
cd remote_control/web
npm install
npm run build                         # type-checks and writes ../ui/plugin.js + plugin.css (committed)
cd ../..
python3 package.py remote_control     # dist/remote_control-<version>.zip + market index entry
python3 -m pytest -p no:anyio remote_control/tests -q
```
