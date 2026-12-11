//! remote-control: one exe that is both the viewer and the host. Without
//! arguments it opens the lobby; the subcommands work without it.

#![cfg_attr(not(test), windows_subsystem = "windows")]
// macOS: Windows-only parts of shared modules (service, drivers, D3D) are left unused.
#![cfg_attr(not(windows), allow(dead_code))]

use anyhow::Result;
use clap::{Parser, Subcommand};

#[cfg_attr(target_os = "macos", path = "mac/agent_gui.rs")]
mod agent_gui;
mod audio;
mod batch;
#[cfg(windows)]
mod capture;
mod cc;
mod cli;
#[cfg_attr(target_os = "macos", path = "mac/consent.rs")]
mod consent;
#[cfg_attr(target_os = "macos", path = "mac/ctlbar.rs")]
mod ctlbar;
#[cfg_attr(target_os = "macos", path = "mac/clipboard.rs")]
mod clipboard;
mod clipfiles;
mod clipsync;
#[cfg(windows)]
mod ccd;
#[cfg_attr(target_os = "macos", path = "mac/cursor.rs")]
mod cursor;
#[cfg(windows)]
mod decode;
mod deploy;
#[cfg_attr(target_os = "macos", path = "mac/desktop.rs")]
mod desktop;
#[cfg(windows)]
mod desktop_icons;
mod discovery;
mod doctor;
#[cfg_attr(target_os = "macos", path = "mac/encode.rs")]
mod encode;
#[cfg_attr(target_os = "macos", path = "mac/gamepad.rs")]
mod gamepad;
#[cfg(windows)]
mod gdi;
#[cfg_attr(target_os = "macos", path = "mac/enctest.rs")]
mod enctest;
#[cfg_attr(target_os = "macos", path = "mac/goaway.rs")]
mod goaway;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod hdr;
mod host;
mod i18n;
mod ident;
#[cfg_attr(target_os = "macos", path = "mac/inject.rs")]
mod inject;
mod input_guard;
#[cfg_attr(target_os = "macos", path = "mac/install.rs")]
mod install;
mod keys;
mod mac_keys;
mod lobby;
mod lossim;
mod meet;
#[cfg_attr(target_os = "macos", path = "mac/mf.rs")]
mod mf;
#[cfg_attr(target_os = "macos", path = "mac/monitors.rs")]
mod monitors;
mod net;
mod node;
#[cfg(windows)]
mod nv12;
#[cfg_attr(target_os = "macos", path = "mac/pipe.rs")]
mod pipe;
#[cfg_attr(target_os = "macos", path = "mac/pipeline.rs")]
mod pipeline;
#[cfg_attr(target_os = "macos", path = "mac/power.rs")]
mod power;
#[cfg(windows)]
mod present;
mod popout_link;
#[cfg_attr(target_os = "macos", path = "mac/privacy.rs")]
mod privacy;
mod proto;
#[cfg(windows)]
mod qsv;
mod quality;
#[cfg_attr(target_os = "macos", path = "mac/service.rs")]
mod service;
#[cfg(windows)]
mod snapshot;
mod stats;
mod store;
mod term;
#[cfg_attr(target_os = "macos", path = "mac/term_proc.rs")]
mod term_proc;
mod theme;
#[cfg_attr(target_os = "macos", path = "mac/toolbar.rs")]
mod toolbar;
#[cfg(windows)]
mod torgb;
mod trace;
mod uni_demux;
mod update;
#[cfg_attr(target_os = "macos", path = "mac/vdisplay.rs")]
mod vdisplay;
#[cfg_attr(target_os = "macos", path = "mac/vdisplay_driver.rs")]
mod vdisplay_driver;
mod video_rx;
mod video_tx;
mod view;
#[cfg(windows)]
mod vp;
#[cfg(all(test, windows))]
mod display_matrix_tests;
#[cfg(all(test, windows))]
mod weak_net_tests;
#[cfg(windows)]
mod wgc;
#[cfg_attr(target_os = "macos", path = "mac/window.rs")]
mod window;
#[cfg_attr(target_os = "macos", path = "mac/winlist.rs")]
mod winlist;
#[cfg_attr(target_os = "macos", path = "mac/wlan.rs")]
mod wlan;
#[cfg(windows)]
mod yuv444;
/// macOS plumbing shared by the `mac/` modules (Objective-C, CoreFoundation, CoreGraphics helpers).
#[cfg(target_os = "macos")]
#[path = "mac/sys.rs"]
mod macsys;
/// CoreMedia / CoreVideo / VideoToolbox declarations (encoder and viewer).
#[cfg(target_os = "macos")]
#[path = "mac/media.rs"]
mod macmedia;
/// ScreenCaptureKit: the host's picture and sound.
#[cfg(target_os = "macos")]
#[path = "mac/sck.rs"]
mod macsck;
/// VideoToolbox decoding for the viewer.
#[cfg(target_os = "macos")]
#[path = "mac/decode.rs"]
mod macdecode;
/// The viewer's AppKit window.
#[cfg(target_os = "macos")]
#[path = "mac/viewer.rs"]
mod macviewer;

/// `log!(...)`: one line to the active log file (or stdout) with the seconds since start.
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => {{
        if !$crate::stats::QUIET.load(std::sync::atomic::Ordering::Relaxed) {
            let line = format!("[{:>8.3}] {}", $crate::stats::now_us() as f64 / 1e6, format!($($t)*));
            if !$crate::service::write_log_line(&line) {
                println!("{line}");
            }
        }
    }};
}

#[derive(Parser)]
#[command(version = update::APP_VERSION, about = "remote control: remote desktop for Windows and macOS")]
struct Cli {
    /// Without a command: the lobby.
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the lobby window (what running without a command does).
    Lobby(lobby::LobbyArgs),
    /// Show this device's id.
    Id {
        #[arg(long)]
        key: Option<std::path::PathBuf>,
    },
    /// Print a one-time `rc1…` connection code from the running service, lobby, or host.
    Code(cli::CodeArgs),
    /// Be online without the lobby window: devices in the list may connect
    /// (strangers on the LAN and with codes too, after the confirmation popup).
    Host(host::HostArgs),
    /// Connect to a host and show its screen.
    View(view::ViewArgs),
    /// List the device list (and, with --scan, devices on the LAN).
    Devices(cli::DevicesArgs),
    /// Open an interactive PowerShell session on a remote device in this terminal.
    Shell {
        /// Device name (exact or partial match from the lobby) or device id.
        device: String,
    },
    /// Run a single command or script on a remote device and return its output and exit code.
    #[command(after_help = term::EXEC_HELP)]
    Exec {
        /// Device name (exact or partial match) or device id.
        device: String,
        /// Working directory on the remote device (default: remote user's home folder).
        #[arg(long)]
        cwd: Option<String>,
        /// Target shell: pwsh (default), cmd, or wsl.
        #[arg(long, default_value = "pwsh")]
        shell: String,
        /// Read the script body from stdin (zero quoting/escaping; bypasses 12KB command-line limit).
        #[arg(long)]
        stdin: bool,
        /// Read the script body from a local file and stream it to the remote device.
        #[arg(short = 'f', long)]
        file: Option<std::path::PathBuf>,
        /// Timeout in seconds (default: 120; 0 = unlimited). Exits with 124 on timeout.
        #[arg(long, default_value_t = 120)]
        timeout: u64,
        /// Start detached in the background; returns remote PID and log file path immediately.
        #[arg(long)]
        detach: bool,
        /// Request Administrator elevation in service mode (default: standard logged-in user).
        #[arg(long)]
        admin: bool,
        /// Cap output bytes per stream (keeps head + tail with truncation marker; 0 = unlimited).
        #[arg(long, default_value_t = 0)]
        max_output: usize,
        /// Print structured JSON result to stdout.
        #[arg(long)]
        json: bool,
        /// Command to run (omit when using --stdin or --file).
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Copy files or folders between this computer and a remote device (use `device:path` for the remote side).
    #[command(after_help = term::CP_HELP)]
    Cp {
        /// Exclude file/folder names or globs (repeatable, e.g. --exclude .git --exclude target).
        #[arg(long)]
        exclude: Vec<String>,
        /// Abort transfer if total size exceeds this limit in MB (0 = unlimited).
        #[arg(long, default_value_t = 0)]
        max_size: u64,
        /// Request Administrator elevation on the remote host in service mode.
        #[arg(long)]
        admin: bool,
        from: String,
        to: String,
    },
    /// List monitors, desktop environment state, and visible windows on a remote device.
    Windows {
        /// Device name (exact or partial match) or device id.
        device: String,
        /// Optional substring filter on window title or app name.
        #[arg(long)]
        filter: Option<String>,
        /// Wait up to N seconds for a matching window to appear (eliminates blind sleep).
        #[arg(long, default_value_t = 0.0)]
        wait: f64,
        /// Print structured JSON.
        #[arg(long)]
        json: bool,
    },
    /// Capture a fast JPEG (default) or PNG screenshot of a remote screen, monitor, region, or window.
    Shot {
        /// Device name (exact or partial match) or device id.
        device: String,
        /// Output image path (default: a unique `.jpg` in %TEMP%).
        out: Option<std::path::PathBuf>,
        /// Capture a specific window by HWND (from `windows`).
        #[arg(long, default_value_t = 0)]
        hwnd: u64,
        /// Capture a specific monitor index (from `windows`).
        #[arg(long)]
        monitor: Option<u8>,
        /// Capture a specific desktop rectangle `x,y,w,h`.
        #[arg(long)]
        region: Option<String>,
        /// Max output width in pixels (default: 1280; 0 = original resolution).
        #[arg(long, default_value_t = 1280)]
        max_width: u32,
        /// Use active SudoVDA virtual display (and move `--hwnd` there if specified).
        #[arg(long)]
        vdisplay: bool,
        /// Image format: `jpg` (default, 4-6x smaller) or `png` (lossless).
        #[arg(long)]
        format: Option<String>,
        /// JPEG quality 10..=100 (default: 82).
        #[arg(long, default_value_t = 82)]
        quality: u8,
        /// Print structured JSON metadata.
        #[arg(long)]
        json: bool,
    },
    /// Inspect UI Automation (UIA) control trees and perform GUI actions on a remote device.
    Ui {
        #[command(subcommand)]
        action: UiCmd,
    },
    /// Change settings as the Settings page does, e.g. `set relay rcr1… public off`.
    #[command(after_help = cli::SET_HELP)]
    Set(cli::SetArgs),
    /// Send one request to the running lobby, host or service (for tests).
    #[command(hide = true)]
    Ctl(cli::CtlArgs),
    /// Check how the encoder follows bitrate changes (no network; for tests).
    EncTest(enctest::EncTestArgs),
    /// Install the service (admin): starts with Windows, works on the UAC
    /// prompt, lock and login screens, Ctrl+Alt+Del. It runs this exe, where
    /// it is, with this user's device key, device list and settings.
    InstallService {
        /// Device id that may control this computer without asking (repeatable).
        #[arg(long)]
        allow: Vec<iroh::EndpointId>,
        /// The user's key file, next to its device list and settings
        /// (default: this user's); the lobby passes it.
        #[arg(long)]
        from_lobby: Option<std::path::PathBuf>,
        /// The lobby that asked (not ended with the service's leftovers).
        #[arg(long)]
        lobby_pid: Option<u32>,
    },
    /// Remove the service, its policy and firewall rule (admin); the exe,
    /// the device list and settings stay where they are.
    UninstallService {
        #[arg(long)]
        from_lobby: Option<std::path::PathBuf>,
        #[arg(long)]
        lobby_pid: Option<u32>,
    },
    /// Show whether the service is installed and running, and its device id.
    ServiceStatus,
    /// Manage the SudoVDA virtual display driver and local virtual displays.
    Vdisplay(cli::VdisplayArgs),
    /// Check for a newer release and optionally download and install it.
    Update(update::UpdateArgs),
    /// Provision this computer from a deploy.toml config file (batch deployment).
    Deploy(deploy::DeployArgs),
    /// Diagnose P2P hole-punching, IPv6, proxy/TUN, firewall and relay connectivity.
    Doctor(doctor::DoctorArgs),
    /// Elevated network fix helper invoked by the lobby.
    #[command(hide = true)]
    FixNet(doctor::FixNetArgs),
    #[command(hide = true)]
    ApplyUpdate(update::ApplyUpdateArgs),
    /// Started by the service manager.
    #[command(hide = true)]
    Service {
        /// The device key (next to the device list and settings) the helper uses.
        #[arg(long)]
        key: Option<std::path::PathBuf>,
    },
    /// Started by the service in the console session: the node, following
    /// the input desktop.
    #[command(hide = true)]
    Helper(host::HostArgs),
    /// macOS: the privacy screen's cover, started by the host while a
    /// controller has it on (see `privacy.rs`).
    #[cfg(target_os = "macos")]
    #[command(hide = true)]
    PrivacyCover {
        /// The controller's name, shown on the cover.
        #[arg(long, default_value = "")]
        name: String,
    },
    /// Started by the helper as the user: capture this display (`\\.\DISPLAY1`)
    /// with the pointer left out, for the helper.
    #[command(hide = true)]
    CaptureAgent { device: String },
    /// Started by the helper as the user: print the copied files' paths.
    #[command(hide = true)]
    ClipFiles,
    /// Started by the helper as the user: capture system audio for the helper.
    #[command(hide = true)]
    AudioAgent,
    /// Started by the helper as the user: snapshot or restore desktop icon positions.
    #[command(hide = true)]
    DesktopIcons { action: String },
    /// Simulated session window for UI preview builds.
    #[cfg(feature = "preview")]
    #[command(hide = true)]
    PreviewView {
        #[arg(long, default_value = "台式机")]
        name: String,
        #[arg(long)]
        no_display: bool,
        #[arg(long)]
        fullscreen: bool,
    },
    /// Standalone host "being controlled" floating capsule preview.
    #[cfg(feature = "preview")]
    #[command(hide = true)]
    PreviewCtlbar {
        #[arg(long, default_value = "台式机")]
        name: String,
    },
}

#[derive(Subcommand)]
enum UiCmd {
    /// Dump the UI Automation control tree for a remote window.
    Tree {
        device: String,
        #[arg(long)]
        hwnd: u64,
        #[arg(long, default_value_t = 6)]
        max_depth: usize,
        #[arg(long, default_value_t = 120)]
        max_nodes: usize,
        #[arg(long)]
        json: bool,
    },
    /// Invoke/toggle/select a UIA control (zero-focus preferred; falls back to center click).
    Invoke {
        device: String,
        #[arg(long)]
        hwnd: u64,
        #[arg(long, default_value = "")]
        name: String,
        #[arg(long, default_value = "")]
        auto_id: String,
        #[arg(long, default_value = "")]
        control_type: String,
        #[arg(long)]
        json: bool,
    },
    /// Set text on a UIA Edit/ComboBox control via ValuePattern (zero-focus).
    SetValue {
        device: String,
        #[arg(long)]
        hwnd: u64,
        #[arg(long, default_value = "")]
        name: String,
        #[arg(long, default_value = "")]
        auto_id: String,
        value: String,
        #[arg(long)]
        json: bool,
    },
    /// Click at (x, y) on the remote screen (or window-relative when `--hwnd` is passed).
    Click {
        device: String,
        x: i32,
        y: i32,
        /// Mouse button: left (default), right, or middle.
        #[arg(long, default_value = "left")]
        button: String,
        #[arg(long)]
        double: bool,
        #[arg(long, default_value_t = 0)]
        hwnd: u64,
        /// Send background zero-focus WM_LBUTTONDOWN/UP (requires `--hwnd`).
        #[arg(long)]
        bg: bool,
        /// Isolate target `--hwnd` onto SudoVDA virtual display first.
        #[arg(long)]
        vdisplay: bool,
        #[arg(long)]
        json: bool,
    },
    /// Type Unicode text into the focused window (or `--hwnd`); uses fast clipboard paste for long text.
    Type {
        device: String,
        text: String,
        #[arg(long, default_value_t = 0)]
        hwnd: u64,
        /// Press Enter after typing.
        #[arg(long)]
        enter: bool,
        #[arg(long)]
        vdisplay: bool,
        /// Force raw keystroke injection instead of clipboard paste.
        #[arg(long)]
        raw_keys: bool,
        #[arg(long)]
        json: bool,
    },
    /// Send a key combination (e.g. `ctrl+s`, `alt+f4`, `enter`).
    Key {
        device: String,
        combo: String,
        #[arg(long, default_value_t = 0)]
        hwnd: u64,
        #[arg(long)]
        vdisplay: bool,
        #[arg(long)]
        json: bool,
    },
    /// Scroll mouse wheel at (x, y) by `delta` (negative = scroll down).
    Scroll {
        device: String,
        x: i32,
        y: i32,
        #[arg(allow_hyphen_values = true)]
        delta: i16,
        #[arg(long)]
        horizontal: bool,
        #[arg(long)]
        json: bool,
    },
    /// Bring a window to the foreground (and optionally move to SudoVDA virtual display).
    Focus {
        device: String,
        #[arg(long)]
        hwnd: u64,
        #[arg(long)]
        vdisplay: bool,
        #[arg(long)]
        json: bool,
    },
}

#[cfg(windows)]
fn needs_parent_console() -> bool {
    let mut args = std::env::args_os().skip(1);
    let Some(first) = args.next() else {
        return false;
    };
    let is_gui_or_bg = matches!(
        first.to_str(),
        Some(
            "lobby"
                | "service"
                | "helper"
                | "capture-agent"
                | "clip-files"
                | "audio-agent"
                | "desktop-icons"
                | "apply-update"
                | "fix-net"
                | "preview-view"
                | "preview-ctlbar"
        )
    );
    if !is_gui_or_bg {
        return true;
    }
    args.any(|a| a == "-h" || a == "--help" || a == "-V" || a == "--version")
}

/// Attaches to the caller's console (if any) for CLI invocations so interactive
/// commands print to PowerShell/CMD while preserving any redirected/piped stdio.
#[cfg(windows)]
fn attach_parent_console() {
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType},
        System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
            STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
        },
    };
    const HANDLES: [STD_HANDLE; 3] = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    unsafe {
        let saved: [Option<HANDLE>; 3] = HANDLES.map(|kind| {
            let h = GetStdHandle(kind).ok()?;
            (!h.is_invalid() && !h.0.is_null() && GetFileType(h) != FILE_TYPE_UNKNOWN).then_some(h)
        });
        if saved.iter().all(Option::is_some) {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
            for (kind, h) in HANDLES.into_iter().zip(saved) {
                if let Some(h) = h {
                    let _ = SetStdHandle(kind, h);
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn setup_process() {}

#[cfg(windows)]
fn setup_process() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    unsafe {
        // Real pixels everywhere: capture sizes, window sizes, pointer positions.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn main() -> Result<()> {
    #[cfg(windows)]
    if needs_parent_console() {
        attach_parent_console();
    }
    let parsed = Cli::parse();
    // The remote shell owns the console: a library's warning (a relay out of
    // reach) would land in the middle of the remote prompt.
    let console_is_remote = matches!(parsed.cmd, Some(Cmd::Shell { .. }));
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|s| s.parse::<tracing_subscriber::filter::LevelFilter>().ok())
        .unwrap_or(if console_is_remote {
            tracing_subscriber::filter::LevelFilter::OFF
        } else {
            tracing_subscriber::filter::LevelFilter::WARN
        });
    tracing_subscriber::fmt().with_max_level(level).init();
    stats::now_us();
    setup_process();
    let cmd = parsed.cmd.unwrap_or(Cmd::Lobby(Default::default()));
    match cmd {
        Cmd::Lobby(a) => {
            update::schedule_stale_cleanup();
            lobby::run(a)
        }
        Cmd::Id { key } => {
            let k = net::load_key(&key.unwrap_or_else(net::default_key_path))?;
            println!("{}", k.public());
            Ok(())
        }
        Cmd::Code(a) => cli::code(a),
        Cmd::Host(a) => {
            update::schedule_stale_cleanup();
            trace::init("host");
            goaway::install(false);
            #[cfg(target_os = "macos")]
            {
                macsys::ask_host_permissions();
                power::stay_awake_on_mains();
            }
            let opts = a.node_options(false);
            // macOS: the main thread serves AppKit's requests (the other
            // side's files when Finder pastes them) while the node runs.
            #[cfg(target_os = "macos")]
            let r = macsys::with_main_run_loop(move || runtime()?.block_on(node::run_headless(opts)));
            #[cfg(not(target_os = "macos"))]
            let r = runtime()?.block_on(node::run_headless(opts));
            leave_after_goodbye(r)
        }
        Cmd::View(a) => {
            trace::init("view");
            view::run(a)
        }
        Cmd::Devices(a) => cli::devices(a),
        Cmd::Shell { device } => exit_with(term::shell(&device)),
        Cmd::Exec {
            device,
            cwd,
            shell,
            stdin,
            file,
            timeout,
            detach,
            admin,
            max_output,
            json,
            command,
        } => {
            let shell = match term_proc::ShellKind::parse(&shell) {
                Ok(s) => s,
                Err(e) => return exit_with(Err(e)),
            };
            let opts = term::ExecCliOpts {
                cwd,
                shell,
                stdin_script: stdin,
                script_file: file,
                timeout_secs: timeout,
                detach,
                admin,
                max_output,
                json,
            };
            exit_with(term::exec_with_opts(&device, &command.join(" "), opts))
        }
        Cmd::Cp { exclude, max_size, admin, from, to } => term::cp_with_opts(
            &from,
            &to,
            term::CpCliOpts {
                excludes: exclude,
                max_bytes: max_size.saturating_mul(1024 * 1024),
                admin,
            },
        ),
        Cmd::Windows { device, filter, wait, json } => term::windows(&device, filter.as_deref(), wait, json),
        Cmd::Shot { device, out, hwnd, monitor, region, max_width, vdisplay, format, quality, json } => {
            term::shot(&device, out, hwnd, monitor, region.as_deref(), max_width, vdisplay, format.as_deref(), quality, json)
        }
        Cmd::Ui { action } => match action {
            UiCmd::Tree { device, hwnd, max_depth, max_nodes, json } => {
                term::ui(&device, agent_gui::GuiReq::UiTree { hwnd, max_depth, max_nodes }, json)
            }
            UiCmd::Invoke { device, hwnd, name, auto_id, control_type, json } => {
                term::ui(&device, agent_gui::GuiReq::UiInvoke { hwnd, name, auto_id, control_type }, json)
            }
            UiCmd::SetValue { device, hwnd, name, auto_id, value, json } => {
                term::ui(&device, agent_gui::GuiReq::UiSetValue { hwnd, name, auto_id, value }, json)
            }
            UiCmd::Click { device, x, y, button, double, hwnd, bg, vdisplay, json } => {
                let btn = match button.to_ascii_lowercase().as_str() {
                    "left" | "l" => 0,
                    "right" | "r" => 1,
                    "middle" | "m" => 2,
                    other => anyhow::bail!("unknown button `{other}` (expected left, right, or middle)"),
                };
                term::ui(&device, agent_gui::GuiReq::UiClick { x, y, button: btn, double, hwnd, bg, vdisplay }, json)
            }
            UiCmd::Type { device, text, hwnd, enter, vdisplay, raw_keys, json } => {
                term::ui(&device, agent_gui::GuiReq::UiType { text, hwnd, enter, vdisplay, raw_keys }, json)
            }
            UiCmd::Key { device, combo, hwnd, vdisplay, json } => {
                term::ui(&device, agent_gui::GuiReq::UiKey { combo, hwnd, vdisplay }, json)
            }
            UiCmd::Scroll { device, x, y, delta, horizontal, json } => {
                term::ui(&device, agent_gui::GuiReq::UiScroll { x, y, delta, horizontal }, json)
            }
            UiCmd::Focus { device, hwnd, vdisplay, json } => {
                term::ui(&device, agent_gui::GuiReq::UiFocus { hwnd, vdisplay }, json)
            }
        },
        Cmd::Set(a) => cli::set(a),
        Cmd::Ctl(a) => cli::ctl(a),
        Cmd::EncTest(a) => enctest::run(a),
        Cmd::InstallService { allow, from_lobby, lobby_pid } => {
            if from_lobby.is_some() {
                install::report_to_lobby(from_lobby.as_deref())?;
            }
            install::install(&allow, from_lobby.as_deref(), lobby_pid)
        }
        Cmd::UninstallService { from_lobby, lobby_pid } => {
            if from_lobby.is_some() {
                install::report_to_lobby(from_lobby.as_deref())?;
            }
            install::uninstall(from_lobby.as_deref(), lobby_pid)
        }
        Cmd::ServiceStatus => install::status(),
        Cmd::Vdisplay(a) => cli::vdisplay(a),
        Cmd::Update(a) => update::run_cli(a),
        Cmd::Deploy(a) => deploy::run_cli(a),
        Cmd::Doctor(a) => doctor::run_cli(a),
        Cmd::FixNet(a) => doctor::run_fix_net(a),
        Cmd::ApplyUpdate(a) => update::apply_update(a),
        Cmd::Service { key } => {
            update::schedule_stale_cleanup();
            service::run(key)
        }
        #[cfg(target_os = "macos")]
        Cmd::PrivacyCover { name } => privacy::run_cover(&name),
        Cmd::Helper(mut a) => {
            service::set_key(a.key.clone());
            service::redirect_output("helper")?;
            if let Err(e) = service::allow_com_from_user() {
                log!("helper: files copied on the other side cannot be pasted here: {e:#}");
            }
            desktop::enable();
            goaway::install(true);
            power::stay_awake_on_mains();
            a.key = Some(a.key.unwrap_or_else(service::key_path));
            let r = runtime()?.block_on(node::run_headless(a.node_options(true)));
            if let Err(e) = &r {
                log!("helper: {e:#}");
            }
            leave_after_goodbye(r)
        }
        #[cfg(windows)]
        Cmd::CaptureAgent { device } => wgc::serve(&device),
        #[cfg(not(windows))]
        Cmd::CaptureAgent { .. } => anyhow::bail!("capture-agent is only used by the Windows service"),
        Cmd::ClipFiles => clipboard::print_copied_files(),
        Cmd::AudioAgent => audio::agent::serve(),
        #[cfg(windows)]
        Cmd::DesktopIcons { action } => desktop_icons::run_cli(&action),
        #[cfg(not(windows))]
        Cmd::DesktopIcons { .. } => anyhow::bail!("desktop-icons is only used on Windows"),
        #[cfg(feature = "preview")]
        Cmd::PreviewView { name, no_display, fullscreen } => view::run_preview(&name, no_display, fullscreen),
        #[cfg(feature = "preview")]
        Cmd::PreviewCtlbar { name } => {
            let key = net::default_key_path();
            crate::i18n::init_from_key(&key);
            crate::theme::init_from_key(&key);
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let _bar = ctlbar::show(&name, move || {
                let _ = tx.send(());
            });
            let _ = rx.recv();
            Ok(())
        }
    }
}

/// Exits with the remote command's code; our own failures are 255 with the reason on stderr.
fn exit_with(r: Result<i32>) -> Result<()> {
    match r {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("remote-control: {e:#}");
            std::process::exit(255)
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_multi_thread().enable_all().build()?)
}

/// After the goodbye the session threads may still be capturing or waiting
/// on the clipboard; dropping the runtime would wait for them.
fn leave_after_goodbye(r: Result<()>) -> Result<()> {
    if r.is_ok() && goaway::requested() {
        let code = goaway::exit_code();
        log!("closed the sessions; exiting (code {code})");
        std::process::exit(code);
    }
    r
}
