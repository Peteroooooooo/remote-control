//! Desktop integration with the locally installed CLI skill.
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use crate::i18n::tr;

/// The skill that teaches Claude Code and Codex the commands; `{exe}` is this program.
const SKILL: &str = r#"---
name: remote-control
description: Run commands on, inspect, fix, and copy files to or from the user's other computers (the devices in the remote-control lobby, e.g. a Windows laptop or a Linux server). Use when the user asks to do anything on another computer.
---

# Control Another Computer (remote-control)

Executable: `{exe}` (written below as `remote-control`). It reuses the running lobby's persistent connection pool and permissions.

## 1. Discover Devices

```
remote-control devices [--json]
```

Pass the device name (case-insensitive, unique partial match) or device ID as `<device>`.

## 2. Run Commands (`exec`)

```
remote-control exec <device> 'git status'
remote-control exec <device> --cwd 'D:\proj' --shell cmd 'dir /b'
remote-control exec <device> --shell wsl 'uname -a'
remote-control exec <device> --timeout 60 --max-output 32768 'cargo test'
remote-control exec <device> --detach 'cargo build --release'
remote-control exec <device> --stdin << 'EOF'
$files = Get-ChildItem -Name
$files | Select-Object -First 20
EOF
```

- **Zero-escaping scripts**: Whenever a command is multiline, contains `$`, quotes, or exceeds a few lines, ALWAYS use `--stdin` with a single-quoted heredoc (`<< 'EOF'`) or `--file <script>` to avoid shell quoting bugs and Windows command-line limits.
- **Shells**: Default is PowerShell (`pwsh` / 5.1, UTF-8). Use `--shell cmd` for fast simple commands (skips PowerShell startup), or `--shell wsl` to run directly inside remote WSL2.
- **Timeouts & Exit Codes**: Default timeout is 120s (`--timeout 0` for unlimited). Exit `124` = timed out (partial output preserved); `255` = local/connection error; otherwise matches the remote command's exit code.
- **Background Jobs**: Use `--detach` for builds, servers, or long-running tasks. It returns `pid=<PID>` and `log=<path>` immediately without killing the process on disconnect; inspect logs later with a normal `exec`.
- **Token Saving**: Pass `--max-output <bytes>` (e.g. `32768`) on noisy commands to keep head + tail cleanly truncated. Pass `--json` for structured `{exit_code, timed_out, duration_ms, stdout, stderr, truncated}`.
- **Permissions**: Commands run as the logged-in user by default (safe); pass `--admin` only when elevation is genuinely required (service mode + host allows `ai-admin`). My PC devices run immediately even when locked; trusted devices prompt once (60s grace).

## 3. Copy Files (`cp`)

```
remote-control cp .\report.pdf <device>:Desktop
remote-control cp --exclude .git --exclude target --exclude node_modules .\proj <device>:D:\proj
remote-control cp --exclude '*.log' --max-size 200 '<device>:D:\logs' .\logs
```

Specify the remote side as `device:path` (relative paths start from remote user's home). Always pass `--exclude` when copying repositories or project folders to avoid transferring build artifacts.

## 4. GUI & Screen Control (`windows`, `ui`, `shot`)

When interacting with GUI apps (no CLI available) or inspecting visual errors:

```
remote-control windows <device> [--filter Chrome] [--wait 5] [--json]
remote-control ui tree <device> --hwnd <HWND> [--max-depth 6] [--json]
remote-control ui invoke <device> --hwnd <HWND> --name 'Save'
remote-control ui set-value <device> --hwnd <HWND> --auto-id 'txtPath' 'D:\out.txt'
remote-control shot <device> [out.jpg] [--hwnd <HWND> | --monitor 0 | --region x,y,w,h] [--format jpg|png --quality 82] [--vdisplay]
remote-control ui click <device> <x> <y> [--hwnd <HWND>] [--bg] [--double] [--vdisplay]
remote-control ui type <device> 'hello 你好' [--hwnd <HWND>] [--enter] [--raw-keys]
remote-control ui key <device> 'ctrl+s' [--hwnd <HWND>]
remote-control ui scroll <device> <x> <y> -360
remote-control ui focus <device> --hwnd <HWND> [--vdisplay]
```

- **UIA first, screenshot as fallback**: Always run `windows` (with `--wait` after launching an app instead of sleeping) -> `ui tree` first (fast, low-token, exact coordinates & zero-focus `ui invoke` / `ui set-value`). Use `shot` (JPEG by default, ~4× smaller than PNG) only when UIA lacks labels (Electron/Canvas/popups) or to visually verify results, then inspect the saved image with your local image reader. `ui type` automatically uses clipboard paste + restore for long or multiline text (`--raw-keys` forces per-key input).
- **Virtual display isolation (`--vdisplay`)**: Pass `--vdisplay` on `shot` / `ui` when a SudoVDA virtual display exists to move and operate the target window without disturbing the remote user's physical screen.
- **Headless / locked hosts**: `exec` and `cp` work even when locked or headless; `windows` reports `env: locked|headless` cleanly without hanging.

## 5. Efficiency & Safety Rules

- **Batch read-only checks**: Combine related read-only inspections (e.g., git status + branch + last log, or service status + port check) into a single `exec` call to minimize turns.
- **Confirm destructive actions**: Ask the user before deleting data, rebooting, modifying network/proxy settings, or passing `--admin` for system changes.
- **Interactive terminal**: For human interactive use, users can click **Terminal** in the lobby or viewer title bar.
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillState {
    NotInstalled,
    Installed,
    Outdated,
}

#[cfg(win_mac_desktop)]
fn skill_home() -> Result<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("{}", tr("找不到用户文件夹", "User home folder not found")))
}

#[cfg(all(linux_desktop, not(win_mac_desktop)))]
fn skill_home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("{}", tr("找不到用户文件夹", "User home folder not found")))
}

#[cfg(win_mac_desktop)]
fn live_exe() -> Result<PathBuf> {
    Ok(crate::install::live_exe()?)
}

#[cfg(all(linux_desktop, not(win_mac_desktop)))]
fn live_exe() -> Result<PathBuf> {
    Ok(std::env::current_exe()?)
}

fn skill_dirs(home: &Path) -> [(&'static str, PathBuf); 2] {
    [".claude", ".agents"].map(|dir| (dir, home.join(dir).join("skills").join("remote-control")))
}

fn rendered_skill(exe: &Path) -> String {
    SKILL.replace("{exe}", &exe.display().to_string())
}

pub(super) fn install_skill_in(home: &Path, exe: &Path) -> Result<String> {
    let text = rendered_skill(exe);
    let mut done = Vec::new();
    for (dir, d) in skill_dirs(home) {
        std::fs::create_dir_all(&d).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        std::fs::write(d.join("SKILL.md"), &text).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        let sep = if cfg!(win_mac_desktop) { '\\' } else { '/' };
        done.push(format!("~{sep}{dir}{sep}skills"));
    }
    Ok(done.join(tr(" 和 ", " and ")))
}

/// Writes the skill for Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`); where it went.
#[cfg(any(win_mac_desktop, linux_desktop))]
pub fn install_skill() -> Result<String> {
    let home = skill_home()?;
    let exe = live_exe()?;
    install_skill_in(&home, &exe)
}

pub(super) fn skill_state_in(home: &Path, exe: &Path) -> SkillState {
    let expected = rendered_skill(exe);
    let mut any_exists = false;
    let mut all_match = true;
    for (_, d) in skill_dirs(home) {
        let file = d.join("SKILL.md");
        match std::fs::read_to_string(&file) {
            Ok(content) => {
                any_exists = true;
                if content != expected {
                    all_match = false;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                all_match = false;
            }
            Err(_) => {
                if file.exists() {
                    any_exists = true;
                }
                all_match = false;
            }
        }
    }
    if !any_exists {
        SkillState::NotInstalled
    } else if all_match {
        SkillState::Installed
    } else {
        SkillState::Outdated
    }
}

/// Checks whether the remote-control skill is installed for both Claude Code
/// and Codex and matches this executable's path and current template.
#[cfg(any(win_mac_desktop, linux_desktop))]
pub fn skill_state() -> SkillState {
    let Ok(home) = skill_home() else { return SkillState::NotInstalled };
    let Ok(exe) = live_exe() else { return SkillState::NotInstalled };
    skill_state_in(&home, &exe)
}

pub(super) fn uninstall_skill_in(home: &Path) -> Result<()> {
    for (_, d) in skill_dirs(home) {
        match std::fs::remove_file(d.join("SKILL.md")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(anyhow!("{}{}{e}", d.display(), tr("：", ": "))),
        }
        let _ = std::fs::remove_dir(&d);
    }
    Ok(())
}

#[cfg(any(win_mac_desktop, linux_desktop))]
/// Removes the installed remote-control skill from Claude Code and Codex.
pub fn uninstall_skill() -> Result<()> {
    let home = skill_home()?;
    uninstall_skill_in(&home)
}
