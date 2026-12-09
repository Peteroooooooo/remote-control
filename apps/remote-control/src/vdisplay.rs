//! Multi-monitor SudoVDA virtual display manager for Windows 10/11.
//!
//! Owns the full lifecycle of virtual displays on the host:
//! - Persistent displays created locally (Settings page / CLI): saved to
//!   `vdisplays.txt` next to the device key and automatically restored on start.
//! - Temporary / Auto displays created by a remote controller: kept for 2 minutes
//!   after disconnect so network switches reconnect seamlessly, then deleted.
//! - Watchdog keepalive thread (`IOCTL_DRIVER_PING` every 1 s) so SudoVDA's 3 s
//!   watchdog auto-cleans displays on crash/stop.
//! - Clone-mode detection: automatically switches to Extend topology when Windows
//!   places a newly attached virtual display in Clone mode on a laptop.
//! - Screens that were off stay off: a new monitor combination gets Windows'
//!   default "extend all", which would also switch them on.

use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
            DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO,
            DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
            DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TOPOLOGY_CLONE,
            DISPLAYCONFIG_TOPOLOGY_ID, DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo,
            GetDisplayConfigBufferSizes, QDC_ALL_PATHS, QDC_DATABASE_CURRENT, QDC_ONLY_ACTIVE_PATHS,
            QDC_VIRTUAL_MODE_AWARE, QueryDisplayConfig, SDC_ALLOW_CHANGES, SDC_APPLY,
            SDC_SAVE_TO_DATABASE, SDC_TOPOLOGY_EXTEND, SDC_USE_SUPPLIED_DISPLAY_CONFIG,
            SetDisplayConfig,
        },
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LUID, POINTL, RECT},
        Graphics::Gdi::{
            CDS_NORESET, CDS_SET_PRIMARY, CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW,
            DEVMODEW, DISP_CHANGE_SUCCESSFUL, DISPLAYCONFIG_PATH_ACTIVE,
            DISPLAYCONFIG_PATH_MODE_IDX_INVALID, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
            DM_PELSWIDTH, DM_POSITION, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
        },
        System::{IO::DeviceIoControl, SystemInformation::GetTickCount64},
    },
    core::{GUID, HSTRING, PCWSTR},
};

use crate::{log, store, vdisplay_driver};

pub const MAX_VIRTUAL_DISPLAYS: usize = 4;
pub const MIN_LONG_SIDE: u16 = 1280;
pub const MAX_LONG_SIDE: u16 = 3840;
pub const MIN_SHORT_SIDE: u16 = 720;
pub const MAX_SHORT_SIDE: u16 = 2160;
pub const MIN_HZ: u16 = 60;
pub const MAX_HZ: u16 = 240;

pub const DEFAULT_WIDTH: u16 = 1920;
pub const DEFAULT_HEIGHT: u16 = 1080;
pub const DEFAULT_HZ: u16 = 60;

/// How long temporary/auto displays survive after the creating controller disconnects.
pub const TEMP_GRACE_DURATION: Duration = Duration::from_secs(120);

const EDID_NAME: &[u8] = b"RC Virtual";

// SudoVDA CTL_CODE(FILE_DEVICE_UNKNOWN=0x22, func, METHOD_BUFFERED=0, FILE_ANY_ACCESS=0)
const IOCTL_SUDO_ADD: u32 = (0x22 << 16) | (0x800 << 2);
const IOCTL_SUDO_REMOVE: u32 = (0x22 << 16) | (0x801 << 2);
const IOCTL_SUDO_PING: u32 = (0x22 << 16) | (0x888 << 2);

// Undocumented DisplayConfig DPI packets used by Windows Settings.
const DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE: i32 = -3;
const DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE: i32 = -4;
const DPI_SCALE_STEPS: &[u16] = &[100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

#[repr(C)]
struct SudoAddParams {
    width: u32,
    height: u32,
    refresh_rate: u32,
    monitor_guid: GUID,
    device_name: [u8; 14],
    serial_number: [u8; 14],
}

#[repr(C)]
#[derive(Default)]
struct SudoAddOut {
    adapter_luid: LUID,
    target_id: u32,
}

#[repr(C)]
struct SudoRemoveParams {
    monitor_guid: GUID,
}

#[repr(C)]
struct DisplayConfigDpiGet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min_scale_rel: i32,
    cur_scale_rel: i32,
    max_scale_rel: i32,
}

#[repr(C)]
struct DisplayConfigDpiSet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    scale_rel: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayKind {
    Persistent,
    Temporary,
    Auto,
}

impl DisplayKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DisplayKind::Persistent => "persistent",
            DisplayKind::Temporary => "temporary",
            DisplayKind::Auto => "auto",
        }
    }

    pub fn to_wire(self) -> u8 {
        match self {
            DisplayKind::Persistent => crate::proto::VDISP_KIND_PERSISTENT,
            DisplayKind::Temporary => crate::proto::VDISP_KIND_TEMP,
            DisplayKind::Auto => crate::proto::VDISP_KIND_AUTO,
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "persistent" => Some(DisplayKind::Persistent),
            "temporary" => Some(DisplayKind::Temporary),
            "auto" => Some(DisplayKind::Auto),
            _ => None,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            DisplayKind::Persistent => "常驻",
            DisplayKind::Temporary => "临时",
            DisplayKind::Auto => "自动",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplaySource {
    Local,
    Remote { peer_id: String, peer_name: String },
}

#[derive(Clone, Debug)]
pub struct VirtualDisplayInfo {
    /// 1-based display slot ("虚拟屏 1", "虚拟屏 2", ...), taking the smallest free number.
    pub slot: u8,
    /// Stable lowercase GUID string (matches `guid`).
    pub id: String,
    pub guid: GUID,
    /// Windows GDI device name, e.g. `\\.\DISPLAY5`.
    pub device_name: String,
    pub adapter_luid: LUID,
    pub target_id: u32,
    pub width: u16,
    pub height: u16,
    pub hz: u16,
    pub dpi_percent: u16,
    pub kind: DisplayKind,
    pub source: DisplaySource,
    /// For `Remote` displays, the per-peer slot index used to derive a deterministic GUID.
    pub peer_slot: u8,
    /// Set when the creating controller disconnects; deleted once elapsed.
    pub expires_at: Option<Instant>,
}

impl VirtualDisplayInfo {
    pub fn expires_in_secs(&self) -> Option<u64> {
        self.expires_at
            .map(|t| t.saturating_duration_since(Instant::now()).as_secs())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverState {
    NotInstalled,
    Installing,
    Installed,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPersistentDisplay {
    pub slot: u8,
    pub width: u16,
    pub height: u16,
    pub hz: u16,
    pub dpi_percent: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistentConfig {
    pub last_width: u16,
    pub last_height: u16,
    pub last_hz: u16,
    pub displays: Vec<SavedPersistentDisplay>,
}

impl Default for PersistentConfig {
    fn default() -> Self {
        Self {
            last_width: DEFAULT_WIDTH,
            last_height: DEFAULT_HEIGHT,
            last_hz: DEFAULT_HZ,
            displays: Vec::new(),
        }
    }
}

pub fn config_path(key_path: &Path) -> PathBuf {
    key_path.with_file_name("vdisplays.txt")
}

impl PersistentConfig {
    pub fn load(path: &Path) -> Self {
        let mut cfg = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else {
            return cfg;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            match f[0] {
                "last" if f.len() >= 4 => {
                    if let (Ok(w), Ok(h), Ok(raw_hz)) = (
                        f[1].parse::<u16>(),
                        f[2].parse::<u16>(),
                        f[3].parse::<u16>(),
                    ) && let Ok((w, h, hz)) = validate_spec(w, h, if raw_hz == 59 { 60 } else { raw_hz })
                    {
                        cfg.last_width = w;
                        cfg.last_height = h;
                        cfg.last_hz = hz;
                    }
                }
                "display" if f.len() >= 5 => {
                    if let (Ok(slot), Ok(w), Ok(h), Ok(raw_hz)) = (
                        f[1].parse::<u8>(),
                        f[2].parse::<u16>(),
                        f[3].parse::<u16>(),
                        f[4].parse::<u16>(),
                    ) && (1..=MAX_VIRTUAL_DISPLAYS as u8).contains(&slot)
                        && let Ok((w, h, hz)) = validate_spec(w, h, if raw_hz == 59 { 60 } else { raw_hz })
                    {
                        let dpi = f
                            .get(5)
                            .and_then(|s| s.parse::<u16>().ok())
                            .unwrap_or(0);
                        if !cfg.displays.iter().any(|d| d.slot == slot) {
                            cfg.displays.push(SavedPersistentDisplay {
                                slot,
                                width: w,
                                height: h,
                                hz,
                                dpi_percent: dpi,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        cfg.displays.sort_by_key(|d| d.slot);
        cfg.displays.truncate(MAX_VIRTUAL_DISPLAYS);
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut out = String::from("# remote-control virtual displays v1\n");
        out += &format!(
            "last\t{}\t{}\t{}\n",
            self.last_width, self.last_height, self.last_hz
        );
        for d in &self.displays {
            out += &format!(
                "display\t{}\t{}\t{}\t{}\t{}\n",
                d.slot, d.width, d.height, d.hz, d.dpi_percent
            );
        }
        store::write_atomic(path, out.as_bytes())
    }

    pub fn next_free_slot(&self) -> Option<u8> {
        (1..=MAX_VIRTUAL_DISPLAYS as u8)
            .find(|s| !self.displays.iter().any(|d| d.slot == *s))
    }
}

/// Validates and normalizes a custom virtual display specification (Plan §3.4):
/// - Long side: 1280..=3840, short side: 720..=2160 (both landscape and portrait allowed)
/// - Refresh rate: 60..=240 Hz
/// - Odd width or height is rounded down by 1 (video encoders require even dimensions)
pub fn validate_spec(width: u16, height: u16, hz: u16) -> Result<(u16, u16, u16)> {
    let long = width.max(height);
    let short = width.min(height);
    if !(MIN_LONG_SIDE..=MAX_LONG_SIDE).contains(&long)
        || !(MIN_SHORT_SIDE..=MAX_SHORT_SIDE).contains(&short)
    {
        bail!(
            "{width}×{height} 不支持：长边要 {MIN_LONG_SIDE}–{MAX_LONG_SIDE}，短边要 {MIN_SHORT_SIDE}–{MAX_SHORT_SIDE}（横竖都行）"
        );
    }
    if !(MIN_HZ..=MAX_HZ).contains(&hz) {
        bail!("刷新率范围：{} 到 {} Hz", MIN_HZ, MAX_HZ);
    }
    Ok((width & !1, height & !1, hz))
}

/// Deterministic GUID for a locally created persistent virtual display (Plan §3.10).
pub fn derive_persistent_guid(host_id: &str, slot: u8) -> GUID {
    derive_guid(b"rc-vdisplay-persistent-v1", host_id.as_bytes(), slot)
}

/// Deterministic GUID for a controller-created temporary or auto virtual display (Plan §3.10).
pub fn derive_remote_guid(peer_id: &str, peer_slot: u8) -> GUID {
    derive_guid(b"rc-vdisplay-remote-v1", peer_id.as_bytes(), peer_slot)
}

fn derive_guid(domain: &[u8], owner: &[u8], index: u8) -> GUID {
    let mut h = Sha256::new();
    h.update(domain);
    h.update([0]);
    h.update(owner);
    h.update([0, index]);
    let d = h.finalize();
    let d1 = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
    let d2 = u16::from_be_bytes([d[4], d[5]]);
    let d3 = (u16::from_be_bytes([d[6], d[7]]) & 0x0FFF) | 0x5000; // UUID v5 variant bits
    let mut d4 = [0u8; 8];
    d4.copy_from_slice(&d[8..16]);
    d4[0] = (d4[0] & 0x3F) | 0x80;
    GUID::from_values(d1, d2, d3, d4)
}

pub fn guid_to_string(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn serial_from_guid(g: &GUID) -> [u8; 14] {
    let text = format!("RCV{:08X}", g.data1);
    let mut buf = [0u8; 14];
    let bytes = text.as_bytes();
    let n = bytes.len().min(13);
    buf[..n].copy_from_slice(&bytes[..n]);
    buf
}

fn snap_dpi(target: u16) -> u16 {
    DPI_SCALE_STEPS
        .iter()
        .copied()
        .min_by_key(|&v| v.abs_diff(target))
        .unwrap_or(100)
        .clamp(100, 300)
}

struct State {
    displays: Vec<VirtualDisplayInfo>,
    // Driver acknowledged removal; keep the slot reserved pending Windows' topology update.
    closing: Vec<GUID>,
    config: PersistentConfig,
    /// `Some(Installing)` or `Some(Failed(_))` overrides live probe; `None` probes driver live.
    driver_override: Option<DriverState>,
    /// Cached result of `vdisplay_driver::driver_installed()` so frequent UI snapshots don't hit SetupAPI.
    driver_probe_cache: Option<(Instant, bool)>,
}

struct ManagerInner {
    host_id: String,
    config_path: PathBuf,
    /// Serializes mutating driver / display operations without blocking state reads.
    op_lock: Mutex<()>,
    state: Mutex<State>,
    on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Optional gate returning `false` while background display reconciliation
    /// must not run (e.g. while privacy screen is active with physical monitors off).
    reconcile_guard: Mutex<Option<Arc<dyn Fn() -> bool + Send + Sync>>>,
    stop: AtomicBool,
    /// Wakes the watchdog when a display is added or on shutdown.
    wake: std::sync::Condvar,
    watchdog: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    pub pruned_ephemeral: usize,
    pub restored_persistent: usize,
    pub failed_persistent: usize,
    pub refreshed_names: usize,
    pub skipped: bool,
}

impl ReconcileReport {
    pub fn changed(self) -> bool {
        self.pruned_ephemeral > 0
            || self.restored_persistent > 0
            || self.failed_persistent > 0
            || self.refreshed_names > 0
    }
}

#[derive(Clone)]
pub struct VirtualDisplayManager {
    inner: Arc<ManagerInner>,
}

impl VirtualDisplayManager {
    pub fn new(
        host_id: String,
        config_path: PathBuf,
        on_change: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let config = PersistentConfig::load(&config_path);
        let inner = Arc::new(ManagerInner {
            host_id,
            config_path,
            op_lock: Mutex::new(()),
            state: Mutex::new(State {
                displays: Vec::new(),
                closing: Vec::new(),
                config,
                driver_override: None,
                driver_probe_cache: None,
            }),
            on_change: Mutex::new(on_change),
            reconcile_guard: Mutex::new(None),
            stop: AtomicBool::new(false),
            wake: std::sync::Condvar::new(),
            watchdog: Mutex::new(None),
        });
        let mgr = Self { inner };
        mgr.start_watchdog();
        mgr
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.inner.on_change.lock().unwrap() = Some(cb);
    }

    /// Installs a predicate that must return `true` before background
    /// reconciliation may mutate Windows display topology.
    pub fn set_reconcile_guard(&self, guard: Arc<dyn Fn() -> bool + Send + Sync>) {
        *self.inner.reconcile_guard.lock().unwrap() = Some(guard);
    }

    fn can_reconcile(&self) -> bool {
        self.inner
            .reconcile_guard
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|g| g())
    }

    fn notify(&self) {
        let cb = self.inner.on_change.lock().unwrap().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    fn start_watchdog(&self) {
        let mgr = self.clone();
        let handle = thread::Builder::new()
            .name("vdisplay-watchdog".into())
            .spawn(move || {
                let inner = &mgr.inner;
                let mut st = inner.state.lock().unwrap();
                let mut last_ping_failed = false;
                let mut last_tick_ms: Option<u64> = None;
                while !inner.stop.load(Ordering::Relaxed) {
                    // No display to keep alive: sleep until one is added.
                    if st.displays.is_empty() {
                        last_ping_failed = false;
                        last_tick_ms = None;
                        st = inner.wake.wait(st).unwrap();
                        continue;
                    }
                    let now = Instant::now();
                    let expired: Vec<_> = st
                        .displays
                        .iter()
                        .filter_map(|d| {
                            let deadline = d.expires_at?;
                            (deadline <= now).then(|| (d.id.clone(), deadline))
                        })
                        .collect();
                    drop(st);

                    // `GetTickCount64` is monotonic and advances across S3/S4/Modern Standby
                    // without jumping on NTP or wall-clock changes.
                    let tick_ms = unsafe { GetTickCount64() };
                    let gap_ms = last_tick_ms.map_or(0, |prev| tick_ms.saturating_sub(prev));
                    last_tick_ms = Some(tick_ms);
                    let mut need_reconcile = gap_ms >= 2500;

                    match sudo_ping() {
                        Ok(()) => {
                            if last_ping_failed {
                                last_ping_failed = false;
                                need_reconcile = true;
                            }
                        }
                        Err(e) => {
                            last_ping_failed = true;
                            log!("vdisplay: watchdog ping failed: {e:#}");
                        }
                    }

                    if need_reconcile && !last_ping_failed && !inner.stop.load(Ordering::Relaxed) {
                        log!("vdisplay: watchdog detected ping recovery or {gap_ms} ms stall; reconciling displays");
                        match mgr.reconcile_displays() {
                            Ok(rep) if rep.changed() => {
                                log!("vdisplay: watchdog reconcile finished: {rep:?}");
                            }
                            Ok(_) => {}
                            Err(e) => log!("vdisplay: watchdog reconcile failed: {e:#}"),
                        }
                        last_tick_ms = Some(unsafe { GetTickCount64() });
                    }

                    for (id, deadline) in expired {
                        if let Err(e) = mgr.close_if_grace_expired(&id, deadline) {
                            log!("vdisplay: failed to remove expired display {id}: {e:#}");
                        }
                        let _ = sudo_ping();
                        last_tick_ms = Some(unsafe { GetTickCount64() });
                    }

                    st = inner.state.lock().unwrap();
                    if !inner.stop.load(Ordering::Relaxed) {
                        st = inner.wake.wait_timeout(st, Duration::from_secs(1)).unwrap().0;
                    }
                }
            })
            .ok();
        *self.inner.watchdog.lock().unwrap() = handle;
    }

    /// Restores all persistent displays saved in `vdisplays.txt` if the driver is installed.
    pub fn restore_persistent(&self) {
        if !vdisplay_driver::driver_installed() {
            return;
        }
        let saved = {
            let st = self.inner.state.lock().unwrap();
            st.config.displays.clone()
        };
        if saved.is_empty() {
            return;
        }
        log!("vdisplay: restoring {} persistent virtual display(s)", saved.len());
        for d in saved {
            if let Err(e) = self.create_persistent(Some(d.slot), d.width, d.height, d.hz, d.dpi_percent) {
                log!("vdisplay: failed to restore persistent slot {}: {e:#}", d.slot);
            }
        }
    }

    /// The driver's state. `fresh` probes the driver now (before acting on
    /// it); otherwise a probe up to 2 s old serves, so frequent UI snapshots
    /// don't hit SetupAPI.
    pub fn driver_state(&self, fresh: bool) -> DriverState {
        {
            let st = self.inner.state.lock().unwrap();
            if let Some(ov) = st.driver_override.clone() {
                return ov;
            }
            if !fresh
                && let Some((at, installed)) = st.driver_probe_cache
                && at.elapsed() < Duration::from_secs(2)
            {
                return if installed {
                    DriverState::Installed
                } else {
                    DriverState::NotInstalled
                };
            }
        }
        let installed = vdisplay_driver::driver_installed();
        self.inner.state.lock().unwrap().driver_probe_cache = Some((Instant::now(), installed));
        if installed {
            DriverState::Installed
        } else {
            DriverState::NotInstalled
        }
    }

    pub fn list(&self) -> Vec<VirtualDisplayInfo> {
        let mut list = self.inner.state.lock().unwrap().displays.clone();
        list.sort_by_key(|d| d.slot);
        list
    }

    /// Returns currently active virtual displays with live GDI device names
    /// resolved via CCD `(adapter_luid, target_id)`. Inactive/ghost entries are
    /// omitted so recycled `\\.\DISPLAYx` names can never mislabel physical monitors.
    /// Falls back to `list()` if the CCD query fails transiently.
    pub fn list_live(&self) -> Vec<VirtualDisplayInfo> {
        let Ok(active_paths) = list_active_paths_result() else {
            return self.list();
        };
        let mut st = self.inner.state.lock().unwrap();
        let mut live = Vec::with_capacity(st.displays.len());
        for d in &mut st.displays {
            if let Some(p) = active_paths
                .iter()
                .find(|p| same_luid(p.adapter_luid, d.adapter_luid) && p.target_id == d.target_id)
            {
                if !d.device_name.eq_ignore_ascii_case(&p.device_name) {
                    log!(
                        "vdisplay: slot {} ({}) GDI name changed {} -> {}",
                        d.slot,
                        d.id,
                        d.device_name,
                        p.device_name
                    );
                    d.device_name = p.device_name.clone();
                }
                live.push(d.clone());
            }
        }
        live.sort_by_key(|d| d.slot);
        live
    }

    /// Number of tracked virtual displays currently active in Windows CCD.
    /// Falls back to the in-memory count if the CCD query fails transiently.
    pub fn active_display_count(&self) -> usize {
        self.list_live().len()
    }

    /// Reconciles tracked displays and saved persistent entries against Windows CCD's
    /// live active paths:
    /// - Refreshes GDI `device_name` for still-active displays whose `\\.\DISPLAYx` changed.
    /// - Prunes dead `Temporary` / `Auto` ghost entries (with best-effort driver removal).
    /// - Re-attaches missing or CCD-inactive `Persistent` displays from `vdisplays.txt`
    ///   without discarding their saved config if a transient attach attempt fails.
    ///
    /// Skipped immediately when `reconcile_guard` returns `false` (e.g. while privacy
    /// screen is active or transitioning) so background recovery can never wake physical
    /// displays or overwrite Windows' persistent CCD database with a physical-off topology.
    pub fn reconcile_displays(&self) -> Result<ReconcileReport> {
        self.reconcile_displays_inner(false)
    }

    /// Reconciles displays on behalf of `PrivacyController::enable` (which already holds
    /// its own transition lock before disabling physical displays, so it bypasses the
    /// background privacy guard while still serializing on `self.inner.op_lock`).
    pub(crate) fn reconcile_displays_now(&self) -> Result<ReconcileReport> {
        self.reconcile_displays_inner(true)
    }

    fn reconcile_displays_inner(&self, bypass_guard: bool) -> Result<ReconcileReport> {
        let _op = self.inner.op_lock.lock().unwrap();
        if !bypass_guard && !self.can_reconcile() {
            return Ok(ReconcileReport { skipped: true, ..Default::default() });
        }
        if !vdisplay_driver::driver_installed() {
            return Ok(ReconcileReport::default());
        }
        let _ = crate::desktop::follow();
        let active_paths = list_active_paths_result()?;

        let plan = {
            let st = self.inner.state.lock().unwrap();
            plan_reconcile(&st.displays, &st.config.displays, &active_paths, &st.closing)
        };
        if plan.is_empty() {
            return Ok(ReconcileReport::default());
        }

        let mut report = ReconcileReport::default();
        let mut ephemeral_to_remove: Vec<VirtualDisplayInfo> = Vec::new();
        {
            let mut st = self.inner.state.lock().unwrap();
            for (id, new_name) in &plan.name_updates {
                if let Some(d) = st.displays.iter_mut().find(|d| d.id == *id)
                    && !d.device_name.eq_ignore_ascii_case(new_name)
                {
                    log!(
                        "vdisplay: reconcile updated slot {} ({}) device name {} -> {}",
                        d.slot,
                        d.id,
                        d.device_name,
                        new_name
                    );
                    d.device_name = new_name.clone();
                    report.refreshed_names += 1;
                }
            }
            if !plan.prune_ephemeral_ids.is_empty() {
                let mut remaining = Vec::with_capacity(st.displays.len());
                for d in std::mem::take(&mut st.displays) {
                    if plan.prune_ephemeral_ids.iter().any(|id| id == &d.id) {
                        ephemeral_to_remove.push(d);
                    } else {
                        remaining.push(d);
                    }
                }
                st.displays = remaining;
            }
        }

        for ghost in ephemeral_to_remove {
            log!(
                "vdisplay: reconcile pruned inactive {:?} slot {} ({}) {}",
                ghost.kind,
                ghost.slot,
                ghost.id,
                ghost.device_name
            );
            let _ = sudo_remove_display(ghost.guid);
            report.pruned_ephemeral += 1;
        }

        for saved in plan.restore_persistent {
            if !bypass_guard && !self.can_reconcile() {
                report.skipped = true;
                break;
            }
            let guid = derive_persistent_guid(&self.inner.host_id, saved.slot);
            log!(
                "vdisplay: reconcile restoring persistent slot {} ({}x{}@{}Hz)",
                saved.slot,
                saved.width,
                saved.height,
                saved.hz
            );
            match attach_sudo_display(saved.width, saved.height, saved.hz, saved.dpi_percent, guid, self.can_reconcile()) {
                Ok(hw) => {
                    let info = VirtualDisplayInfo {
                        slot: saved.slot,
                        id: guid_to_string(&guid),
                        guid,
                        device_name: hw.device_name,
                        adapter_luid: hw.adapter_luid,
                        target_id: hw.target_id,
                        width: hw.width,
                        height: hw.height,
                        hz: hw.hz,
                        dpi_percent: hw.dpi_percent,
                        kind: DisplayKind::Persistent,
                        source: DisplaySource::Local,
                        peer_slot: 0,
                        expires_at: None,
                    };
                    let mut st = self.inner.state.lock().unwrap();
                    st.displays.retain(|d| d.slot != saved.slot);
                    st.displays.push(info.clone());
                    st.displays.sort_by_key(|d| d.slot);
                    log!(
                        "vdisplay: reconcile restored persistent slot {} ({}) on {} {}x{}@{}Hz",
                        info.slot,
                        info.id,
                        info.device_name,
                        info.width,
                        info.height,
                        info.hz
                    );
                    report.restored_persistent += 1;
                }
                Err(e) => {
                    log!(
                        "vdisplay: reconcile failed to restore persistent slot {}: {e:#} (keeping saved config for retry)",
                        saved.slot
                    );
                    // Remove any dead ghost entry from live state without touching `st.config.displays`
                    // so callers do not reuse a stale record and future reconciles will retry.
                    let mut st = self.inner.state.lock().unwrap();
                    let before = st.displays.len();
                    st.displays.retain(|d| !(d.slot == saved.slot && d.kind == DisplayKind::Persistent));
                    if st.displays.len() != before {
                        report.failed_persistent += 1;
                    }
                }
            }
        }

        if report.changed() {
            self.inner.wake.notify_all();
            self.notify();
        }
        Ok(report)
    }

    pub(crate) fn with_stable_topology<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _op = self.inner.op_lock.try_lock().map_err(|_| crate::privacy::LayoutNotReady)?;
        f()
    }

    pub fn last_local_spec(&self) -> (u16, u16, u16) {
        let st = self.inner.state.lock().unwrap();
        (st.config.last_width, st.config.last_height, st.config.last_hz)
    }

    /// Creates a locally owned persistent virtual display (Settings page / CLI).
    pub fn add_persistent(&self, width: u16, height: u16, hz: u16) -> Result<VirtualDisplayInfo> {
        let (w, h, hz) = validate_spec(width, height, hz)?;
        self.create_persistent(None, w, h, hz, 0)
    }

    fn create_persistent(
        &self,
        restore_slot: Option<u8>,
        w: u16,
        h: u16,
        hz: u16,
        dpi_percent: u16,
    ) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        if !vdisplay_driver::driver_installed() {
            bail!("未安装虚拟屏驱动（请先运行 vdisplay install 或在设置页安装）");
        }
        let slot = {
            let st = self.inner.state.lock().unwrap();
            match persistent_slot(&st.displays, &st.config.displays, restore_slot)? {
                PersistentSlot::Free(slot) => slot,
                PersistentSlot::Restored(existing) => return Ok(existing.clone()),
            }
        };

        let guid = derive_persistent_guid(&self.inner.host_id, slot);
        let hw = attach_sudo_display(w, h, hz, dpi_percent, guid, true)?;
        let info = VirtualDisplayInfo {
            slot,
            id: guid_to_string(&guid),
            guid,
            device_name: hw.device_name,
            adapter_luid: hw.adapter_luid,
            target_id: hw.target_id,
            width: hw.width,
            height: hw.height,
            hz: hw.hz,
            dpi_percent: hw.dpi_percent,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        };

        {
            let mut st = self.inner.state.lock().unwrap();
            st.displays.push(info.clone());
            st.displays.sort_by_key(|d| d.slot);
            if restore_slot.is_none() {
                st.config.last_width = w;
                st.config.last_height = h;
                st.config.last_hz = hz;
                upsert_persistent_config(&mut st, &info, &self.inner.config_path);
            }
        }
        log!(
            "vdisplay: created persistent slot {} ({}) on {} {}x{}@{}Hz",
            info.slot,
            info.id,
            info.device_name,
            info.width,
            info.height,
            info.hz
        );
        self.inner.wake.notify_all();
        self.notify();
        Ok(info)
    }

    /// Creates a controller-owned temporary or auto virtual display.
    pub fn add_remote(
        &self,
        peer_id: &str,
        peer_name: &str,
        kind: DisplayKind,
        width: u16,
        height: u16,
        hz: u16,
        dpi_percent: u16,
    ) -> Result<VirtualDisplayInfo> {
        let (w, h, hz) = validate_spec(width, height, hz)?;
        let _op = self.inner.op_lock.lock().unwrap();
        if !vdisplay_driver::driver_installed() {
            bail!("对方未安装虚拟屏驱动");
        }
        let (slot, peer_slot) = {
            let st = self.inner.state.lock().unwrap();
            if st.displays.len() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
            let slot = next_free_remote_slot(&st.displays, &st.config.displays)
                .ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?;
            let peer_slot = next_free_peer_slot(&st.displays, peer_id);
            (slot, peer_slot)
        };

        let guid = derive_remote_guid(peer_id, peer_slot);
        let hw = attach_sudo_display(w, h, hz, dpi_percent, guid, true)?;
        let info = VirtualDisplayInfo {
            slot,
            id: guid_to_string(&guid),
            guid,
            device_name: hw.device_name,
            adapter_luid: hw.adapter_luid,
            target_id: hw.target_id,
            width: hw.width,
            height: hw.height,
            hz: hw.hz,
            dpi_percent: hw.dpi_percent,
            kind,
            source: DisplaySource::Remote {
                peer_id: peer_id.to_string(),
                peer_name: peer_name.to_string(),
            },
            peer_slot,
            expires_at: None,
        };

        {
            let mut st = self.inner.state.lock().unwrap();
            st.displays.push(info.clone());
            st.displays.sort_by_key(|d| d.slot);
        }
        log!(
            "vdisplay: created {:?} slot {} ({}) for {} on {} {}x{}@{}Hz (dpi={})",
            info.kind,
            info.slot,
            info.id,
            peer_name,
            info.device_name,
            info.width,
            info.height,
            info.hz,
            info.dpi_percent
        );
        self.inner.wake.notify_all();
        self.notify();
        Ok(info)
    }

    pub fn close_by_slot(&self, slot: u8, check: impl FnOnce(&str) -> Result<()>) -> Result<VirtualDisplayInfo> {
        let live_id = {
            let st = self.inner.state.lock().unwrap();
            st.displays
                .iter()
                .find(|d| d.slot == slot)
                .map(|d| d.id.clone())
        };
        if let Some(id) = live_id {
            check(&id)?;
            return self.close_by_id(&id);
        }
        let guid = derive_persistent_guid(&self.inner.host_id, slot);
        check(&guid_to_string(&guid))?;
        // If a saved persistent slot failed to attach and is not currently in `st.displays`,
        // still allow removing it cleanly from `vdisplays.txt` and best-effort from the driver.
        let _op = self.inner.op_lock.lock().unwrap();
        let saved = {
            let mut st = self.inner.state.lock().unwrap();
            if st.displays.iter().any(|d| d.slot == slot) {
                bail!("虚拟屏状态已变化，请重试 / Display changed; retry");
            }
            remove_persistent_config(&mut st, slot, &self.inner.config_path)?
                .with_context(|| format!("没有序号为 {slot} 的虚拟屏"))?
        };
        let _ = sudo_remove_display(guid);
        self.notify();
        Ok(VirtualDisplayInfo {
            slot: saved.slot,
            id: guid_to_string(&guid),
            guid,
            device_name: String::new(),
            adapter_luid: LUID::default(),
            target_id: 0,
            width: saved.width,
            height: saved.height,
            hz: saved.hz,
            dpi_percent: saved.dpi_percent,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        })
    }

    /// Strict, idempotent teardown of the temporary monitor owned by a privacy
    /// transition. Keep the record on driver error so a recovery attempt can retry.
    pub(crate) fn close_privacy_temporary_if_present(&self, id: &str) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        let item = self.inner.state.lock().unwrap().displays.iter()
            .find(|d| d.id.eq_ignore_ascii_case(id)).cloned();
        let Some(item) = item else { return Ok(()) };
        if item.kind != DisplayKind::Temporary { bail!("拒绝移除非临时隐私屏: {id}"); }
        close_live_display(&self.inner.state, &self.inner.config_path, id,
            |d| sudo_remove_display(d.guid).context("关闭临时隐私屏失败 / Could not remove temporary privacy display"),
            confirm_path_removed, || self.notify())?;
        log!("vdisplay: closed temporary privacy display {}", item.id);
        Ok(())
    }

    fn close_if_grace_expired(&self, id: &str, deadline: Instant) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        // Reconnect, another disconnect, or a replacement may have invalidated the
        // watchdog's snapshot while it was pinging/reconciling. Never close by ID alone.
        if self.inner.state.lock().unwrap().displays.iter()
            .any(|d| d.id == id && d.expires_at == Some(deadline))
        {
            log!("vdisplay: grace period expired, removing virtual display {id}");
            self.close_by_id_locked(id)?;
        }
        Ok(())
    }

    pub fn close_by_id(&self, id: &str) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        self.close_by_id_locked(id)
    }

    fn close_by_id_locked(&self, id: &str) -> Result<VirtualDisplayInfo> {
        let mut icons = None;
        let removed = close_live_display(&self.inner.state, &self.inner.config_path, id, |item| {
            icons = crate::desktop_icons::capture();
            sudo_remove_display(item.guid).context("驱动未能关闭虚拟屏 / Driver could not close display")
        }, confirm_path_removed, || self.notify())?;
        crate::desktop_icons::schedule_restore(icons);
        log!("vdisplay: closed slot {} ({}) {}", removed.slot, removed.id, removed.device_name);
        Ok(removed)
    }

    /// Cancels the 2-minute deletion grace timer for all temporary/auto displays owned by `peer_id`.
    pub fn on_peer_connected(&self, peer_id: &str) {
        let mut changed = false;
        {
            let _op = self.inner.op_lock.lock().unwrap();
            let mut st = self.inner.state.lock().unwrap();
            for d in &mut st.displays {
                if let DisplaySource::Remote { peer_id: owner, .. } = &d.source
                    && owner == peer_id
                    && d.expires_at.take().is_some()
                {
                    changed = true;
                }
            }
        }
        if changed {
            log!("vdisplay: cancelled grace timer for reconnected peer {peer_id}");
            self.notify();
        }
    }

    /// Starts the 2-minute deletion grace timer for temporary/auto displays owned by `peer_id`.
    pub fn on_peer_disconnected(&self, peer_id: &str, protected: &[String]) {
        let mut changed = false;
        {
            let _op = self.inner.op_lock.lock().unwrap();
            let deadline = Instant::now() + TEMP_GRACE_DURATION;
            let mut st = self.inner.state.lock().unwrap();
            for d in &mut st.displays {
                if d.kind != DisplayKind::Persistent
                    && let DisplaySource::Remote { peer_id: owner, .. } = &d.source
                    && owner == peer_id && !protected.iter().any(|id| id == &d.id)
                {
                    d.expires_at = Some(deadline);
                    changed = true;
                }
            }
        }
        if changed {
            log!(
                "vdisplay: started {}s grace timer for peer {peer_id}",
                TEMP_GRACE_DURATION.as_secs()
            );
            self.notify();
        }
    }

    /// Deletes all `Auto` displays immediately (called when a physical display attaches).
    pub fn remove_auto_displays(&self) -> usize {
        let ids: Vec<String> = {
            let st = self.inner.state.lock().unwrap();
            st.displays
                .iter()
                .filter(|d| d.kind == DisplayKind::Auto)
                .map(|d| d.id.clone())
                .collect()
        };
        let mut removed = 0usize;
        for id in ids {
            if self.close_by_id(&id).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    /// Closes every active virtual display. When `clear_persistent_config` is true
    /// (e.g. driver uninstall), persisted persistent-display entries are also cleared.
    pub fn close_all(&self, clear_persistent_config: bool) {
        let _op = self.inner.op_lock.lock().unwrap();
        let items = {
            let mut st = self.inner.state.lock().unwrap();
            st.closing.clear();
            let items = std::mem::take(&mut st.displays);
            if clear_persistent_config {
                st.config.displays.clear();
                let _ = st.config.save(&self.inner.config_path);
            }
            items
        };
        for item in &items {
            if let Err(e) = sudo_remove_display(item.guid) {
                log!("vdisplay: close_all remove {} failed: {e:#}", item.id);
            }
        }
        if !items.is_empty() {
            thread::sleep(Duration::from_millis(150));
            self.notify();
        }
    }

    /// Installs the SudoVDA driver and updates `driver_state`.
    pub fn install_driver(&self) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = Some(DriverState::Installing);
        }
        self.notify();
        crate::host::before_display_driver_write();
        let res = vdisplay_driver::install_driver();
        {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = match &res {
                Ok(()) => None,
                Err(e) => Some(DriverState::Failed(format!("{e:#}"))),
            };
            st.driver_probe_cache = Some((Instant::now(), res.is_ok()));
        }
        self.notify();
        res
    }

    /// Closes all virtual displays (clearing persistent entries) and uninstalls SudoVDA.
    pub fn uninstall_driver(&self) -> Result<()> {
        self.close_all(true);
        let _op = self.inner.op_lock.lock().unwrap();
        crate::host::before_display_driver_write();
        let res = vdisplay_driver::uninstall_driver();
        {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = None;
            st.driver_probe_cache = Some((Instant::now(), vdisplay_driver::driver_installed()));
        }
        self.notify();
        res
    }

    /// Stops the watchdog thread and removes displays.
    ///
    /// When `keep_persistent` is true (service helper restart / handoff), only
    /// temporary and auto displays go: the next process would not know them,
    /// so they would never expire. Persistent ones stay for the next process
    /// to claim within SudoVDA's 3 s watchdog without a flicker; on a real
    /// service stop the watchdog removes them after ~3 s. Otherwise all go.
    pub fn shutdown(&self, keep_persistent: bool) {
        self.inner.stop.store(true, Ordering::SeqCst);
        // Taking the lock first means the watchdog is either before its stop
        // check or already waiting, so the wakeup is not lost.
        drop(self.inner.state.lock().unwrap());
        self.inner.wake.notify_all();
        if let Some(h) = self.inner.watchdog.lock().unwrap().take() {
            let _ = h.join();
        }
        if !keep_persistent {
            self.close_all(false);
            return;
        }
        let _op = self.inner.op_lock.lock().unwrap();
        let gone: Vec<VirtualDisplayInfo> = {
            let mut st = self.inner.state.lock().unwrap();
            let (gone, kept) = std::mem::take(&mut st.displays)
                .into_iter()
                .partition(|d| d.kind != DisplayKind::Persistent);
            st.displays = kept;
            gone
        };
        // No waiting for the path to go (`close_by_id`): the next process may
        // not start until this one is done.
        for d in &gone {
            match sudo_remove_display(d.guid) {
                Ok(()) => log!("vdisplay: removed {} slot {} ({}) before handing over", d.kind.as_str(), d.slot, d.id),
                Err(e) => log!("vdisplay: remove {} before handing over failed: {e:#}", d.id),
            }
        }
    }
}

enum PersistentSlot<'a> {
    Free(u8),
    Restored(&'a VirtualDisplayInfo),
}

// Caller holds op_lock until the selected slot has been attached and recorded.
fn persistent_slot<'a>(
    displays: &'a [VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
    restore: Option<u8>,
) -> Result<PersistentSlot<'a>> {
    if let Some(slot) = restore
        && let Some(existing) = displays.iter().find(|d| d.slot == slot)
    {
        if existing.kind == DisplayKind::Persistent && existing.source == DisplaySource::Local {
            return Ok(PersistentSlot::Restored(existing));
        }
        bail!("虚拟屏槽位 {} 已被占用", slot);
    }
    if displays.len() < MAX_VIRTUAL_DISPLAYS
        && let Some(slot) = restore.or_else(|| next_free_persistent_slot(displays, saved))
    {
        return Ok(PersistentSlot::Free(slot));
    }
    bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS)
}

fn next_free_persistent_slot(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    (1..=MAX_VIRTUAL_DISPLAYS as u8).find(|s| {
        !displays.iter().any(|d| d.slot == *s) && !saved.iter().any(|d| d.slot == *s)
    })
}

fn next_free_remote_slot(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    next_free_persistent_slot(displays, saved)
        .or_else(|| (1..=MAX_VIRTUAL_DISPLAYS as u8).find(|s| !displays.iter().any(|d| d.slot == *s)))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ReconcilePlan {
    name_updates: Vec<(String, String)>,
    prune_ephemeral_ids: Vec<String>,
    restore_persistent: Vec<SavedPersistentDisplay>,
}

impl ReconcilePlan {
    fn is_empty(&self) -> bool {
        self.name_updates.is_empty()
            && self.prune_ephemeral_ids.is_empty()
            && self.restore_persistent.is_empty()
    }
}

fn plan_reconcile(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
    active_paths: &[ActivePath],
    closing: &[GUID],
) -> ReconcilePlan {
    let mut plan = ReconcilePlan::default();
    let mut live_slots: Vec<u8> = Vec::new();
    let mut live_persistent_slots: Vec<u8> = Vec::new();

    for d in displays {
        if closing.contains(&d.guid) {
            live_slots.push(d.slot); // Never reattach or prune a close awaiting confirmation.
            continue;
        }
        if let Some(p) = active_paths
            .iter()
            .find(|p| same_luid(p.adapter_luid, d.adapter_luid) && p.target_id == d.target_id)
        {
            live_slots.push(d.slot);
            if d.kind == DisplayKind::Persistent {
                live_persistent_slots.push(d.slot);
            }
            if !d.device_name.eq_ignore_ascii_case(&p.device_name) {
                plan.name_updates.push((d.id.clone(), p.device_name.clone()));
            }
        } else if d.kind == DisplayKind::Persistent {
            if !saved.iter().any(|s| s.slot == d.slot) {
                plan.restore_persistent.push(SavedPersistentDisplay {
                    slot: d.slot,
                    width: d.width,
                    height: d.height,
                    hz: d.hz,
                    dpi_percent: d.dpi_percent,
                });
            }
        } else {
            plan.prune_ephemeral_ids.push(d.id.clone());
        }
    }

    let mut live_count = live_slots.len();
    for s in saved {
        if live_persistent_slots.contains(&s.slot)
            || live_slots.contains(&s.slot)
            || plan.restore_persistent.iter().any(|p| p.slot == s.slot)
        {
            continue;
        }
        if live_count >= MAX_VIRTUAL_DISPLAYS {
            break;
        }
        plan.restore_persistent.push(s.clone());
        live_count += 1;
    }
    plan.restore_persistent.sort_by_key(|d| d.slot);
    plan
}

fn next_free_peer_slot(displays: &[VirtualDisplayInfo], peer_id: &str) -> u8 {
    for idx in 0..MAX_VIRTUAL_DISPLAYS as u8 {
        let used = displays.iter().any(|d| {
            d.peer_slot == idx
                && matches!(&d.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
        });
        if !used {
            return idx;
        }
    }
    0
}

fn upsert_persistent_config(st: &mut State, info: &VirtualDisplayInfo, path: &Path) {
    let entry = SavedPersistentDisplay {
        slot: info.slot,
        width: info.width,
        height: info.height,
        hz: info.hz,
        dpi_percent: info.dpi_percent,
    };
    if let Some(existing) = st.config.displays.iter_mut().find(|d| d.slot == info.slot) {
        *existing = entry;
    } else {
        st.config.displays.push(entry);
    }
    st.config.displays.sort_by_key(|d| d.slot);
    if let Err(e) = st.config.save(path) {
        log!("vdisplay: failed to save {}: {e:#}", path.display());
    }
}

/// Caller holds op_lock; never hold the state mutex across the driver call or notification.
fn close_live_display(
    state: &Mutex<State>, path: &Path, id: &str,
    remove: impl FnOnce(&VirtualDisplayInfo) -> Result<()>,
    confirm: impl FnOnce(&VirtualDisplayInfo) -> Result<()>, notify: impl FnOnce(),
) -> Result<VirtualDisplayInfo> {
    let (item, accepted) = {
        let st = state.lock().unwrap();
        let d = st.displays.iter().find(|d| d.id.eq_ignore_ascii_case(id))
            .with_context(|| format!("虚拟屏不存在: {id}"))?;
        (d.clone(), st.closing.contains(&d.guid))
    };
    if !accepted {
        remove(&item)?;
        state.lock().unwrap().closing.push(item.guid);
    }
    // Do not resurrect an acknowledged removal on restart. The live record is separate:
    // even after a successful driver call, it is retained until CCD proves absence.
    let saved = if item.kind == DisplayKind::Persistent {
        remove_persistent_config(&mut state.lock().unwrap(), item.slot, path)
    } else { Ok(None) };
    confirm(&item)?;
    if let Err(e) = saved {
        // The target is gone, but the stored slot could still trigger reconciliation.
        // Keep its close marker and allow the next click to retry the save.
        notify();
        return Err(e.context("虚拟屏已关闭，但未能保存配置 / Display closed, but saving failed"));
    }
    {
        let mut st = state.lock().unwrap();
        st.displays.retain(|d| d.id != item.id);
        st.closing.retain(|g| *g != item.guid);
    }
    notify();
    Ok(item)
}

fn remove_persistent_config(st: &mut State, slot: u8, path: &Path) -> Result<Option<SavedPersistentDisplay>> {
    let Some(pos) = st.config.displays.iter().position(|d| d.slot == slot) else { return Ok(None) };
    let mut next = st.config.clone();
    let removed = next.displays.remove(pos);
    next.save(path).with_context(|| format!("保存虚拟屏配置失败: {}", path.display()))?;
    st.config = next;
    Ok(Some(removed))
}

struct AttachedDisplay {
    device_name: String,
    adapter_luid: LUID,
    target_id: u32,
    width: u16,
    height: u16,
    hz: u16,
    dpi_percent: u16,
}

fn attach_sudo_display(
    w: u16,
    h: u16,
    hz: u16,
    dpi_percent: u16,
    guid: GUID,
    allow_explicit_attach: bool,
) -> Result<AttachedDisplay> {
    // In service mode (SYSTEM), attach this thread to the active input desktop
    // (Default or Winlogon) so SetDisplayConfig / ChangeDisplaySettingsExW succeed
    // even on the login or lock screen.
    let _ = crate::desktop::follow();
    let before = snapshot_active_displays();
    let icon_snap = (!before.is_empty()).then(crate::desktop_icons::capture).flatten();
    crate::host::before_display_driver_write();
    let out = sudo_add_display(w as u32, h as u32, hz as u32, guid)?;

    let abort_attach = |e: anyhow::Error| {
        if let Err(cleanup) = sudo_remove_display(guid) {
            log!("vdisplay: remove after failed attach: {cleanup:#}");
        }
        crate::desktop_icons::schedule_restore(icon_snap.clone());
        e
    };
    let path = match wait_for_target_path(out.adapter_luid, out.target_id, Duration::from_millis(1200)) {
        Some(p) => p,
        None => {
            // Windows CCD may remember this SudoVDA target as inactive (e.g. after
            // privacy screen restored physical-only topology, DP HPD, or user chose
            // "Disconnect this display"). Prefer explicit target activation via
            // QDC_ALL_PATHS so we bypass stale Extend database entries and avoid
            // waking unrelated disabled physical panels.
            let _ = sudo_ping();
            let activated = activate_inactive_target(out.adapter_luid, out.target_id);
            let _ = sudo_ping();
            let maybe = if activated {
                wait_for_target_path(out.adapter_luid, out.target_id, Duration::from_millis(1500))
            } else {
                None
            };
            match maybe {
                Some(p) => p,
                None => {
                    log!(
                        "vdisplay: target {} did not appear active; falling back to Extend topology",
                        out.target_id
                    );
                    unsafe {
                        let rc = SetDisplayConfig(None, None, SDC_TOPOLOGY_EXTEND | SDC_APPLY);
                        if rc != ERROR_SUCCESS.0 as i32 {
                            log!("vdisplay: SetDisplayConfig(SDC_TOPOLOGY_EXTEND) returned {rc}");
                        }
                    }
                    let _ = sudo_ping();
                    match wait_for_target_path(out.adapter_luid, out.target_id, Duration::from_secs(3)) {
                        Some(p) => p,
                        None => {
                            // Remove it, or the driver keeps an orphan display nobody tracks.
                            let _ = sudo_remove_display(guid);
                            let _ = turn_off_woken(&before, out.adapter_luid, out.target_id);
                            crate::desktop_icons::schedule_restore(icon_snap);
                            bail!("SudoVDA 虚拟屏未在系统显示路径中出现");
                        }
                    }
                }
            }
        }
    };
    // SudoVDA drops every display when no IOCTL comes for ~3 s, and the
    // watchdog only pings once this display is listed: ping along the way.
    let _ = sudo_ping();

    // Laptops often default a newly attached display to Clone mode: either same-adapter
    // (sharing DISPLAY1's GdiDeviceName) or cross-adapter (separate DISPLAYx with
    // DISPLAYCONFIG_TOPOLOGY_CLONE and unattached GDI state).
    let need_extend = independent_target_path(out.adapter_luid, out.target_id).is_none()
        || current_topology_is_clone()
        || query_display_mode(&path.device_name).is_none();
    if need_extend {
        log!(
            "vdisplay: target {} on {} arrived cloned/unattached, switching to Extend topology",
            path.target_id,
            path.device_name
        );
        let rc = unsafe { SetDisplayConfig(None, None, SDC_TOPOLOGY_EXTEND | SDC_APPLY) };
        if rc != ERROR_SUCCESS.0 as i32 {
            log!("vdisplay: SetDisplayConfig(SDC_TOPOLOGY_EXTEND) returned {rc}");
        }
        let independent = wait_for_extended_path(out.adapter_luid, out.target_id, Duration::from_secs(3)).is_some();
        if retry_unconfirmed_extend(rc, independent) && allow_explicit_attach {
            log!("vdisplay: Extend returned {rc}, target {} still not independently attached; checking for a free source", out.target_id);
            match retry_clone_on_free_source(&before, &out) {
                Ok(()) => { let _ = wait_for_extended_path(out.adapter_luid, out.target_id, Duration::from_secs(1)); }
                Err(e) => log!("vdisplay: target {}: no independent retry after Windows {rc}: {e:#}", out.target_id),
            }
        }
        let _ = sudo_ping();
    }
    if turn_off_woken(&before, out.adapter_luid, out.target_id) {
        let _ = sudo_ping();
    }
    // Extend or hot-plug can recycle the old GDI name. Never stage a mode on
    // a shared source or a name from before the topology transition.
    let path = independent_target_path(out.adapter_luid, out.target_id)
        .ok_or_else(|| abort_attach(anyhow!("未找到目标虚拟屏的独立显示路径，已取消设置模式")))?;

    // Reconcile display layout and requested virtual display mode in one atomic
    // commit: preserve the pre-attach primary monitor and physical coordinates,
    // prevent the virtual display from stealing (0, 0) or shifting the virtual
    // desktop origin into negative space, and apply requested resolution/Hz.
    let before_rects: Vec<(TargetKey, RECT)> = before
        .iter()
        .filter_map(|b| b.mode.map(|m| (TargetKey::from_path(&b.path), m.rect)))
        .collect();
    let vdisp_key = TargetKey::from_parts(out.adapter_luid, out.target_id);
    let current_others = collect_other_displays(&before_rects, vdisp_key, &path.device_name);
    let mode = query_display_mode(&path.device_name);
    let plan = plan_display_layout(
        &before_rects,
        &current_others,
        mode,
        w as u32,
        h as u32,
        hz as u32,
    );
    if !plan.is_empty() {
        if !plan.other_moves.is_empty() {
            let moved: Vec<String> = plan
                .other_moves
                .iter()
                .map(|m| {
                    format!(
                        "{}->({},{}){}",
                        m.device_name,
                        m.x,
                        m.y,
                        if m.set_primary { " [primary]" } else { "" }
                    )
                })
                .collect();
            log!("vdisplay: restoring pre-attach display layout: {}", moved.join(", "));
        }
        apply_layout_plan(&path.device_name, w as u32, h as u32, hz as u32, &plan)
            .map_err(&abort_attach)?;
        thread::sleep(Duration::from_millis(120));
        let _ = sudo_ping();
    }

    let settled = independent_target_path(out.adapter_luid, out.target_id)
        .ok_or_else(|| abort_attach(anyhow!("SudoVDA 虚拟屏未能保持独立扩展显示")))?;
    if dpi_percent > 0 {
        let snapped = snap_dpi(dpi_percent);
        match apply_monitor_dpi(settled.source_adapter_luid, settled.source_id, snapped) {
            DpiApply::Applied => {
                thread::sleep(Duration::from_millis(50));
            }
            DpiApply::Unchanged => {}
            DpiApply::Failed => {
                log!(
                    "vdisplay: set_monitor_dpi({snapped}%) returned false on {}",
                    settled.device_name
                );
            }
        }
    }
    // Keep unknown DPI as 0, not the requested value (Windows may clamp it).
    let applied_dpi = query_monitor_dpi(settled.source_adapter_luid, settled.source_id).unwrap_or(0);
    let mode = require_attached_mode(query_display_mode(&settled.device_name), w, h, hz)
        .map_err(&abort_attach)?;

    crate::desktop_icons::schedule_restore(icon_snap);

    Ok(AttachedDisplay {
        device_name: settled.device_name,
        adapter_luid: out.adapter_luid,
        target_id: out.target_id,
        width: mode.width as u16,
        height: mode.height as u16,
        // Use the same measured-rate convention as the monitor list (e.g. 59 -> 60).
        hz: crate::monitors::normalize_refresh_hz(mode.hz),
        dpi_percent: applied_dpi,
    })
}

pub(crate) fn sudo_ping() -> Result<()> {
    let dev = vdisplay_driver::open_sudovda_device()?;
    let mut returned: u32 = 0;
    unsafe {
        DeviceIoControl(dev.0, IOCTL_SUDO_PING, None, 0, None, 0, Some(&mut returned), None)
            .context("SudoVDA IOCTL_DRIVER_PING")?;
    }
    Ok(())
}

fn sudo_add_display(w: u32, h: u32, hz: u32, guid: GUID) -> Result<SudoAddOut> {
    let dev = vdisplay_driver::open_sudovda_device()?;
    let mut name = [0u8; 14];
    name[..EDID_NAME.len()].copy_from_slice(EDID_NAME);
    let serial = serial_from_guid(&guid);
    let params = SudoAddParams {
        width: w,
        height: h,
        refresh_rate: hz * 1000, // SudoVDA expects millihertz
        monitor_guid: guid,
        device_name: name,
        serial_number: serial,
    };
    let mut out = SudoAddOut::default();
    let mut returned: u32 = 0;
    unsafe {
        DeviceIoControl(
            dev.0,
            IOCTL_SUDO_ADD,
            Some(&params as *const _ as *const c_void),
            size_of::<SudoAddParams>() as u32,
            Some(&mut out as *mut _ as *mut c_void),
            size_of::<SudoAddOut>() as u32,
            Some(&mut returned),
            None,
        )
        .context("SudoVDA IOCTL_ADD_VIRTUAL_DISPLAY")?;
    }
    Ok(out)
}

fn sudo_remove_display(guid: GUID) -> Result<()> {
    crate::host::before_display_driver_write();
    let dev = vdisplay_driver::open_sudovda_device()?;
    let params = SudoRemoveParams { monitor_guid: guid };
    let mut returned: u32 = 0;
    unsafe {
        DeviceIoControl(
            dev.0,
            IOCTL_SUDO_REMOVE,
            Some(&params as *const _ as *const c_void),
            size_of::<SudoRemoveParams>() as u32,
            None,
            0,
            Some(&mut returned),
            None,
        )
        .context("SudoVDA IOCTL_REMOVE_VIRTUAL_DISPLAY")?;
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct ActivePath {
    device_name: String,
    source_adapter_luid: LUID,
    adapter_luid: LUID,
    source_id: u32,
    target_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TargetKey {
    pub(crate) luid_low: u32,
    pub(crate) luid_high: i32,
    pub(crate) target_id: u32,
}

impl TargetKey {
    fn from_parts(luid: LUID, target_id: u32) -> Self {
        Self {
            luid_low: luid.LowPart,
            luid_high: luid.HighPart,
            target_id,
        }
    }

    fn from_path(p: &ActivePath) -> Self {
        Self::from_parts(p.adapter_luid, p.target_id)
    }
}

#[derive(Clone, Debug)]
struct BeforeDisplay {
    path: ActivePath,
    mode: Option<DisplayModeInfo>,
}

fn same_luid(a: LUID, b: LUID) -> bool {
    a.LowPart == b.LowPart && a.HighPart == b.HighPart
}

fn snapshot_active_displays() -> Vec<BeforeDisplay> {
    list_active_paths()
        .into_iter()
        .map(|path| {
            let mode = query_display_mode(&path.device_name);
            BeforeDisplay { path, mode }
        })
        .collect()
}

fn query_display_config_raw(
    flags: windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    unsafe {
        for _ in 0..4 {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            let rc = GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count);
            if rc != ERROR_SUCCESS {
                bail!("GetDisplayConfigBufferSizes failed: {rc:?}");
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let rc = QueryDisplayConfig(
                flags,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            );
            if rc == ERROR_SUCCESS {
                paths.truncate(path_count as usize);
                modes.truncate(mode_count as usize);
                return Ok((paths, modes));
            }
            if rc != ERROR_INSUFFICIENT_BUFFER {
                bail!("QueryDisplayConfig failed: {rc:?}");
            }
        }
        bail!("QueryDisplayConfig failed: ERROR_INSUFFICIENT_BUFFER after retries")
    }
}

// Success means Windows accepted the request, not that the target actually extended.
fn retry_unconfirmed_extend(rc: i32, independent: bool) -> bool {
    !independent && (rc == ERROR_SUCCESS.0 as i32 || rc == windows::Win32::Foundation::ERROR_GEN_FAILURE.0 as i32)
}

// QDC_ALL_PATHS is expensive; only consult it after the ordinary Extend didn't attach the target.
// Indexes belong to this one snapshot. All existing outputs keep their modes and priority;
// Windows may choose a mode only for the new target, never rewrite an existing mode.
fn free_source_plan(
    all: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO], before: &[BeforeDisplay],
    out: &SudoAddOut,
) -> Result<Vec<DISPLAYCONFIG_PATH_INFO>> {
    use windows::Win32::{Devices::Display::DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
        Graphics::Gdi::DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE};
    let target = |p: &DISPLAYCONFIG_PATH_INFO| same_luid(p.targetInfo.adapterId, out.adapter_luid)
        && p.targetInfo.id == out.target_id;
    let active = |p: &DISPLAYCONFIG_PATH_INFO| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0;
    let mut keep: Vec<_> = all.iter().copied().filter(|p| active(p) && !target(p)).collect();
    if before.is_empty() || keep.len() != before.len() || all.iter().filter(|p| active(p) && target(p)).count() != 1 {
        bail!("active target set changed");
    }
    for old in before {
        let p = keep.iter().find(|p| TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id)
            == TargetKey::from_path(&old.path)).context("previous output missing")?;
        if !p.targetInfo.targetAvailable.as_bool() || p.sourceInfo.id != old.path.source_id
            || !same_luid(p.sourceInfo.adapterId, old.path.source_adapter_luid) {
            bail!("previous output moved to another source");
        }
        let mode_index = |idx: u32| if p.flags & DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE != 0 {
            (idx >> 16) as usize
        } else { idx as usize };
        let (si, ti) = unsafe { (mode_index(p.sourceInfo.Anonymous.modeInfoIdx), mode_index(p.targetInfo.Anonymous.modeInfoIdx)) };
        let src = modes.get(si).filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            && m.id == p.sourceInfo.id && same_luid(m.adapterId, p.sourceInfo.adapterId))
            .context("active source mode unavailable")?;
        let tgt = modes.get(ti).filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
            && m.id == p.targetInfo.id && same_luid(m.adapterId, p.targetInfo.adapterId))
            .context("active target mode unavailable")?;
        let baseline = old.mode.context("previous desktop mode unavailable")?;
        let sm = unsafe { src.Anonymous.sourceMode };
        let hz = unsafe { tgt.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq };
        let hz = hz.Numerator.checked_div(hz.Denominator).unwrap_or(0);
        if (sm.width, sm.height, sm.position.x, sm.position.y) !=
            (baseline.width, baseline.height, baseline.rect.left, baseline.rect.top)
            || !refresh_matches(hz, u32::from(crate::monitors::normalize_refresh_hz(baseline.hz))) {
            bail!("previous desktop mode changed");
        }
    }
    let mut spare = all.iter().copied().find(|p| target(p) && !active(p) && p.targetInfo.targetAvailable.as_bool()
        && same_luid(p.sourceInfo.adapterId, out.adapter_luid)
        && !all.iter().any(|a| active(a) && same_luid(a.sourceInfo.adapterId, p.sourceInfo.adapterId)
            && a.sourceInfo.id == p.sourceInfo.id)).context("Windows offered no unused source for this target")?;
    spare.flags |= DISPLAYCONFIG_PATH_ACTIVE;
    spare.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    spare.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    keep.push(spare);
    Ok(keep)
}

fn retry_clone_on_free_source(before: &[BeforeDisplay], out: &SudoAddOut) -> Result<()> {
    use windows::Win32::{Devices::Display::{QDC_VIRTUAL_REFRESH_RATE_AWARE, SDC_VALIDATE,
        SDC_VIRTUAL_MODE_AWARE, SDC_VIRTUAL_REFRESH_RATE_AWARE}, Foundation::ERROR_INVALID_PARAMETER};
    let mut query = QDC_ALL_PATHS | QDC_VIRTUAL_MODE_AWARE;
    let mut flags = SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_VIRTUAL_MODE_AWARE;
    // Keep dynamic refresh mode on Windows 11; Windows 10 doesn't recognize this flag.
    let (mut n, mut m) = (0, 0);
    let version = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE
        | QDC_VIRTUAL_REFRESH_RATE_AWARE, &mut n, &mut m) };
    if version == ERROR_SUCCESS {
        query |= QDC_VIRTUAL_REFRESH_RATE_AWARE;
        flags |= SDC_VIRTUAL_REFRESH_RATE_AWARE;
    } else if version != ERROR_INVALID_PARAMETER {
        bail!("could not read active display capabilities: {version:?}");
    }
    let (all, modes) = query_display_config_raw(query)?;
    let plan = free_source_plan(&all, &modes, before, out)?;
    let _ = sudo_ping();
    for (step, action) in [("validate", SDC_VALIDATE), ("apply", SDC_APPLY)] {
        let rc = unsafe { SetDisplayConfig(Some(&plan), Some(&modes), flags | action) };
        if rc != ERROR_SUCCESS.0 as i32 { bail!("temporary independent path {step} returned Windows {rc}"); }
    }
    log!("vdisplay: explicitly attached target {} on free source {}", out.target_id, plan.last().unwrap().sourceInfo.id);
    Ok(())
}

fn activate_inactive_target(adapter_luid: LUID, target_id: u32) -> bool {
    let Ok((all_paths, modes)) = query_display_config_raw(QDC_ALL_PATHS) else {
        return false;
    };
    let mut active_paths: Vec<DISPLAYCONFIG_PATH_INFO> = all_paths
        .iter()
        .copied()
        .filter(|p| (p.flags & DISPLAYCONFIG_PATH_ACTIVE) != 0)
        .collect();
    if active_paths
        .iter()
        .any(|p| same_luid(p.targetInfo.adapterId, adapter_luid) && p.targetInfo.id == target_id)
    {
        return true;
    }
    let candidate = all_paths.iter().copied().find(|p| {
        (p.flags & DISPLAYCONFIG_PATH_ACTIVE) == 0
            && p.targetInfo.targetAvailable.as_bool()
            && same_luid(p.targetInfo.adapterId, adapter_luid)
            && p.targetInfo.id == target_id
            && !active_paths.iter().any(|a| {
                same_luid(a.sourceInfo.adapterId, p.sourceInfo.adapterId)
                    && a.sourceInfo.id == p.sourceInfo.id
            })
    });
    let Some(mut chosen) = candidate else {
        return false;
    };
    chosen.flags |= DISPLAYCONFIG_PATH_ACTIVE;
    chosen.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    chosen.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    active_paths.push(chosen);
    let mode_arg = (!modes.is_empty()).then_some(modes.as_slice());
    let rc = unsafe {
        SetDisplayConfig(
            Some(&active_paths),
            mode_arg,
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
        )
    };
    if rc == ERROR_SUCCESS.0 as i32 {
        log!(
            "vdisplay: explicitly activated inactive CCD target {} on source {}",
            target_id,
            chosen.sourceInfo.id
        );
        return true;
    }
    log!(
        "vdisplay: explicit CCD activation for target {} returned {rc}",
        target_id
    );
    false
}

fn list_active_paths_result() -> Result<Vec<ActivePath>> {
    let (paths, _) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)?;
    unsafe {
        let mut out = Vec::with_capacity(paths.len());
        for p in &paths {
            let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut src_name.header) != ERROR_SUCCESS.0 as i32 {
                continue;
            }
            let len = src_name
                .viewGdiDeviceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(src_name.viewGdiDeviceName.len());
            let device_name = String::from_utf16_lossy(&src_name.viewGdiDeviceName[..len]);
            out.push(ActivePath {
                device_name,
                source_adapter_luid: p.sourceInfo.adapterId,
                adapter_luid: p.targetInfo.adapterId,
                source_id: p.sourceInfo.id,
                target_id: p.targetInfo.id,
            });
        }
        Ok(out)
    }
}

fn list_active_paths() -> Vec<ActivePath> {
    list_active_paths_result().unwrap_or_default()
}

/// Turns off the screens that came on with the new display (`keep_*`) but were
/// off `before`: Windows gives a new monitor combination its default "extend
/// all", which also lights up screens the user turned off (ROG's own panel).
/// Preserves the pre-attach primary monitor and physical screen positions in the
/// same `SetDisplayConfig` call and saves the clean layout to Windows' database.
fn turn_off_woken(before: &[BeforeDisplay], keep_luid: LUID, keep_target: u32) -> bool {
    let find_before = |luid: LUID, id: u32| {
        before
            .iter()
            .find(|b| same_luid(b.path.adapter_luid, luid) && b.path.target_id == id)
    };
    let was_on = |luid: LUID, id: u32| find_before(luid, id).is_some();
    let woken = |luid: LUID, id: u32| {
        !(same_luid(luid, keep_luid) && id == keep_target) && !was_on(luid, id)
    };
    unsafe {
        let flags = QDC_ONLY_ACTIVE_PATHS;
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        if GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) != ERROR_SUCCESS {
            return false;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            flags,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        // None of the screens from before is on (or there was none): the
        // screens changed some other way, leave them.
        if !paths.iter().any(|p| was_on(p.targetInfo.adapterId, p.targetInfo.id)) {
            return false;
        }
        let names: Vec<String> = list_active_paths()
            .into_iter()
            .filter(|a| woken(a.adapter_luid, a.target_id))
            .map(|a| a.device_name)
            .collect();
        let mut count = 0;
        for p in &mut paths {
            if woken(p.targetInfo.adapterId, p.targetInfo.id) {
                p.flags &= !DISPLAYCONFIG_PATH_ACTIVE;
                p.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                count += 1;
            }
        }
        if count == 0 {
            return false;
        }

        // Restore pre-attach source positions (especially primary at (0, 0))
        // and place the new virtual display flush on the right edge so Windows
        // does not arbitrarily promote a woken or virtual display to primary.
        let orig_modes = modes.clone();
        let mut restored_positions = false;
        let mut planned_sources: Vec<(usize, RECT)> = Vec::new();
        let mut keep_src_idx: Option<usize> = None;
        for p in &paths {
            if (p.flags & DISPLAYCONFIG_PATH_ACTIVE) == 0 {
                continue;
            }
            let src_idx = p.sourceInfo.Anonymous.modeInfoIdx as usize;
            if src_idx >= modes.len() || modes[src_idx].infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                continue;
            }
            if same_luid(p.targetInfo.adapterId, keep_luid) && p.targetInfo.id == keep_target {
                keep_src_idx = Some(src_idx);
                continue;
            }
            if planned_sources.iter().any(|(idx, _)| *idx == src_idx) {
                continue;
            }
            let sm = modes[src_idx].Anonymous.sourceMode;
            let pos = find_before(p.targetInfo.adapterId, p.targetInfo.id)
                .and_then(|b| b.mode)
                .map(|m| POINTL { x: m.rect.left, y: m.rect.top })
                .unwrap_or(sm.position);
            planned_sources.push((
                src_idx,
                RECT {
                    left: pos.x,
                    top: pos.y,
                    right: pos.x + sm.width as i32,
                    bottom: pos.y + sm.height as i32,
                },
            ));
        }
        let has_primary = planned_sources
            .iter()
            .filter(|(_, r)| r.left == 0 && r.top == 0)
            .count()
            == 1;
        let no_overlaps = !planned_sources.iter().enumerate().any(|(i, (_, a))| {
            planned_sources[i + 1..].iter().any(|(_, b)| rects_overlap(*a, *b))
        });
        if has_primary && no_overlaps {
            for (src_idx, r) in &planned_sources {
                modes[*src_idx].Anonymous.sourceMode.position = POINTL { x: r.left, y: r.top };
            }
            if let Some(kidx) = keep_src_idx
                && !planned_sources.iter().any(|(idx, _)| *idx == kidx)
            {
                let max_right = planned_sources.iter().map(|(_, r)| r.right).max().unwrap_or(0);
                modes[kidx].Anonymous.sourceMode.position = POINTL { x: max_right, y: 0 };
            }
            restored_positions = true;
        }

        let mut rc = SetDisplayConfig(
            Some(&paths),
            Some(&modes),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE,
        );
        if rc != ERROR_SUCCESS.0 as i32 && restored_positions {
            log!(
                "vdisplay: position-preserving turn_off_woken returned {rc}; retrying with default positions"
            );
            rc = SetDisplayConfig(
                Some(&paths),
                Some(&orig_modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE,
            );
        }
        if rc == ERROR_SUCCESS.0 as i32 {
            log!("vdisplay: turned {} back off ({count} screen(s) Windows switched on with the new display)", names.join(", "));
        } else {
            log!("vdisplay: turning {} back off failed: SetDisplayConfig returned {rc}", names.join(", "));
        }
        true
    }
}

fn find_target_path(adapter_luid: LUID, target_id: u32) -> Option<ActivePath> {
    list_active_paths()
        .into_iter()
        .find(|p| same_luid(p.adapter_luid, adapter_luid) && p.target_id == target_id)
}

fn current_topology_is_clone() -> bool {
    unsafe {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        if GetDisplayConfigBufferSizes(QDC_DATABASE_CURRENT, &mut path_count, &mut mode_count)
            != ERROR_SUCCESS
        {
            return false;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let mut topo = DISPLAYCONFIG_TOPOLOGY_ID::default();
        if QueryDisplayConfig(
            QDC_DATABASE_CURRENT,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            Some(&mut topo),
        ) != ERROR_SUCCESS
        {
            return false;
        }
        topo == DISPLAYCONFIG_TOPOLOGY_CLONE
    }
}

fn independent_target_path(adapter_luid: LUID, target_id: u32) -> Option<ActivePath> {
    let paths = list_active_paths_result().ok()?;
    independent_path(&paths, TargetKey::from_parts(adapter_luid, target_id)).cloned()
}

fn independent_path(paths: &[ActivePath], key: TargetKey) -> Option<&ActivePath> {
    let p = paths.iter().find(|p| TargetKey::from_path(p) == key)?;
    let shared = paths.iter().any(|o| TargetKey::from_path(o) != key &&
        ((same_luid(o.source_adapter_luid, p.source_adapter_luid) && o.source_id == p.source_id)
            || o.device_name.eq_ignore_ascii_case(&p.device_name)));
    (!shared).then_some(p)
}

fn wait_for_target_path(
    adapter_luid: LUID,
    target_id: u32,
    timeout: Duration,
) -> Option<ActivePath> {
    let deadline = Instant::now() + timeout;
    let mut last_ping = Instant::now();
    while Instant::now() < deadline {
        if let Some(p) = find_target_path(adapter_luid, target_id) {
            return Some(p);
        }
        if last_ping.elapsed() >= Duration::from_millis(500) {
            let _ = sudo_ping();
            last_ping = Instant::now();
        }
        thread::sleep(Duration::from_millis(50));
    }
    find_target_path(adapter_luid, target_id)
}

fn wait_for_extended_path(
    adapter_luid: LUID,
    target_id: u32,
    timeout: Duration,
) -> Option<ActivePath> {
    let deadline = Instant::now() + timeout;
    let mut last_ping = Instant::now();
    while Instant::now() < deadline {
        if let Some(p) = independent_target_path(adapter_luid, target_id)
            && query_display_mode(&p.device_name).is_some()
        {
            return Some(p);
        }
        if last_ping.elapsed() >= Duration::from_millis(500) {
            let _ = sudo_ping();
            last_ping = Instant::now();
        }
        thread::sleep(Duration::from_millis(50));
    }
    independent_target_path(adapter_luid, target_id).filter(|p| query_display_mode(&p.device_name).is_some())
}

fn confirm_path_removed(item: &VirtualDisplayInfo) -> Result<()> {
    wait_path_removed(Duration::from_millis(1500), || {
        let (paths, _) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)?;
        Ok(raw_target_present(&paths, item.adapter_luid, item.target_id))
    })
}

fn raw_target_present(paths: &[DISPLAYCONFIG_PATH_INFO], luid: LUID, id: u32) -> bool {
    paths.iter().any(|p| p.targetInfo.id == id && same_luid(p.targetInfo.adapterId, luid))
}

fn wait_path_removed(timeout: Duration, mut present: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let observed = present();
        if matches!(observed, Ok(false)) { return Ok(()) }
        if Instant::now() >= deadline {
            observed.context("无法确认虚拟屏是否关闭 / Could not query the active display topology")?;
            bail!("Windows 仍显示此虚拟屏处于活动状态 / Display is still active");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DisplayModeInfo {
    pub(crate) rect: RECT,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) hz: u32,
}

fn refresh_matches(observed: u32, wanted: u32) -> bool {
    observed > 1 && (observed == wanted || u32::from(crate::monitors::normalize_refresh_hz(observed)) == wanted)
}

fn require_attached_mode(actual: Option<DisplayModeInfo>, w: u16, h: u16, hz: u16) -> Result<DisplayModeInfo> {
    let m = actual.ok_or_else(|| anyhow!("无法读取虚拟屏的实际模式（请求 {w}×{h}@{hz} Hz）"))?;
    if m.width != u32::from(w) || m.height != u32::from(h) || !refresh_matches(m.hz, u32::from(hz)) {
        bail!("虚拟屏模式未生效：请求 {w}×{h}@{hz} Hz，Windows 实际为 {}×{}@{} Hz", m.width, m.height, m.hz);
    }
    Ok(m)
}

pub(crate) fn active_mode_matches(name: &str, spec: crate::proto::VdisplaySpec) -> bool {
    require_attached_mode(query_display_mode(name), spec.width, spec.height, spec.hz).is_ok()
}

fn rects_overlap(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn query_display_mode(device_name: &str) -> Option<DisplayModeInfo> {
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let wide = HSTRING::from(device_name);
    let ok = unsafe { EnumDisplaySettingsW(&wide, ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool();
    if !ok || dm.dmPelsWidth == 0 || dm.dmPelsHeight == 0 {
        return None;
    }
    let pos = unsafe { dm.Anonymous1.Anonymous2.dmPosition };
    Some(DisplayModeInfo {
        rect: RECT {
            left: pos.x,
            top: pos.y,
            right: pos.x + dm.dmPelsWidth as i32,
            bottom: pos.y + dm.dmPelsHeight as i32,
        },
        width: dm.dmPelsWidth,
        height: dm.dmPelsHeight,
        hz: dm.dmDisplayFrequency,
    })
}

/// Collects currently attached non-virtual-target displays, deduplicated by GDI
/// device name (preferring targets that were active before attach).
fn collect_other_displays(
    before: &[(TargetKey, RECT)],
    exclude_key: TargetKey,
    exclude_name: &str,
) -> Vec<(TargetKey, String, RECT)> {
    let mut others: Vec<(TargetKey, String, RECT)> = Vec::new();
    for p in list_active_paths() {
        let key = TargetKey::from_path(&p);
        if key == exclude_key || p.device_name.eq_ignore_ascii_case(exclude_name) {
            continue;
        }
        let Some(m) = query_display_mode(&p.device_name) else {
            continue;
        };
        if let Some(existing) = others
            .iter_mut()
            .find(|(_, name, _)| name.eq_ignore_ascii_case(&p.device_name))
        {
            let existing_known = before.iter().any(|(bk, _)| *bk == existing.0);
            let cur_known = before.iter().any(|(bk, _)| *bk == key);
            if !existing_known && cur_known {
                *existing = (key, p.device_name, m.rect);
            }
            continue;
        }
        others.push((key, p.device_name, m.rect));
    }
    others
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DisplayMove {
    pub(crate) device_name: String,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) set_primary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VirtualDisplayChange {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) set_primary: bool,
    pub(crate) apply_mode: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LayoutPlan {
    pub(crate) other_moves: Vec<DisplayMove>,
    pub(crate) vdisp_change: Option<VirtualDisplayChange>,
}

impl LayoutPlan {
    pub(crate) fn is_empty(&self) -> bool {
        self.other_moves.is_empty() && self.vdisp_change.is_none()
    }
}

/// Computes the minimal atomic display layout adjustment needed after attaching
/// a virtual display:
/// - Restores pre-attach physical display coordinates and primary `(0, 0)` if
///   Windows topology/clone switching moved them (and the restored layout is
///   still non-overlapping with a unique primary).
/// - Moves the virtual display flush to the rightmost edge when it would
///   overlap another display, steal `(0, 0)` from existing displays, shift the
///   virtual desktop origin further negative, or become disconnected after
///   restoring pre-attach physical displays.
/// - Preserves valid positive/remembered placements when no mode change or
///   reposition is needed.
pub(crate) fn plan_display_layout(
    before: &[(TargetKey, RECT)],
    current_others: &[(TargetKey, String, RECT)],
    vdisp_mode: Option<DisplayModeInfo>,
    wanted_w: u32,
    wanted_h: u32,
    wanted_hz: u32,
) -> LayoutPlan {
    let before_primary_present = before.iter().any(|(bk, br)| {
        br.left == 0
            && br.top == 0
            && current_others.iter().any(|(ck, _, _)| ck == bk)
    });

    let mut planned_others: Vec<(String, RECT, RECT)> = current_others
        .iter()
        .map(|(k, name, cur)| {
            let target = if before_primary_present
                && let Some((_, br)) = before.iter().find(|(bk, _)| bk == k)
            {
                let cur_w = cur.right - cur.left;
                let cur_h = cur.bottom - cur.top;
                RECT {
                    left: br.left,
                    top: br.top,
                    right: br.left + cur_w,
                    bottom: br.top + cur_h,
                }
            } else {
                *cur
            };
            (name.clone(), *cur, target)
        })
        .collect();

    if before_primary_present {
        let primary_count = planned_others
            .iter()
            .filter(|(_, _, t)| t.left == 0 && t.top == 0)
            .count();
        let has_overlap = planned_others.iter().enumerate().any(|(i, (_, _, a))| {
            planned_others[i + 1..].iter().any(|(_, _, b)| rects_overlap(*a, *b))
        });
        if primary_count != 1 || has_overlap {
            for (_, cur, target) in &mut planned_others {
                *target = *cur;
            }
        }
    }

    let other_moves: Vec<DisplayMove> = planned_others
        .iter()
        .filter(|(_, cur, target)| cur.left != target.left || cur.top != target.top)
        .map(|(name, _, target)| DisplayMove {
            device_name: name.clone(),
            x: target.left,
            y: target.top,
            set_primary: target.left == 0 && target.top == 0,
        })
        .collect();

    let mode_mismatch = vdisp_mode.is_none_or(|m| {
        m.width != wanted_w || m.height != wanted_h || !refresh_matches(m.hz, wanted_hz)
    });

    let vdisp_change = if planned_others.is_empty() {
        let needs_reposition = vdisp_mode.is_none_or(|m| m.rect.left != 0 || m.rect.top != 0);
        if mode_mismatch || needs_reposition {
            Some(VirtualDisplayChange {
                x: 0,
                y: 0,
                set_primary: needs_reposition,
                apply_mode: mode_mismatch,
            })
        } else {
            None
        }
    } else {
        let min_left = planned_others.iter().map(|(_, _, t)| t.left).min().unwrap_or(0);
        let min_top = planned_others.iter().map(|(_, _, t)| t.top).min().unwrap_or(0);
        let max_right = planned_others.iter().map(|(_, _, t)| t.right).max().unwrap_or(0);
        let candidate_rect = vdisp_mode.map(|m| RECT {
            left: m.rect.left,
            top: m.rect.top,
            right: m.rect.left + wanted_w as i32,
            bottom: m.rect.top + wanted_h as i32,
        });
        let needs_reposition = match candidate_rect {
            None => true,
            Some(r) => {
                !other_moves.is_empty()
                    || (r.left == 0 && r.top == 0)
                    || r.left < min_left
                    || r.top < min_top
                    || planned_others.iter().any(|(_, _, t)| rects_overlap(r, *t))
            }
        };
        if mode_mismatch || needs_reposition {
            let (x, y) = if needs_reposition {
                (max_right, 0)
            } else {
                let m = vdisp_mode.unwrap();
                (m.rect.left, m.rect.top)
            };
            Some(VirtualDisplayChange {
                x,
                y,
                set_primary: false,
                apply_mode: mode_mismatch,
            })
        } else {
            None
        }
    };

    LayoutPlan {
        other_moves,
        vdisp_change,
    }
}

fn stage_and_commit_layout(
    vdisp_name: &str,
    w: u32,
    h: u32,
    hz: u32,
    plan: &LayoutPlan,
    include_hz: bool,
) -> std::result::Result<(), String> {
    for mv in &plan.other_moves {
        let wide = HSTRING::from(mv.device_name.as_str());
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if !unsafe { EnumDisplaySettingsW(&wide, ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() {
            return Err(format!("EnumDisplaySettingsW({}) failed", mv.device_name));
        }
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        dm.dmFields = DM_POSITION;
        dm.Anonymous1.Anonymous2.dmPosition = POINTL { x: mv.x, y: mv.y };
        let mut flags = CDS_UPDATEREGISTRY | CDS_NORESET;
        if mv.set_primary {
            flags |= CDS_SET_PRIMARY;
        }
        let r = unsafe { ChangeDisplaySettingsExW(&wide, Some(&dm), None, flags, None) };
        if r != DISP_CHANGE_SUCCESSFUL {
            return Err(format!("stage {} at ({}, {}) failed: {r:?}", mv.device_name, mv.x, mv.y));
        }
    }

    if let Some(vc) = &plan.vdisp_change {
        let wide = HSTRING::from(vdisp_name);
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let _ = unsafe { EnumDisplaySettingsW(&wide, ENUM_CURRENT_SETTINGS, &mut dm) };
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if vc.apply_mode {
            dm.dmFields = if include_hz {
                DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_POSITION
            } else {
                DM_PELSWIDTH | DM_PELSHEIGHT | DM_POSITION
            };
            dm.dmPelsWidth = w;
            dm.dmPelsHeight = h;
            dm.dmDisplayFrequency = hz;
        } else {
            dm.dmFields = DM_POSITION;
        }
        dm.Anonymous1.Anonymous2.dmPosition = POINTL { x: vc.x, y: vc.y };
        let mut flags = CDS_UPDATEREGISTRY | CDS_NORESET;
        if vc.set_primary {
            flags |= CDS_SET_PRIMARY;
        }
        let r = unsafe { ChangeDisplaySettingsExW(&wide, Some(&dm), None, flags, None) };
        if r != DISP_CHANGE_SUCCESSFUL {
            return Err(format!("stage {vdisp_name} at ({}, {}) failed: {r:?}", vc.x, vc.y));
        }
    }

    let commit = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
    if commit != DISP_CHANGE_SUCCESSFUL {
        return Err(format!("commit ChangeDisplaySettingsExW failed: {commit:?}"));
    }
    Ok(())
}

fn apply_layout_plan(vdisp_name: &str, w: u32, h: u32, hz: u32, plan: &LayoutPlan) -> Result<()> {
    match stage_and_commit_layout(vdisp_name, w, h, hz, plan, true) {
        Ok(()) => Ok(()),
        Err(first_err) if plan.vdisp_change.as_ref().is_some_and(|v| v.apply_mode) => {
            stage_and_commit_layout(vdisp_name, w, h, hz, plan, false).map_err(|retry_err| {
                anyhow!(
                    "ChangeDisplaySettingsExW({vdisp_name} {w}x{h}@{hz}) failed: {first_err}; retry: {retry_err}"
                )
            })
        }
        Err(first_err) => bail!("ChangeDisplaySettingsExW({vdisp_name}) failed: {first_err}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DpiApply {
    Unchanged,
    Applied,
    Failed,
}

fn dpi_percent_from_rel(min_scale_rel: i32, cur_scale_rel: i32) -> Option<u16> {
    let recommended_idx = min_scale_rel.unsigned_abs() as i32;
    let cur_idx = recommended_idx.checked_add(cur_scale_rel)?;
    usize::try_from(cur_idx).ok().and_then(|i| DPI_SCALE_STEPS.get(i).copied())
}

/// Queries the current per-monitor DPI scaling percentage (e.g. `100`, `125`, `150`, `175`)
/// for a display source via `DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE`.
pub(crate) fn query_monitor_dpi(adapter_luid: LUID, source_id: u32) -> Option<u16> {
    let mut get_pkt = DisplayConfigDpiGet {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE),
            size: size_of::<DisplayConfigDpiGet>() as u32,
            adapterId: adapter_luid,
            id: source_id,
        },
        min_scale_rel: 0,
        cur_scale_rel: 0,
        max_scale_rel: 0,
    };
    if unsafe { DisplayConfigGetDeviceInfo(&mut get_pkt.header) } != ERROR_SUCCESS.0 as i32 {
        return None;
    }
    dpi_percent_from_rel(get_pkt.min_scale_rel, get_pkt.cur_scale_rel)
}

/// Applies per-monitor DPI scaling (`target_percent`, snapped to the nearest valid
/// Windows DPI step) to a display source. Returns `true` if already at that scale or applied.
pub(crate) fn set_monitor_dpi(adapter_luid: LUID, source_id: u32, target_percent: u16) -> bool {
    if target_percent == 0 {
        return true;
    }
    apply_monitor_dpi(adapter_luid, source_id, snap_dpi(target_percent)) != DpiApply::Failed
}

fn compute_dpi_scale_rel(
    min_scale_rel: i32,
    cur_scale_rel: i32,
    max_scale_rel: i32,
    target_percent: u16,
) -> Option<(i32, bool)> {
    let recommended_idx = min_scale_rel.unsigned_abs() as i32;
    let target_idx = DPI_SCALE_STEPS
        .iter()
        .position(|&v| v == target_percent)
        .map(|i| i as i32)?;
    let rel = (target_idx - recommended_idx).clamp(min_scale_rel, max_scale_rel);
    Some((rel, rel != cur_scale_rel))
}

/// Immediately sets per-monitor DPI scaling (`target_percent` in `DPI_SCALE_STEPS`)
/// using Windows' `DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE` packet. Skips the
/// write when the monitor is already at the requested scale.
fn apply_monitor_dpi(adapter_luid: LUID, source_id: u32, target_percent: u16) -> DpiApply {
    let mut get_pkt = DisplayConfigDpiGet {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE),
            size: size_of::<DisplayConfigDpiGet>() as u32,
            adapterId: adapter_luid,
            id: source_id,
        },
        min_scale_rel: 0,
        cur_scale_rel: 0,
        max_scale_rel: 0,
    };
    if unsafe { DisplayConfigGetDeviceInfo(&mut get_pkt.header) } != ERROR_SUCCESS.0 as i32 {
        return DpiApply::Failed;
    }

    let Some((rel, needs_change)) = compute_dpi_scale_rel(
        get_pkt.min_scale_rel,
        get_pkt.cur_scale_rel,
        get_pkt.max_scale_rel,
        target_percent,
    ) else {
        return DpiApply::Failed;
    };
    if !needs_change {
        return DpiApply::Unchanged;
    }

    let mut set_pkt = DisplayConfigDpiSet {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE),
            size: size_of::<DisplayConfigDpiSet>() as u32,
            adapterId: adapter_luid,
            id: source_id,
        },
        scale_rel: rel,
    };
    if unsafe { DisplayConfigSetDeviceInfo(&mut set_pkt.header) } == ERROR_SUCCESS.0 as i32 {
        DpiApply::Applied
    } else {
        DpiApply::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, width: i32, height: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    #[test]
    fn extend_retry_depends_on_the_observed_layout_not_success_alone() {
        for rc in [0, 31] {
            assert!(retry_unconfirmed_extend(rc, false));
            assert!(!retry_unconfirmed_extend(rc, true));
        }
        for rc in [5, 50, 87] {
            assert!(!retry_unconfirmed_extend(rc, false));
            assert!(!retry_unconfirmed_extend(rc, true));
        }
    }

    #[test]
    fn free_source_retry_preserves_the_original_path_or_does_nothing() {
        use windows::Win32::{Devices::Display::{DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_RATIONAL,
            DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_MODE},
            Graphics::Gdi::DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE};

        let luid = LUID { LowPart: 7, HighPart: 0 };
        let out = SudoAddOut { adapter_luid: luid, target_id: 265 };
        let mut hdmi = DISPLAYCONFIG_PATH_INFO::default();
        hdmi.flags = DISPLAYCONFIG_PATH_ACTIVE | DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE;
        hdmi.sourceInfo.adapterId = luid;
        hdmi.sourceInfo.id = 0;
        hdmi.sourceInfo.Anonymous.modeInfoIdx = 0xffff; // mode 0, no clone group
        hdmi.targetInfo.adapterId = luid;
        hdmi.targetInfo.id = 18;
        hdmi.targetInfo.Anonymous.modeInfoIdx = 0x1ffff; // mode 1, no desktop-image entry
        hdmi.targetInfo.targetAvailable = true.into();
        let mut mirror = hdmi;
        mirror.targetInfo.id = out.target_id;
        let mut spare = mirror;
        spare.flags &= !DISPLAYCONFIG_PATH_ACTIVE;
        spare.sourceInfo.id = 2;
        let mut src = DISPLAYCONFIG_MODE_INFO { infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, id: 0,
            adapterId: luid, ..Default::default() };
        src.Anonymous.sourceMode = DISPLAYCONFIG_SOURCE_MODE { width: 3840, height: 2160, ..Default::default() };
        let mut tgt = DISPLAYCONFIG_MODE_INFO { infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, id: 18,
            adapterId: luid, ..Default::default() };
        let mut target_mode = DISPLAYCONFIG_TARGET_MODE::default();
        target_mode.targetVideoSignalInfo.vSyncFreq = DISPLAYCONFIG_RATIONAL { Numerator: 60_000, Denominator: 1001 };
        tgt.Anonymous.targetMode = target_mode;
        let modes = [src, tgt];
        let before = [BeforeDisplay { path: ActivePath { device_name: "HDMI".into(), source_adapter_luid: luid,
            source_id: 0, adapter_luid: luid, target_id: 18 }, mode: Some(DisplayModeInfo {
            rect: rect(0, 0, 3840, 2160), width: 3840, height: 2160, hz: 60 }) }];
        let plan = free_source_plan(&[hdmi, mirror, spare], &modes, &before, &out).unwrap();
        assert_eq!(plan.len(), 2);
        assert_eq!((plan[0].targetInfo.id, plan[0].sourceInfo.id, plan[0].flags), (18, 0, hdmi.flags));
        assert_eq!(unsafe { plan[0].targetInfo.Anonymous.modeInfoIdx }, 0x1ffff);
        assert_eq!((plan[1].targetInfo.id, plan[1].sourceInfo.id), (265, 2));
        assert_eq!(unsafe { plan[1].sourceInfo.Anonymous.modeInfoIdx }, DISPLAYCONFIG_PATH_MODE_IDX_INVALID);
        assert_eq!(unsafe { plan[1].targetInfo.Anonymous.modeInfoIdx }, DISPLAYCONFIG_PATH_MODE_IDX_INVALID);
        assert!(free_source_plan(&[hdmi, mirror], &modes, &before, &out).is_err());
        let mut bad = spare;
        bad.sourceInfo.id = hdmi.sourceInfo.id;
        assert!(free_source_plan(&[hdmi, mirror, bad], &modes, &before, &out).is_err());
        bad = spare;
        bad.sourceInfo.adapterId.LowPart += 1;
        assert!(free_source_plan(&[hdmi, mirror, bad], &modes, &before, &out).is_err());
        assert!(free_source_plan(&[hdmi, mirror, spare], &modes[..1], &before, &out).is_err());
        assert!(free_source_plan(&[hdmi, mirror, spare], &modes, &[], &out).is_err());
        let mut other = hdmi;
        other.targetInfo.id += 1;
        assert!(free_source_plan(&[hdmi, mirror, spare, other], &modes, &before, &out).is_err());
    }

    #[test]
    fn reconnect_invalidates_a_collected_grace_expiry() {
        let deadline = Instant::now();
        let display = VirtualDisplayInfo {
            slot: 1, id: "test-display".into(), guid: GUID::from_u128(0), device_name: String::new(),
            adapter_luid: LUID::default(), target_id: 0, width: 1920, height: 1080, hz: 60,
            dpi_percent: 100, kind: DisplayKind::Temporary, peer_slot: 0,
            source: DisplaySource::Remote { peer_id: "peer".into(), peer_name: String::new() },
            expires_at: Some(deadline),
        };
        // No background thread, live driver, or real topology. Exercise the actual
        // reconnect/disconnect transitions after the watchdog has taken its snapshot.
        let mgr = VirtualDisplayManager { inner: Arc::new(ManagerInner {
            host_id: String::new(), config_path: PathBuf::new(), op_lock: Mutex::new(()),
            state: Mutex::new(State { displays: vec![display], closing: vec![], config: Default::default(),
                driver_override: None, driver_probe_cache: None }),
            on_change: Mutex::new(None), reconcile_guard: Mutex::new(None), stop: AtomicBool::new(false),
            wake: std::sync::Condvar::new(), watchdog: Mutex::new(None),
        }) };
        mgr.on_peer_connected("peer");
        mgr.close_if_grace_expired("test-display", deadline).unwrap();
        assert_eq!(mgr.inner.state.lock().unwrap().displays[0].expires_at, None);
        mgr.on_peer_disconnected("peer", &[]);
        mgr.close_if_grace_expired("test-display", deadline).unwrap();
        assert!(mgr.inner.state.lock().unwrap().displays[0].expires_at.unwrap() > deadline);
    }

    #[test]
    fn issue31_requested_mode_requires_real_matching_observation() {
        assert!(require_attached_mode(None, 2560, 1440, 120).is_err());
        assert!(require_attached_mode(Some(mode(0, 0, 1920, 1080, 60)), 2560, 1440, 120).is_err());
        assert!(require_attached_mode(Some(mode(0, 0, 2560, 1440, 0)), 2560, 1440, 120).is_err());
        assert!(require_attached_mode(Some(mode(0, 0, 2560, 1440, 119)), 2560, 1440, 120).is_ok());
        assert!(require_attached_mode(Some(mode(0, 0, 2560, 1440, 121)), 2560, 1440, 120).is_err());
    }

    #[test]
    fn issue31_do_not_apply_modes_to_shared_or_missing_targets() {
        let p = ActivePath { device_name: "DISPLAY-A".into(), adapter_luid: LUID::default(),
            target_id: 10, source_adapter_luid: LUID::default(), source_id: 1 };
        let key = TargetKey::from_path(&p);
        let mut other = p.clone();
        other.target_id = 11;
        other.device_name = "DISPLAY-B".into();
        assert!(independent_path(&[other.clone()], key).is_none());
        assert!(independent_path(&[p.clone(), other.clone()], key).is_none());
        other.source_id = 2;
        assert!(independent_path(&[p.clone(), other.clone()], key).is_some());
        other.device_name = "display-a".into();
        assert!(independent_path(&[p, other], key).is_none());
    }

    fn key(id: u32) -> TargetKey {
        TargetKey {
            luid_low: 1,
            luid_high: 0,
            target_id: id,
        }
    }

    fn mode(left: i32, top: i32, width: u32, height: u32, hz: u32) -> DisplayModeInfo {
        DisplayModeInfo {
            rect: rect(left, top, width as i32, height as i32),
            width,
            height,
            hz,
        }
    }

    #[test]
    fn validate_spec_checks_ranges_and_rounds_odd_down() {
        assert_eq!(validate_spec(1920, 1080, 60).unwrap(), (1920, 1080, 60));
        assert_eq!(validate_spec(3440, 1440, 100).unwrap(), (3440, 1440, 100));
        assert_eq!(validate_spec(3840, 2160, 240).unwrap(), (3840, 2160, 240));
        // Portrait allowed
        assert_eq!(validate_spec(1080, 2400, 120).unwrap(), (1080, 2400, 120));
        // Odd dimensions rounded down by 1
        assert_eq!(validate_spec(1921, 1081, 75).unwrap(), (1920, 1080, 75));
        assert_eq!(validate_spec(1281, 721, 60).unwrap(), (1280, 720, 60));

        // Out of range
        assert!(validate_spec(1024, 768, 60).is_err());
        assert!(validate_spec(1280, 600, 60).is_err());
        assert!(validate_spec(4096, 2160, 60).is_err());
        assert!(validate_spec(3840, 2400, 60).is_err());
        assert!(validate_spec(1920, 1080, 59).is_err());
        assert!(validate_spec(1920, 1080, 241).is_err());
    }

    #[test]
    fn persistent_add_uses_free_slot_and_restore_never_claims_a_remote_display() {
        let make = |slot, kind, source| VirtualDisplayInfo {
            slot, kind, source, id: String::new(), guid: GUID::from_u128(0), device_name: String::new(),
            adapter_luid: LUID::default(), target_id: 0, width: 1920, height: 1080, hz: 60,
            dpi_percent: 125, peer_slot: 0, expires_at: None,
        };
        let mut active = vec![make(1, DisplayKind::Temporary, DisplaySource::Remote {
            peer_id: "peer".into(), peer_name: String::new(),
        })];
        let saved_unrestored = vec![SavedPersistentDisplay {
            slot: 2, width: 1920, height: 1080, hz: 60, dpi_percent: 100,
        }];
        // New persistent and remote slots avoid colliding with an un-restored saved slot 2.
        assert!(matches!(persistent_slot(&active, &saved_unrestored, None).unwrap(), PersistentSlot::Free(3)));
        assert_eq!(next_free_remote_slot(&active, &saved_unrestored), Some(3));
        assert!(matches!(persistent_slot(&active, &[], None).unwrap(), PersistentSlot::Free(2)));
        assert!(persistent_slot(&active, &[], Some(1)).is_err());
        assert!(matches!(persistent_slot(&active, &[], Some(4)).unwrap(), PersistentSlot::Free(4)));
        for slot in 2..=MAX_VIRTUAL_DISPLAYS as u8 {
            active.push(make(slot, DisplayKind::Persistent, DisplaySource::Local));
        }
        assert!(persistent_slot(&active, &[], None).is_err());
        assert!(matches!(persistent_slot(&active, &[], Some(3)).unwrap(),
            PersistentSlot::Restored(existing) if std::ptr::eq(existing, &active[2])));
    }

    #[test]
    fn plan_reconcile_prunes_ephemeral_restores_persistent_and_refreshes_names() {
        let luid = LUID { LowPart: 42, HighPart: 0 };
        let make_disp = |slot: u8, id: &str, kind, dev: &str, target_id: u32| VirtualDisplayInfo {
            slot,
            id: id.into(),
            guid: GUID::from_u128(slot as u128),
            device_name: dev.into(),
            adapter_luid: luid,
            target_id,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
            kind,
            source: if kind == DisplayKind::Persistent {
                DisplaySource::Local
            } else {
                DisplaySource::Remote { peer_id: "p1".into(), peer_name: "peer".into() }
            },
            peer_slot: 0,
            expires_at: None,
        };

        // Slot 1: persistent ghost (in displays & saved, not active)
        // Slot 2: persistent missing from displays (e.g. previous restore failed), still in saved
        // Slot 3: persistent active, but Windows renamed \\.\DISPLAY18 -> \\.\DISPLAY22
        // Slot 4: temporary ghost (not active) -> must be pruned
        let displays = vec![
            make_disp(1, "p1", DisplayKind::Persistent, r"\\.\DISPLAY17", 261),
            make_disp(3, "p3", DisplayKind::Persistent, r"\\.\DISPLAY18", 263),
            make_disp(4, "t4", DisplayKind::Temporary, r"\\.\DISPLAY19", 264),
        ];
        let saved = vec![
            SavedPersistentDisplay { slot: 1, width: 1920, height: 1080, hz: 60, dpi_percent: 100 },
            SavedPersistentDisplay { slot: 2, width: 2560, height: 1440, hz: 120, dpi_percent: 125 },
            SavedPersistentDisplay { slot: 3, width: 1920, height: 1080, hz: 60, dpi_percent: 100 },
        ];
        let active_paths = vec![ActivePath {
            device_name: r"\\.\DISPLAY22".into(),
            source_adapter_luid: luid,
            adapter_luid: luid,
            source_id: 2,
            target_id: 263,
        }];

        let plan = plan_reconcile(&displays, &saved, &active_paths, &[]);
        assert_eq!(plan.name_updates, vec![("p3".into(), r"\\.\DISPLAY22".into())]);
        assert_eq!(plan.prune_ephemeral_ids, vec!["t4".to_string()]);
        assert_eq!(
            plan.restore_persistent,
            vec![
                SavedPersistentDisplay { slot: 1, width: 1920, height: 1080, hz: 60, dpi_percent: 100 },
                SavedPersistentDisplay { slot: 2, width: 2560, height: 1440, hz: 120, dpi_percent: 125 },
            ]
        );
    }

    #[test]
    fn raw_close_confirmation_distinguishes_absence_from_visibility_or_query_failure() {
        let luid = LUID { LowPart: 4, HighPart: 7 };
        let mut path = DISPLAYCONFIG_PATH_INFO::default(); // no display name lookup
        path.targetInfo.adapterId = luid;
        path.targetInfo.id = 17;
        let paths = [path];
        assert!(raw_target_present(&paths, luid, 17));
        assert!(!raw_target_present(&paths, luid, 18));
        assert!(!raw_target_present(&paths, LUID { LowPart: 4, HighPart: 8 }, 17));
        assert!(wait_path_removed(Duration::ZERO, || Ok(false)).is_ok());
        assert!(wait_path_removed(Duration::ZERO, || Ok(true)).unwrap_err().to_string().contains("still active"));
        let err = wait_path_removed(Duration::ZERO, || bail!("injected CCD error")).unwrap_err();
        assert!(format!("{err:#}").contains("injected CCD error"));
    }

    #[test]
    fn acknowledged_close_retries_confirmation_without_removing_or_restoring_again() {
        let path = std::env::temp_dir().join(format!("rc-vdisp-pending-{}.txt", std::process::id()));
        let info = VirtualDisplayInfo {
            slot: 3, id: "p3".into(), guid: GUID::from_u128(3), device_name: "DISPLAY3".into(),
            adapter_luid: LUID::default(), target_id: 3, width: 1920, height: 1080, hz: 60,
            dpi_percent: 100, kind: DisplayKind::Persistent, source: DisplaySource::Local,
            peer_slot: 0, expires_at: None,
        };
        let state = Mutex::new(State { displays: vec![info.clone()], closing: vec![],
            config: PersistentConfig::default(), driver_override: None, driver_probe_cache: None });
        upsert_persistent_config(&mut state.lock().unwrap(), &info, &path);
        assert_eq!(PersistentConfig::load(&path).displays.len(), 1);
        let calls = std::cell::Cell::new(0);
        for query_failed in [false, true] {
            let result = close_live_display(&state, &path, "P3", |_| { calls.set(calls.get()+1); Ok(()) },
                |_| wait_path_removed(Duration::ZERO, || {
                    if query_failed { bail!("topology unavailable") } else { Ok(true) }
                }), || panic!("close did not finish"));
            assert!(result.is_err());
            let st = state.lock().unwrap();
            assert_eq!(st.displays.len(), 1);
            assert_eq!(st.closing, [info.guid]);
            assert!(plan_reconcile(&st.displays, &st.config.displays, &[], &st.closing).is_empty());
            assert!(PersistentConfig::load(&path).displays.is_empty()); // no restore on restart
        }
        let done = close_live_display(&state, &path, "p3", |_| panic!("duplicate remove"),
            |_| Ok(()), || assert!(state.try_lock().unwrap().displays.is_empty())).unwrap();
        assert_eq!(done.guid, info.guid);
        assert!(state.lock().unwrap().closing.is_empty());
        assert_eq!(calls.get(), 1);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn explicit_close_keeps_retryable_records_on_driver_or_config_failure() {
        let dir = std::env::temp_dir().join(format!("rc-vdisp-close-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vdisplays.txt");
        let info = VirtualDisplayInfo {
            slot: 2, id: "p2".into(), guid: GUID::from_u128(2), device_name: "DISPLAY2".into(),
            adapter_luid: LUID::default(), target_id: 2, width: 1920, height: 1080, hz: 60,
            dpi_percent: 100, kind: DisplayKind::Persistent, source: DisplaySource::Local,
            peer_slot: 0, expires_at: None,
        };
        let state = Mutex::new(State { displays: vec![info.clone()], closing: vec![], config: PersistentConfig::default(),
            driver_override: None, driver_probe_cache: None });
        upsert_persistent_config(&mut state.lock().unwrap(), &info, &path);
        let original = std::fs::read(&path).unwrap();

        let error = close_live_display(&state, &path, "P2", |_| {
            assert!(state.try_lock().is_ok());
            bail!("injected driver error")
        }, |_| panic!("failed removal must not be confirmed"), || panic!("driver failure must not publish a removal")).unwrap_err();
        assert!(error.to_string().contains("injected driver error"));
        assert_eq!(state.lock().unwrap().displays.len(), 1);
        assert_eq!(state.lock().unwrap().config.displays.len(), 1);
        assert_eq!(std::fs::read(&path).unwrap(), original);

        // A path below an ordinary file cannot be saved. Keep the slot marked closing
        // until a retry can save it; reconciliation must not put the screen back.
        let bad = path.join("impossible");
        let notified = std::cell::Cell::new(false);
        let error = close_live_display(&state, &bad, "p2", |_| Ok(()), |_| Ok(()), || {
            assert_eq!(state.try_lock().unwrap().closing, [info.guid]);
            notified.set(true);
        }).unwrap_err();
        assert!(error.to_string().contains("saving failed"));
        assert!(notified.get());
        {
            let mut st = state.lock().unwrap();
            assert!(remove_persistent_config(&mut st, 2, &bad).is_err());
            assert_eq!(st.config.displays.len(), 1);
            assert!(plan_reconcile(&st.displays, &st.config.displays, &[], &st.closing).is_empty());
        }
        assert_eq!(std::fs::read(&path).unwrap(), original);
        close_live_display(&state, &path, "p2", |_| panic!("already removed"), |_| Ok(()), || {}).unwrap();
        assert!(PersistentConfig::load(&path).displays.is_empty());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn upsert_and_remove_persistent_config_preserve_unrestored_slots() {
        let dir = std::env::temp_dir().join(format!("rc-vdisp-upsert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vdisplays.txt");

        let mut st = State {
            displays: Vec::new(),
            closing: vec![],
            config: PersistentConfig {
                last_width: 1920,
                last_height: 1080,
                last_hz: 60,
                displays: vec![
                    SavedPersistentDisplay { slot: 1, width: 1920, height: 1080, hz: 60, dpi_percent: 100 },
                    SavedPersistentDisplay { slot: 2, width: 2560, height: 1440, hz: 120, dpi_percent: 125 },
                ],
            },
            driver_override: None,
            driver_probe_cache: None,
        };
        let slot3 = VirtualDisplayInfo {
            slot: 3,
            id: "p3".into(),
            guid: GUID::from_u128(3),
            device_name: r"\\.\DISPLAY20".into(),
            adapter_luid: LUID::default(),
            target_id: 3,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        };
        // Even though slots 1 & 2 are not currently in `st.displays`, adding slot 3
        // and later removing slot 3 must preserve saved slots 1 & 2 in `vdisplays.txt`.
        upsert_persistent_config(&mut st, &slot3, &path);
        assert_eq!(PersistentConfig::load(&path).displays.len(), 3);
        remove_persistent_config(&mut st, 3, &path).unwrap();
        let reloaded = PersistentConfig::load(&path);
        assert_eq!(reloaded.displays.len(), 2);
        assert_eq!(reloaded.displays[0].slot, 1);
        assert_eq!(reloaded.displays[1].slot, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconcile_skips_when_guard_blocks() {
        let dir = std::env::temp_dir().join(format!("rc-vdisp-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mgr = VirtualDisplayManager::new("host-guard".into(), dir.join("vdisplays.txt"), None);
        mgr.set_reconcile_guard(Arc::new(|| false));
        let rep = mgr.reconcile_displays().unwrap();
        assert!(rep.skipped);
        assert!(!rep.changed());
        mgr.shutdown(false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deterministic_guids_are_stable_and_distinct() {
        let p1a = derive_persistent_guid("host-abc", 1);
        let p1b = derive_persistent_guid("host-abc", 1);
        let p2 = derive_persistent_guid("host-abc", 2);
        let r1 = derive_remote_guid("peer-xyz", 0);
        let r2 = derive_remote_guid("peer-xyz", 1);
        assert_eq!(p1a, p1b);
        assert_ne!(p1a, p2);
        assert_ne!(p1a, r1);
        assert_ne!(r1, r2);
        assert_eq!(guid_to_string(&p1a).len(), 36);
    }

    #[test]
    fn persistent_config_round_trips() {
        let dir = std::env::temp_dir().join(format!("rc-vdisp-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vdisplays.txt");

        let cfg = PersistentConfig {
            last_width: 2560,
            last_height: 1440,
            last_hz: 144,
            displays: vec![
                SavedPersistentDisplay {
                    slot: 1,
                    width: 2560,
                    height: 1440,
                    hz: 60,
                    dpi_percent: 0,
                },
                SavedPersistentDisplay {
                    slot: 3,
                    width: 1920,
                    height: 1080,
                    hz: 120,
                    dpi_percent: 125,
                },
            ],
        };
        cfg.save(&path).unwrap();
        let loaded = PersistentConfig::load(&path);
        assert_eq!(loaded, cfg);
        assert_eq!(loaded.next_free_slot(), Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dpi_scale_rel_skips_redundant_writes() {
        // Recommended 100% (min=0), currently 100% (cur=0): asking for 100% is a no-op.
        assert_eq!(compute_dpi_scale_rel(0, 0, 4, 100), Some((0, false)));
        // Asking for 150% (index 2) needs change to rel=2.
        assert_eq!(compute_dpi_scale_rel(0, 0, 4, 150), Some((2, true)));
        // Recommended 150% (min=-2), currently 100% (cur=-2): asking for 100% is a no-op.
        assert_eq!(compute_dpi_scale_rel(-2, -2, 2, 100), Some((-2, false)));
        // Recommended 150% (min=-2), currently 150% (cur=0): asking for 100% changes to -2.
        assert_eq!(compute_dpi_scale_rel(-2, 0, 2, 100), Some((-2, true)));
        // Clamped to max_scale_rel and compared against cur_scale_rel.
        assert_eq!(compute_dpi_scale_rel(0, 2, 2, 300), Some((2, false)));
        // Invalid step returns None.
        assert_eq!(compute_dpi_scale_rel(0, 0, 4, 110), None);
    }

    #[test]
    fn dpi_percent_from_rel_decodes_steps() {
        // Recommended 100% (min=0), current 100% (cur=0) -> 100.
        assert_eq!(dpi_percent_from_rel(0, 0), Some(100));
        // Recommended 175% (min=-3), current 175% (cur=0) -> 175.
        assert_eq!(dpi_percent_from_rel(-3, 0), Some(175));
        // Recommended 175% (min=-3), current 150% (cur=-1) -> 150.
        assert_eq!(dpi_percent_from_rel(-3, -1), Some(150));
        // Recommended 175% (min=-3), current 200% (cur=1) -> 200.
        assert_eq!(dpi_percent_from_rel(-3, 1), Some(200));
        // Out of bounds returns None.
        assert_eq!(dpi_percent_from_rel(0, -1), None);
        assert_eq!(dpi_percent_from_rel(0, 99), None);
    }

    #[test]
    fn layout_plan_keeps_valid_remembered_placement() {
        let p1 = rect(0, 0, 2560, 1440);
        let p2 = rect(2560, -666, 1440, 2560);
        let before = vec![(key(1), p1), (key(2), p2)];
        let others = vec![
            (key(1), r"\\.\DISPLAY1".into(), p1),
            (key(2), r"\\.\DISPLAY2".into(), p2),
        ];
        // Virtual display arrived at (4000, 0) matching requested mode -> no-op.
        let plan = plan_display_layout(&before, &others, Some(mode(4000, 0, 1920, 1080, 60)), 1920, 1080, 60);
        assert!(plan.is_empty());
        // Remembered alignment with vertical monitor P2 (top=-300 >= min_top=-666) -> also no-op.
        let plan = plan_display_layout(&before, &others, Some(mode(4000, -300, 1920, 1080, 60)), 1920, 1080, 60);
        assert!(plan.is_empty());
    }

    #[test]
    fn layout_plan_moves_virtual_display_out_of_negative_origin() {
        let p1 = rect(0, 0, 1920, 1080);
        let before = vec![(key(1), p1)];
        let others = vec![(key(1), r"\\.\DISPLAY1".into(), p1)];

        // Virtual display placed left of primary at (-2400, 0): reposition without touching P1.
        let plan = plan_display_layout(&before, &others, Some(mode(-2400, 0, 2400, 1080, 120)), 2400, 1080, 120);
        assert!(plan.other_moves.is_empty());
        assert_eq!(
            plan.vdisp_change,
            Some(VirtualDisplayChange {
                x: 1920,
                y: 0,
                set_primary: false,
                apply_mode: false,
            })
        );

        // Virtual display placed above primary at (0, -1080): reposition to right edge.
        let plan = plan_display_layout(&before, &others, Some(mode(0, -1080, 1920, 1080, 60)), 1920, 1080, 60);
        assert!(plan.other_moves.is_empty());
        assert_eq!(
            plan.vdisp_change,
            Some(VirtualDisplayChange {
                x: 1920,
                y: 0,
                set_primary: false,
                apply_mode: false,
            })
        );
    }

    #[test]
    fn layout_plan_restores_primary_when_virtual_display_steals_origin() {
        let before = vec![(key(1), rect(0, 0, 2560, 1440))];
        // Windows put the virtual display at (0, 0) and pushed physical primary to (2400, 0).
        let others = vec![(key(1), r"\\.\DISPLAY1".into(), rect(2400, 0, 2560, 1440))];
        let plan = plan_display_layout(&before, &others, Some(mode(0, 0, 2400, 1080, 120)), 2400, 1080, 120);
        assert_eq!(
            plan.other_moves,
            vec![DisplayMove {
                device_name: r"\\.\DISPLAY1".into(),
                x: 0,
                y: 0,
                set_primary: true,
            }]
        );
        assert_eq!(
            plan.vdisp_change,
            Some(VirtualDisplayChange {
                x: 2560,
                y: 0,
                set_primary: false,
                apply_mode: false,
            })
        );
    }

    #[test]
    fn layout_plan_restores_shifted_physical_and_closes_gap() {
        let before = vec![(key(1), rect(0, 0, 2560, 1440))];
        // Suppose a woken screen temporarily took (0,0) and pushed P1 to (1920,0) and V1 to (4480,0).
        let others = vec![(key(1), r"\\.\DISPLAY1".into(), rect(1920, 0, 2560, 1440))];
        let plan = plan_display_layout(&before, &others, Some(mode(4480, 0, 1920, 1080, 60)), 1920, 1080, 60);
        assert_eq!(
            plan.other_moves,
            vec![DisplayMove {
                device_name: r"\\.\DISPLAY1".into(),
                x: 0,
                y: 0,
                set_primary: true,
            }]
        );
        // V1 is pulled flush to P1's restored right edge (2560, 0) rather than left floating at 4480.
        assert_eq!(
            plan.vdisp_change,
            Some(VirtualDisplayChange {
                x: 2560,
                y: 0,
                set_primary: false,
                apply_mode: false,
            })
        );
    }

    #[test]
    fn layout_plan_handles_headless_host() {
        // Headless host with matching mode at (0, 0): no-op.
        let plan = plan_display_layout(&[], &[], Some(mode(0, 0, 1920, 1080, 60)), 1920, 1080, 60);
        assert!(plan.is_empty());
        // Headless host with wrong resolution at (0, 0): apply mode only, stay at (0, 0).
        let plan = plan_display_layout(&[], &[], Some(mode(0, 0, 1024, 768, 60)), 1920, 1080, 60);
        assert_eq!(
            plan.vdisp_change,
            Some(VirtualDisplayChange {
                x: 0,
                y: 0,
                set_primary: false,
                apply_mode: true,
            })
        );
        // Headless host where virtual display arrived unattached: set primary at (0, 0).
        let plan = plan_display_layout(&[], &[], None, 1920, 1080, 60);
        assert_eq!(
            plan.vdisp_change,
            Some(VirtualDisplayChange {
                x: 0,
                y: 0,
                set_primary: true,
                apply_mode: true,
            })
        );
    }
}
