//! The lobby: what a double-click opens. `backend` holds the node and the
//! sessions, `ui` draws them with egui, `tray` is its icon in the taskbar's
//! notification area: closing the window hides it, 退出 there quits.

mod backend;
pub(crate) mod file_notify;
#[cfg(windows)]
pub(crate) use backend::ViewerSource;
pub(crate) use backend::OutboundEndpoint;
#[cfg(windows)]
pub(crate) mod handoff;
#[cfg_attr(target_os = "macos", path = "../mac/lobby_host.rs")]
#[cfg_attr(target_os = "linux", path = "../linux/lobby_host.rs")]
mod host;
mod qr;
#[cfg_attr(target_os = "macos", path = "../mac/lobby_tray.rs")]
#[cfg_attr(target_os = "linux", path = "../linux/lobby_tray.rs")]
mod tray;
#[cfg(target_os = "macos")]
pub(crate) use tray::{ViewerSocket, clear_hosting_indicator, profile_id, set_hosting_indicator};
#[cfg(unix)]
pub(crate) use backend::open_session_log;
mod ui;

use std::{path::PathBuf, time::{Duration, Instant}};

use anyhow::Result;
use clap::Args;

use crate::net;

/// Parameters for the ambient wash behind egui on all three native hosts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BgAmbient {
    c1: [f32; 3],
    c2: [f32; 3],
    c3: [f32; 3],
    base: [f32; 3],
    base_alpha: f32,
    glow_boost: f32,
    angle_rad: f32,
    vivid: f32,
    /// `0` = Glow, `1` = Aurora, `2` = Beam.
    style: u32,
    /// Paint an opaque base instead of blending with the system backdrop.
    solid: bool,
    /// Drift speed multiplier (rad/s) when animated.
    motion_speed: f32,
    /// True when 24 fps background-only drift should run while focused and visible.
    animate: bool,
}

trait LobbyApp {
    fn clear_color(&self) -> [f32; 4];
    fn bg_ambient(&self) -> BgAmbient;
    fn ui(&mut self, ui: &mut egui::Ui);
    fn on_close(&mut self, ctx: &egui::Context);
    fn on_exit(&mut self);
    fn on_focus_lost(&mut self);
}

struct Config {
    title: &'static str,
    inner_size: [f64; 2],
    min_inner_size: [f64; 2],
    hidden: bool,
}

const CAPTION_BTN_W: f32 = 46.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptionBtn {
    Min,
    Max,
    Close,
}

const BG_FRAME_INTERVAL: Duration = Duration::from_millis(42); // ~24 fps

#[cfg(win_mac_desktop)]
fn repaint_deadline(now: Instant, delay: Duration) -> Option<Instant> {
    now.checked_add(delay)
}

#[cfg(win_mac_desktop)]
fn bg_step(last: &mut Option<Instant>, active: bool, now: Instant) -> f32 {
    if !active {
        *last = None;
        return 0.0;
    }
    // Resume at the old phase and bound a stalled frame, not the animation's lifetime.
    last.replace(now).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.1))
}

fn queue_paste(state: &mut egui_winit::State, contents: Option<String>) {
    if let Some(contents) = contents.filter(|text| !text.is_empty()) {
        state.egui_input_mut().events.push(egui::Event::Paste(contents.replace("\r\n", "\n")));
    }
}

#[cfg(not(target_os = "macos"))]
fn paste_shortcut(key: &egui_winit::winit::event::KeyEvent, modifiers: egui::Modifiers) -> bool {
    use egui_winit::winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

    let physical_v = key.physical_key == PhysicalKey::Code(KeyCode::KeyV);
    match &key.logical_key {
        Key::Named(NamedKey::Paste) => true,
        #[cfg(windows)]
        Key::Named(NamedKey::Insert) => modifiers.shift && !modifiers.command && !modifiers.ctrl,
        Key::Character(text) if modifiers.command => egui::Key::from_name(text).map_or(physical_v, |k| k == egui::Key::V),
        Key::Unidentified(_) | Key::Dead(_) => modifiers.command && physical_v,
        _ => false,
    }
}

#[cfg(unix)]
mod hotkey_recording {
    use std::cell::Cell;
    use winit::{event::KeyEvent, keyboard::{KeyCode, ModifiersState, PhysicalKey}};

    thread_local! {
        pub(super) static RECORDING: Cell<bool> = const { Cell::new(false) };
        static RECORDED: Cell<Option<(u8, u8)>> = const { Cell::new(None) };
        pub(super) static CONSUMED: Cell<Option<PhysicalKey>> = const { Cell::new(None) };
    }

    pub(super) fn record_hotkey(active: bool) {
        RECORDING.set(active);
        RECORDED.set(None);
    }

    pub(super) fn recorded_hotkey() -> Option<(u8, u8)> {
        RECORDED.take()
    }

    // Run ahead of egui, paste and window shortcuts. Consume the matching
    // key release even after the UI has accepted the recorded combination.
    pub(super) fn record_event(key: &KeyEvent, mods: ModifiersState, synthetic: bool) -> bool {
        if CONSUMED.get() == Some(key.physical_key) {
            if key.state.is_pressed() && key.repeat {
                return true;
            }
            CONSUMED.set(None);
            if !key.state.is_pressed() {
                return true;
            }
        }
        if !RECORDING.get() {
            return false;
        }
        if !synthetic && key.state.is_pressed() && !key.repeat && RECORDED.get().is_none()
            && !matches!(key.physical_key, PhysicalKey::Code(KeyCode::ControlLeft | KeyCode::ControlRight
                | KeyCode::AltLeft | KeyCode::AltRight | KeyCode::SuperLeft | KeyCode::SuperRight
                | KeyCode::ShiftLeft | KeyCode::ShiftRight | KeyCode::Fn | KeyCode::CapsLock))
        {
            // Zero goes through the shared unsupported-key error, never a silent alias.
            let vk = super::host::recorded_vk(key.physical_key).unwrap_or(0);
            let local = crate::keys::Mods {
                ctrl: mods.control_key(), alt: mods.alt_key(), shift: mods.shift_key(), win: mods.super_key(),
            };
            RECORDED.set(Some((vk, local.bits())));
            CONSUMED.set(Some(key.physical_key));
        }
        true
    }
}

#[derive(Args, Default)]
pub struct LobbyArgs {
    /// Device key file (default: device.key in the current user's app data directory).
    #[arg(long)]
    key: Option<PathBuf>,
    /// Extra arguments for each session's `view` process (for tests).
    #[arg(long, hide = true, allow_hyphen_values = true)]
    view_args: Option<String>,
    /// Neither answer nor search on the LAN (for tests of connection codes).
    #[arg(long, hide = true)]
    no_lan: bool,
    /// Run the node here, never the service's (for tests with `--key`).
    #[arg(long, hide = true)]
    own_node: bool,
    /// Start in the tray, without the window (at logon, with the service).
    #[arg(long, hide = true)]
    hidden: bool,
    /// Lock this login session after starting the lobby.
    #[cfg(linux_desktop)]
    #[arg(long)]
    pub lock: bool,
}

#[cfg(windows)]
fn lobby_needs_log(output: windows::Win32::Storage::FileSystem::FILE_TYPE, console_processes: u32) -> bool {
    use windows::Win32::Storage::FileSystem::{FILE_TYPE_CHAR, FILE_TYPE_UNKNOWN};
    // NUL from the updater is a character device, but the GUI lobby has no console.
    output == FILE_TYPE_UNKNOWN || (output == FILE_TYPE_CHAR && console_processes <= 1)
}

#[cfg(all(windows, test))]
#[test]
fn lobby_log_preserves_shared_console_and_redirected_output() {
    use windows::Win32::Storage::FileSystem::{FILE_TYPE_CHAR, FILE_TYPE_DISK, FILE_TYPE_PIPE, FILE_TYPE_UNKNOWN};
    assert!(lobby_needs_log(FILE_TYPE_CHAR, 0)); // updater's NUL handle
    assert!(lobby_needs_log(FILE_TYPE_CHAR, 1)); // own console
    assert!(lobby_needs_log(FILE_TYPE_UNKNOWN, 0));
    assert!(!lobby_needs_log(FILE_TYPE_CHAR, 2)); // shared console
    for output in [FILE_TYPE_PIPE, FILE_TYPE_DISK] {
        for count in 0..=2 {
            assert!(!lobby_needs_log(output, count));
        }
    }
}

/// Started from Explorer, the console window is this process's alone (or absent
/// with `windows_subsystem = "windows"`): hide it if any and log to `lobby.log`
/// instead. Leave shared consoles, pipes and files alone.
#[cfg(windows)]
fn leave_own_console(log: &std::path::Path) -> bool {
    use windows::Win32::{
        Storage::FileSystem::{FILE_TYPE_CHAR, FILE_TYPE_UNKNOWN, GetFileType},
        System::Console::{FreeConsole, GetConsoleProcessList, GetStdHandle, STD_OUTPUT_HANDLE},
    };
    let mut pids = [0u32; 4];
    unsafe {
        let out_type = GetStdHandle(STD_OUTPUT_HANDLE)
            .ok()
            .filter(|h| !h.is_invalid() && !h.0.is_null())
            .map(|h| GetFileType(h))
            .unwrap_or(FILE_TYPE_UNKNOWN);
        let count = GetConsoleProcessList(&mut pids);
        if !lobby_needs_log(out_type, count) {
            return false;
        }
        if out_type == FILE_TYPE_CHAR && count == 1 {
            let _ = FreeConsole();
        }
    }
    redirect_lobby_log(log)
}

fn redirect_lobby_log(log: &std::path::Path) -> bool {
    if std::fs::metadata(log).is_ok_and(|m| m.len() > 4 << 20) {
        let _ = std::fs::rename(log, log.with_file_name("lobby.old.log"));
    }
    crate::service::redirect_to(log).is_ok()
}

/// Hides a standalone console window without creating or redirecting `lobby.log`
/// (used while handing off to an already-running lobby instance).
#[cfg(windows)]
fn detach_own_console() {
    use windows::Win32::{
        Storage::FileSystem::{FILE_TYPE_CHAR, GetFileType},
        System::Console::{FreeConsole, GetConsoleProcessList, GetStdHandle, STD_OUTPUT_HANDLE},
    };
    let mut pids = [0u32; 4];
    unsafe {
        let out_type = GetStdHandle(STD_OUTPUT_HANDLE)
            .ok()
            .filter(|h| !h.is_invalid() && !h.0.is_null())
            .map(|h| GetFileType(h));
        if out_type == Some(FILE_TYPE_CHAR) && GetConsoleProcessList(&mut pids) == 1 {
            let _ = FreeConsole();
        }
    }
}

#[cfg(windows)]
fn lobby_mutex_name(key: &std::path::Path) -> String {
    format!(r"Local\remote-control-lobby-{}", crate::hotkeys::win::profile_hash(key))
}

#[cfg(all(windows, test))]
#[test]
fn lobby_mutex_is_scoped_to_the_profile_directory() {
    let dir = std::env::temp_dir();
    let first = lobby_mutex_name(&dir.join("device.key"));
    assert_eq!(first, lobby_mutex_name(&dir.join("other.key")));
    assert_ne!(first, lobby_mutex_name(&dir.join("other/device.key")));
}

/// One lobby per data directory, matching the tray and settings. Starting it
/// again shows the existing window, including when it is hidden in the tray.
///
/// If a previous lobby is still finishing shutdown (stopping the service after
/// removing its tray icon), we wait for it to release the mutex and then start
/// cleanly on the first click instead of exiting silently.
#[cfg(windows)]
fn first_lobby(key: &std::path::Path) -> bool {
    use windows::{
        Win32::{
            Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
            System::Threading::CreateMutexW,
            UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow},
        },
        core::{HSTRING, w},
    };
    let name = HSTRING::from(lobby_mutex_name(key));
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut left_console = false;
    unsafe {
        loop {
            let Ok(h) = CreateMutexW(None, false, &name) else {
                return true;
            };
            if GetLastError() != ERROR_ALREADY_EXISTS {
                // Keep the handle open for the lifetime of this process.
                return true;
            }
            let _ = CloseHandle(h);
            // A preview must never reach for the real lobby's window.
            if backend::PREVIEW {
                return false;
            }
            if tray::open_running(key) {
                return false;
            }
            if Instant::now() >= deadline {
                if let Ok(win) = FindWindowW(None, w!("Remote Control")) {
                    if IsIconic(win).as_bool() {
                        let _ = ShowWindow(win, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(win);
                }
                return false;
            }
            if !left_console {
                // Hide the console while waiting for a previous instance to finish
                // shutting down (or starting up), so no black window lingers.
                detach_own_console();
                left_console = true;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

/// When started without a terminal, log to `lobby.log`.
#[cfg(not(windows))]
fn leave_own_console(log: &std::path::Path) -> bool {
    if unsafe { libc::isatty(libc::STDERR_FILENO) } == 1 {
        return false;
    }
    redirect_lobby_log(log)
}

#[cfg(unix)]
/// One lobby per data directory. Keep the returned file locked until shutdown;
/// a second launch asks only that directory's tray to show its window unless
/// started with `--hidden` (e.g. LaunchAgent bootstrap while already in tray).
fn first_lobby(key: &std::path::Path, hidden: bool) -> Result<Option<std::fs::File>> {
    use std::fs::TryLockError;

    let path = crate::store::data_dir(key).join("lobby.lock");
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        if backend::PREVIEW || hidden || tray::open_running(key) || Instant::now() >= deadline {
            return Ok(None);
        }
        // A previous lobby might still be shutting down. Wait for its lock.
        std::thread::sleep(Duration::from_millis(80));
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn is_running_instance_locked() -> bool {
    let path = crate::store::data_dir(&net::default_key_path()).join("lobby.lock");
    std::fs::OpenOptions::new().write(true).open(path)
        .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

#[cfg(target_os = "macos")]
pub(crate) fn open_running_window() -> bool {
    tray::open_running(&net::default_key_path())
}

#[cfg(windows)]
pub(crate) fn focus_window() {
    if !tray::open_running(&net::default_key_path()) {
        tray::show();
    }
}

#[cfg(unix)]
#[test]
fn lobby_lock_excludes_other_keys_only_in_the_same_directory() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("rc-lobby-lock-{}", std::process::id()));
    let other = dir.join("other");
    std::fs::create_dir_all(&other)?;
    assert!(first_lobby(&dir.join("missing/device.key"), false).is_err());
    let first = first_lobby(&dir.join("custom.key"), false)?.unwrap();
    assert!(first_lobby(&dir.join("other.key"), true)?.is_none());
    let second = first_lobby(&other.join("custom.key"), false)?.unwrap();
    let lock = std::fs::OpenOptions::new().write(true).open(dir.join("lobby.lock"))?;
    assert!(matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
    drop(first);
    lock.try_lock()?;
    drop((lock, second));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// The local time now, for the log's first line.
#[cfg(not(windows))]
fn local_time() -> (i32, u32, u32, u32, u32, u32) {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32, tm.tm_hour as u32, tm.tm_min as u32, tm.tm_sec as u32)
    }
}

pub fn run(a: LobbyArgs) -> Result<()> {
    // The preview keeps away from the real lobby's folder.
    let key = match (backend::PREVIEW, a.key) {
        (_, Some(k)) => k,
        (true, None) => std::env::temp_dir().join("rc-ui-preview").join("device.key"),
        (false, None) => net::default_key_path(),
    };
    if let Some(dir) = key.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    crate::i18n::init_from_key(&key);
    crate::theme::init_from_key(&key);
    let log = key.with_file_name("lobby.log");
    #[cfg(windows)]
    if !first_lobby(&key) {
        return Ok(());
    }
    #[cfg(unix)]
    let Some(_lobby_lock) = first_lobby(&key, a.hidden)? else { return Ok(()) };
    #[cfg(windows)]
    if leave_own_console(&log) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        crate::log!(
            "==== lobby started {:04}-{:02}-{:02} {:02}:{:02}:{:02}, v{}, pid {}",
            t.wYear,
            t.wMonth,
            t.wDay,
            t.wHour,
            t.wMinute,
            t.wSecond,
            crate::update::APP_VERSION,
            std::process::id()
        );
    }
    #[cfg(not(windows))]
    if leave_own_console(&log) {
        let (y, mo, d, h, mi, se) = local_time();
        crate::log!(
            "==== lobby started {y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{se:02}, v{}, pid {}",
            crate::update::APP_VERSION,
            std::process::id()
        );
    }
    // The Mac: the lobby shows the way to missing permissions (no system
    // prompts at start), and as the host (no service) keeps the Mac awake.
    #[cfg(target_os = "macos")]
    if !backend::PREVIEW {
        crate::macsys::log_host_permissions();
        crate::power::stay_awake_on_mains();
    }
    #[cfg(win_mac_desktop)]
    let deploy_outcome = if !backend::PREVIEW {
        crate::deploy::maybe_apply_adjacent_deploy_toml(&key)
    } else {
        None
    };
    #[cfg(win_mac_desktop)]
    let hidden = a.hidden || deploy_outcome.as_ref().is_some_and(|o| !o.open_lobby);
    #[cfg(not(win_mac_desktop))]
    let hidden = a.hidden;
    crate::goaway::install(false);
    let view_args = a.view_args.map(|s| s.split_whitespace().map(String::from).collect()).unwrap_or_default();
    let b = backend::Backend::start(key.clone(), view_args, !a.no_lan, !hidden, a.own_node)?;
    #[cfg(linux_desktop)]
    if a.lock { crate::wayland::spawn_boot_lock(); }
    #[cfg(windows)]
    if let Some(receipt) = deploy_outcome.and_then(|o| o.after_elevation) {
        b.service_after_deploy(receipt);
    }
    // No tray icon in the preview: the real lobby finds its window by the
    // tray's class. Closing the preview's window quits it.
    if !backend::PREVIEW {
        let (shown, disconnect, quit) = (b.clone(), b.clone(), b.clone());
        tray::spawn(
            &key,
            move || shown.set_visible(true),
            move || disconnect.act("disconnect"),
            move || quit.quit(),
        );
    }
    // Closing the window (or Windows ending the session) ends the
    // sessions this computer hosts, with a reason.
    b.spawn_goaway_watcher();
    let r = ui::run(b.clone(), hidden);
    b.flush_undoables();
    b.goodbye(net::CLOSE_STOPPED);
    r
}
