//! Linux: executable path helpers and XDG desktop autostart (no Windows service).

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

pub fn live_exe() -> std::io::Result<PathBuf> {
    std::env::current_exe()
}

pub fn service_exe() -> Option<PathBuf> {
    None
}

pub fn service_data_dir() -> Option<PathBuf> {
    None
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

pub fn service_running() -> Option<bool> {
    None
}

pub fn can_control_service() -> bool {
    false
}

pub fn start_service() -> Result<()> {
    bail!("the background service is Windows only")
}

pub fn stop_service_now() -> Result<()> {
    Ok(())
}

fn autostart_desktop() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart").join("remote-control.desktop"))
}

pub fn set_auto_start(auto: bool) -> Result<()> {
    let exe = live_exe()?;
    // Offline CLI/deploy has already saved the default identity's preference.
    let settings = crate::store::settings_path(&crate::net::default_key_path());
    if auto && crate::store::Settings::load_read_only(&settings)?.boot_lock {
        set_autostart_with_lock(&exe, true, true)
    } else {
        set_autostart(&exe, auto)
    }
}

pub fn set_autostart(exe: &Path, on: bool) -> Result<()> {
    set_autostart_with_lock(exe, on, false)
}

pub fn set_autostart_with_lock(exe: &Path, on: bool, lock_on_boot: bool) -> Result<()> {
    let Some(path) = autostart_desktop() else {
        bail!("cannot determine XDG autostart directory");
    };
    write_autostart(&path, exe, on, lock_on_boot)
}

fn write_autostart(path: &Path, exe: &Path, on: bool, lock_on_boot: bool) -> Result<()> {
    if !on {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).with_context(|| format!("remove {}", path.display())),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let lock_arg = if lock_on_boot { " --lock" } else { "" };
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=Remote Control\nExec=\"{}\" lobby --hidden{lock_arg}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    std::fs::write(path, body).with_context(|| format!("write {}", path.display()))
}

#[test]
fn xdg_login_lock_rewrites_and_removes_only_the_selected_entry() -> Result<()> {
    use clap::Parser as _;
    let dir = std::env::temp_dir().join(format!("rc-xdg-lock-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let entry = dir.join("remote-control.desktop");
    let exe = Path::new("/test path/remote-control");
    for (lock, expected) in [(false, ""), (true, " --lock"), (false, "")] {
        write_autostart(&entry, exe, true, lock)?;
        let body = std::fs::read_to_string(&entry)?;
        let args = body.lines().find_map(|line| line.strip_prefix("Exec=\"/test path/remote-control\" "))
            .expect("quoted executable path");
        assert_eq!(args, format!("lobby --hidden{expected}"));
        let cli = crate::Cli::try_parse_from(std::iter::once("remote-control").chain(args.split_whitespace()))?;
        assert!(matches!(cli.cmd, Some(crate::Cmd::Lobby(a)) if a.lock == lock));
    }
    write_autostart(&entry, exe, false, true)?;
    assert!(!entry.exists());
    write_autostart(&entry, exe, false, false)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

pub fn current_process_is_system() -> bool {
    false
}

pub fn process_image_path(_pid: u32) -> Option<PathBuf> {
    None
}

pub fn service_pid() -> Option<u32> {
    None
}

pub fn spawn_in_active_console_user(_exe: &Path) -> Result<u32> {
    bail!("the background service is Windows only")
}

pub fn stop_service_and_wait_exit() -> Result<Option<u32>> {
    Ok(None)
}

pub fn start_service_fresh() -> Result<u32> {
    bail!("the background service is Windows only")
}