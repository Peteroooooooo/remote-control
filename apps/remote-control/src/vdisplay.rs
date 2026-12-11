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
            SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig,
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
use crate::proto::DPI_SCALE_STEPS;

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
}

struct State {
    displays: Vec<VirtualDisplayInfo>,
    // Driver acknowledged removal; keep the slot reserved pending Windows' topology update.
    closing: Vec<(GUID, Option<Arc<CloseLayout>>)>,
    // Number of in-flight virtual display attach operations not yet committed to `displays`.
    attaching_count: usize,
    // CCD target keys already created by SudoVDA during in-flight attach operations.
    attaching_targets: Vec<TargetKey>,
    config: PersistentConfig,
    /// `Some(Installing)` or `Some(Failed(_))` overrides live probe; `None` probes driver live.
    driver_override: Option<DriverState>,
    /// Cached result of `vdisplay_driver::driver_installed()` so frequent UI snapshots don't hit SetupAPI.
    driver_probe_cache: Option<(Instant, bool)>,
}

struct AttachGuard<'a> {
    state: &'a Mutex<State>,
    target: Option<TargetKey>,
    finished: bool,
}

impl<'a> AttachGuard<'a> {
    fn enter(state: &'a Mutex<State>) -> Self {
        state.lock().unwrap().attaching_count += 1;
        Self {
            state,
            target: None,
            finished: false,
        }
    }

    fn register_target(&mut self, key: TargetKey) {
        let mut st = self.state.lock().unwrap();
        if let Some(prev) = self.target.replace(key)
            && prev != key
            && let Some(pos) = st.attaching_targets.iter().position(|k| *k == prev)
        {
            st.attaching_targets.swap_remove(pos);
        }
        if !st.attaching_targets.contains(&key) {
            st.attaching_targets.push(key);
        }
    }

    fn clear_locked(&mut self, st: &mut State) {
        if self.finished {
            return;
        }
        self.finished = true;
        st.attaching_count = st.attaching_count.saturating_sub(1);
        if let Some(key) = self.target.take()
            && let Some(pos) = st.attaching_targets.iter().position(|k| *k == key)
        {
            st.attaching_targets.swap_remove(pos);
        }
    }

    fn commit(mut self, f: impl FnOnce(&mut State)) {
        let mut st = self.state.lock().unwrap();
        f(&mut st);
        self.clear_locked(&mut st);
    }
}

impl Drop for AttachGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let mut st = self.state.lock().unwrap();
            self.clear_locked(&mut st);
        }
    }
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
                attaching_count: 0,
                attaching_targets: Vec::new(),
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
        let expiry_running = Arc::new(AtomicBool::new(false));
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

                    if !expired.is_empty() && !expiry_running.swap(true, Ordering::AcqRel) {
                        let mgr_exp = mgr.clone();
                        let flag = expiry_running.clone();
                        let spawn_res = thread::Builder::new()
                            .name("vdisplay-expiry".into())
                            .spawn(move || {
                                for (id, deadline) in expired {
                                    if let Err(e) = mgr_exp.close_if_grace_expired(&id, deadline) {
                                        log!("vdisplay: failed to remove expired display {id}: {e:#}");
                                    }
                                    let _ = sudo_ping();
                                }
                                flag.store(false, Ordering::Release);
                            });
                        if spawn_res.is_err() {
                            expiry_running.store(false, Ordering::Release);
                        }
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
        self.list_live_with_paths(&active_paths)
    }

    pub(crate) fn list_live_with_paths(&self, active_paths: &[ActivePath]) -> Vec<VirtualDisplayInfo> {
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

    pub(crate) fn is_attaching(&self) -> bool {
        self.inner.state.lock().unwrap().attaching_count > 0
    }

    pub(crate) fn attaching_device_names(&self) -> Vec<String> {
        let targets = {
            let st = self.inner.state.lock().unwrap();
            if st.attaching_targets.is_empty() {
                return Vec::new();
            }
            st.attaching_targets.clone()
        };
        attaching_device_names_for(&targets, &list_active_paths())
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
        self.reconcile_displays_inner(false, true)
    }

    /// Reconciles displays on behalf of `PrivacyController::enable` (which already holds
    /// its own transition lock before disabling physical displays, so it bypasses the
    /// background privacy guard while still serializing on `self.inner.op_lock`).
    pub(crate) fn reconcile_displays_now(&self, persist_topology: bool) -> Result<ReconcileReport> {
        self.reconcile_displays_inner(true, persist_topology)
    }

    fn reconcile_displays_inner(&self, bypass_guard: bool, persist_topology: bool) -> Result<ReconcileReport> {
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
            let mut attach_guard = AttachGuard::enter(&self.inner.state);
            match attach_sudo_display(&self.list(), saved.width, saved.height, saved.hz, saved.dpi_percent, guid, !persist_topology || self.can_reconcile(), persist_topology, None, Some(&mut attach_guard)) {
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
                    attach_guard.commit(|st| {
                        st.displays.retain(|d| d.slot != saved.slot);
                        st.displays.push(info.clone());
                        st.displays.sort_by_key(|d| d.slot);
                    });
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
                    drop(attach_guard);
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

    pub(crate) fn lock_for_dpi(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner.op_lock.lock().unwrap()
    }

    // Caller holds the display operation lock through target validation and readback.
    pub(crate) fn set_virtual_dpi(&self, id: &str, path: &ActivePath, percent: u16) -> Result<()> {
        let mut st = self.inner.state.lock().unwrap();
        let display = st.displays.iter_mut().find(|d| d.id == id
            && same_luid(d.adapter_luid, path.adapter_luid) && d.target_id == path.target_id)
            .context("Virtual display is no longer active")?;
        let current = path.dpi().context("Windows scaling unavailable")?.0;
        if percent != 0 { path.apply_dpi(percent, current, None)?; }
        display.dpi_percent = if percent == 0 { current } else { percent };
        if display.kind == DisplayKind::Persistent {
            let (slot, dpi) = (display.slot, display.dpi_percent);
            st.config.displays.iter_mut().find(|d| d.slot == slot)
                .context("Persistent display entry missing")?.dpi_percent = dpi;
            st.config.save(&self.inner.config_path)?;
        }
        Ok(())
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
        let mut attach_guard = AttachGuard::enter(&self.inner.state);
        let hw = attach_sudo_display(&self.list(), w, h, hz, dpi_percent, guid, true, true, None, Some(&mut attach_guard))?;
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

        attach_guard.commit(|st| {
            st.displays.push(info.clone());
            st.displays.sort_by_key(|d| d.slot);
            if restore_slot.is_none() {
                st.config.last_width = w;
                st.config.last_height = h;
                st.config.last_hz = hz;
                upsert_persistent_config(st, &info, &self.inner.config_path);
            }
        });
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
        self.add_remote_with_options(peer_id, peer_name, kind, width, height, hz, dpi_percent, true)
    }

    pub fn add_remote_with_options(
        &self,
        peer_id: &str,
        peer_name: &str,
        kind: DisplayKind,
        width: u16,
        height: u16,
        hz: u16,
        dpi_percent: u16,
        persist_topology: bool,
    ) -> Result<VirtualDisplayInfo> {
        let (w, h, hz) = validate_spec(width, height, hz)?;
        let icon_snap = capture_icons_if_user_desktop();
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
        let mut attach_guard = AttachGuard::enter(&self.inner.state);
        let hw = attach_sudo_display(&self.list(), w, h, hz, dpi_percent, guid, true, persist_topology, Some(icon_snap), Some(&mut attach_guard))?;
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

        attach_guard.commit(|st| {
            st.displays.push(info.clone());
            st.displays.sort_by_key(|d| d.slot);
        });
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

    pub fn close_by_slot(&self, slot: u8, private: bool, check: impl FnOnce(&str) -> Result<()>) -> Result<VirtualDisplayInfo> {
        let live_id = {
            let st = self.inner.state.lock().unwrap();
            st.displays
                .iter()
                .find(|d| d.slot == slot)
                .map(|d| d.id.clone())
        };
        if let Some(id) = live_id {
            check(&id)?;
            return self.close_by_id_if_present(&id, private)?.with_context(|| format!("虚拟屏不存在: {id}"));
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
    /// transition. Keep the record on driver error if Windows CCD still shows
    /// the target active; prune it when CCD confirms the target is already gone
    /// (e.g. SudoVDA crashed and Windows retired the virtual output).
    pub(crate) fn close_privacy_temporary_if_present(&self, id: &str) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        close_privacy_temporary_inner(
            &self.inner.state,
            &self.inner.config_path,
            id,
            |d| sudo_remove_display(d.guid).context("关闭临时隐私屏失败 / Could not remove temporary privacy display"),
            confirm_path_removed,
            || self.notify(),
        )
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

    pub fn close_by_id_if_present(&self, id: &str, private: bool) -> Result<Option<VirtualDisplayInfo>> {
        let pre_icons = capture_icons_if_user_desktop();
        let _op = self.inner.op_lock.lock().unwrap();
        self.close_by_id_if_present_locked_with_icons(id, Some(pre_icons), private)
    }

    fn close_by_id_locked(&self, id: &str) -> Result<VirtualDisplayInfo> {
        self.close_by_id_if_present_locked(id)?
            .with_context(|| format!("虚拟屏不存在: {id}"))
    }

    fn close_by_id_if_present_locked(&self, id: &str) -> Result<Option<VirtualDisplayInfo>> {
        self.close_by_id_if_present_locked_with_icons(id, None, !self.can_reconcile())
    }

    fn close_by_id_if_present_locked_with_icons(
        &self,
        id: &str,
        pre_icons: Option<Option<crate::desktop_icons::Snapshot>>,
        private: bool,
    ) -> Result<Option<VirtualDisplayInfo>> {
        let _ = crate::desktop::follow();
        let mut icons = None;
        let Some(removed) = close_live_display_if_present(&self.inner.state, &self.inner.config_path, id, |item| {
            icons = pre_icons.unwrap_or_else(capture_icons_if_user_desktop);
            let managed = self.list();
            let guard = CloseLayout::prepare(item, &managed, private)?;
            if let Err(e) = sudo_remove_display(item.guid) {
                if guard.as_ref().is_some_and(|g| g.detached) {
                    // Reattach only our still-present target; don't replay the old desktop over a hotplug.
                    let target = RetainedOutput { key: TargetKey::from_parts(item.adapter_luid, item.target_id), managed: true };
                    repair_and_confirm(&[target]).context("Driver remove failed; could not restore the original virtual display")?;
                }
                return Err(e.context("驱动未能关闭虚拟屏 / Driver could not close display"));
            }
            if let Some(guard) = guard {
                self.inner.state.lock().unwrap().closing.push((item.guid, Some(Arc::new(guard))));
            }
            Ok(())
        }, |item| {
            let guard = self.inner.state.lock().unwrap().closing.iter()
                .find(|c| c.0 == item.guid).and_then(|c| c.1.clone());
            if let Some(guard) = guard {
                let key = TargetKey::from_parts(item.adapter_luid, item.target_id);
                if guard.detached {
                    // Our own modeset made the target inactive; only actual connector departure
                    // now proves Windows processed the asynchronous driver unplug.
                    wait_path_removed_with_ping(Duration::from_millis(1500), || {
                        let (all, _) = query_display_config_raw(QDC_ALL_PATHS)?;
                        Ok(all.iter().any(|p| path_key(p) == key && (p.targetInfo.targetAvailable.as_bool()
                            || p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0)))
                    }, || { let _ = sudo_ping(); })?;
                } else { confirm_path_removed(item)?; }
                // A deliberate privacy toggle supersedes the previous mode's layout.
                if private == guard.private { guard.finish()?; }
            } else { confirm_path_removed(item)?; }
            Ok(())
        }, || self.notify())? else {
            return Ok(None);
        };
        crate::desktop_icons::schedule_restore(icons);
        log!("vdisplay: closed slot {} ({}) {}", removed.slot, removed.id, removed.device_name);
        Ok(Some(removed))
    }

    /// Returns live temporary displays currently owned by `peer_id`.
    pub fn owned_temporary_snapshot(&self, peer_id: &str) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let st = self.inner.state.lock().unwrap();
        st.displays
            .iter()
            .filter(|d| {
                d.kind == DisplayKind::Temporary
                    && matches!(&d.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
            })
            .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
            .map(memory_entry_from_info)
            .collect()
    }

    /// Returns live temporary displays currently owned by `peer_id`, preserving
    /// `saved_index` matches against `requested` remembered specs without creating displays.
    pub fn owned_temporary_snapshot_matched(
        &self,
        peer_id: &str,
        requested: &[crate::proto::VdisplaySpec],
    ) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let st = self.inner.state.lock().unwrap();
        plan_remote_restore(&st.displays, peer_id, requested, st.displays.len()).existing
    }

    /// Restores missing remembered temporary displays for `peer_id` on reconnect,
    /// respecting the host-wide 4-display cap without evicting existing displays.
    pub fn restore_remote_displays(
        &self,
        peer_id: &str,
        peer_name: &str,
        requested: &[crate::proto::VdisplaySpec],
        should_cancel: impl Fn() -> bool,
    ) -> RestoreOutcome {
        let req = &requested[..requested.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
        if req.is_empty() {
            return RestoreOutcome { snapshot: self.owned_temporary_snapshot(peer_id), error: None };
        }
        if !vdisplay_driver::driver_installed() {
            return RestoreOutcome {
                snapshot: self.owned_temporary_snapshot(peer_id),
                error: Some(crate::i18n::tr(
                    "对方未安装虚拟屏驱动，无法恢复已记住的虚拟屏",
                    "Virtual display driver not installed; could not restore remembered displays",
                ).into()),
            };
        }
        let plan = plan_remote_restore(&self.list(), peer_id, req, MAX_VIRTUAL_DISPLAYS);
        let mut snapshot = plan.existing;
        let mut matched = snapshot.iter().filter(|e| e.saved_index.is_some()).count();
        let mut first_err: Option<String> = None;
        for (idx, spec) in plan.to_create {
            if should_cancel() {
                log!("vdisplay: cancelled remaining remembered restore for {peer_name} after disconnect");
                break;
            }
            match self.add_remote(peer_id, peer_name, DisplayKind::Temporary, spec.width, spec.height, spec.hz, spec.dpi_percent) {
                Ok(info) => {
                    let mut entry = memory_entry_from_info(&info);
                    entry.saved_index = Some(idx);
                    snapshot.push(entry);
                    matched += 1;
                }
                Err(e) => {
                    log!("vdisplay: failed to restore remembered slot {idx} for {peer_name}: {e:#}");
                    first_err.get_or_insert_with(|| format!("{e:#}"));
                }
            }
        }
        let error = if matched < req.len() {
            if plan.skipped_due_to_limit > 0 && first_err.is_none() {
                Some(format!(
                    "{} {matched}/{}",
                    crate::i18n::tr("虚拟屏名额不足，已恢复", "Virtual display limit reached; restored"),
                    req.len(),
                ))
            } else if let Some(err) = first_err {
                Some(format!(
                    "{} {matched}/{} ({err})",
                    crate::i18n::tr("部分虚拟屏未能恢复，已恢复", "Restored"),
                    req.len(),
                ))
            } else {
                Some(format!(
                    "{} {matched}/{}",
                    crate::i18n::tr("已恢复虚拟屏", "Restored virtual displays"),
                    req.len(),
                ))
            }
        } else {
            None
        };
        RestoreOutcome { snapshot, error }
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
            // A reconnect may register before this idle notification acquires the display lock.
            if crate::host::peer_has_desktop(peer_id) { return; }
            let deadline = Instant::now() + TEMP_GRACE_DURATION;
            let mut st = self.inner.state.lock().unwrap();
            for d in &mut st.displays {
                if d.kind != DisplayKind::Persistent && d.expires_at.is_none()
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

    /// Recovery can postpone expiry for more than just the privacy owner.
    pub(crate) fn resume_idle_expiry(&self) {
        let owners = {
            let st = self.inner.state.lock().unwrap();
            st.displays.iter().filter_map(|d| match &d.source {
                DisplaySource::Remote { peer_id, .. }
                    if d.kind != DisplayKind::Persistent && d.expires_at.is_none() => Some(peer_id.clone()),
                _ => None,
            }).collect::<std::collections::BTreeSet<_>>()
        };
        for peer in owners { self.on_peer_disconnected(&peer, &[]); }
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

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub snapshot: Vec<crate::proto::VdisplayMemoryEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct RestorePlan {
    existing: Vec<crate::proto::VdisplayMemoryEntry>,
    to_create: Vec<(u8, crate::proto::VdisplaySpec)>,
    skipped_due_to_limit: usize,
}

fn memory_entry_from_info(d: &VirtualDisplayInfo) -> crate::proto::VdisplayMemoryEntry {
    crate::proto::VdisplayMemoryEntry {
        id: d.id.clone(),
        spec: crate::proto::VdisplaySpec {
            width: d.width,
            height: d.height,
            hz: d.hz,
            dpi_percent: d.dpi_percent,
        },
        saved_index: None,
    }
}

fn plan_remote_restore(
    displays: &[VirtualDisplayInfo],
    peer_id: &str,
    requested: &[crate::proto::VdisplaySpec],
    max_total: usize,
) -> RestorePlan {
    let mut existing: Vec<crate::proto::VdisplayMemoryEntry> = displays
        .iter()
        .filter(|d| {
            d.kind == DisplayKind::Temporary
                && matches!(&d.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
        })
        .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
        .map(memory_entry_from_info)
        .collect();
    let req = &requested[..requested.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
    let mut matched_req = vec![false; req.len()];

    // Pass 1: exact (w, h, hz, dpi_percent) match.
    for (i, want) in req.iter().enumerate() {
        if let Some(entry) = existing.iter_mut().find(|e| e.saved_index.is_none() && e.spec == *want) {
            entry.saved_index = Some(i as u8);
            matched_req[i] = true;
        }
    }
    // Pass 2: fallback (w, h, hz) match when Windows clamped the requested DPI.
    for (i, want) in req.iter().enumerate() {
        if matched_req[i] {
            continue;
        }
        if let Some(entry) = existing.iter_mut().find(|e| {
            e.saved_index.is_none()
                && e.spec.width == want.width
                && e.spec.height == want.height
                && e.spec.hz == want.hz
        }) {
            entry.saved_index = Some(i as u8);
            matched_req[i] = true;
        }
    }

    let free_slots = max_total.saturating_sub(displays.len());
    let mut to_create = Vec::new();
    let mut skipped_due_to_limit = 0;
    for (i, want) in req.iter().enumerate() {
        if matched_req[i] {
            continue;
        }
        if to_create.len() < free_slots {
            to_create.push((i as u8, *want));
        } else {
            skipped_due_to_limit += 1;
        }
    }
    RestorePlan { existing, to_create, skipped_due_to_limit }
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
    closing: &[(GUID, Option<Arc<CloseLayout>>)],
) -> ReconcilePlan {
    let mut plan = ReconcilePlan::default();
    let mut live_slots: Vec<u8> = Vec::new();
    let mut live_persistent_slots: Vec<u8> = Vec::new();

    for d in displays {
        if closing.iter().any(|c| c.0 == d.guid) {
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

fn close_privacy_temporary_inner(
    state: &Mutex<State>,
    path: &Path,
    id: &str,
    remove: impl FnOnce(&VirtualDisplayInfo) -> Result<()>,
    mut confirm: impl FnMut(&VirtualDisplayInfo) -> Result<()>,
    mut notify: impl FnMut(),
) -> Result<()> {
    let item = state.lock().unwrap().displays.iter()
        .find(|d| d.id.eq_ignore_ascii_case(id)).cloned();
    let Some(item) = item else { return Ok(()) };
    if item.kind != DisplayKind::Temporary { bail!("拒绝移除非临时隐私屏: {id}"); }
    match close_live_display(state, path, id, remove, |d| confirm(d), || notify()) {
        Ok(_) => {
            log!("vdisplay: closed temporary privacy display {}", item.id);
            Ok(())
        }
        Err(e) => {
            if confirm(&item).is_ok() {
                {
                    let mut st = state.lock().unwrap();
                    st.displays.retain(|d| d.id != item.id);
                    st.closing.retain(|c| c.0 != item.guid);
                }
                notify();
                log!("vdisplay: pruned dead temporary privacy display {} after driver error: {e:#}", item.id);
                return Ok(());
            }
            Err(e)
        }
    }
}

/// Caller holds op_lock; never hold the state mutex across the driver call or notification.
fn close_live_display(
    state: &Mutex<State>, path: &Path, id: &str,
    remove: impl FnOnce(&VirtualDisplayInfo) -> Result<()>,
    confirm: impl FnOnce(&VirtualDisplayInfo) -> Result<()>, notify: impl FnOnce(),
) -> Result<VirtualDisplayInfo> {
    close_live_display_if_present(state, path, id, remove, confirm, notify)?
        .with_context(|| format!("虚拟屏不存在: {id}"))
}

/// Idempotent variant of `close_live_display`: returns `Ok(None)` when `id` is already absent.
/// Caller holds op_lock; never hold the state mutex across the driver call or notification.
fn close_live_display_if_present(
    state: &Mutex<State>, path: &Path, id: &str,
    remove: impl FnOnce(&VirtualDisplayInfo) -> Result<()>,
    confirm: impl FnOnce(&VirtualDisplayInfo) -> Result<()>, notify: impl FnOnce(),
) -> Result<Option<VirtualDisplayInfo>> {
    let (item, accepted) = {
        let st = state.lock().unwrap();
        let Some(d) = st.displays.iter().find(|d| d.id.eq_ignore_ascii_case(id)) else {
            return Ok(None);
        };
        (d.clone(), st.closing.iter().any(|c| c.0 == d.guid))
    };
    if !accepted {
        remove(&item)?;
        let mut st = state.lock().unwrap();
        if !st.closing.iter().any(|c| c.0 == item.guid) { st.closing.push((item.guid, None)); }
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
        st.closing.retain(|c| c.0 != item.guid);
    }
    notify();
    Ok(Some(item))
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

fn capture_icons_if_user_desktop() -> Option<crate::desktop_icons::Snapshot> {
    crate::desktop::user_desktop_shown()
        .then(crate::desktop_icons::capture)
        .flatten()
}

fn attach_sudo_display(
    managed: &[VirtualDisplayInfo],
    w: u16,
    h: u16,
    hz: u16,
    dpi_percent: u16,
    guid: GUID,
    allow_explicit_attach: bool,
    persist_topology: bool,
    pre_icons: Option<Option<crate::desktop_icons::Snapshot>>,
    attach_guard: Option<&mut AttachGuard<'_>>,
) -> Result<AttachedDisplay> {
    // In service mode (SYSTEM), attach this thread to the active input desktop
    // (Default or Winlogon) so SetDisplayConfig / ChangeDisplaySettingsExW succeed
    // even on the login or lock screen.
    let _ = crate::desktop::follow();
    // A failed CCD read is not a headless desktop. Do not touch the driver
    // until we know which connected outputs this transaction must preserve.
    let (before, retained) = snapshot_active_displays(managed, !persist_topology)?;
    let icon_snap = if before.is_empty() {
        None
    } else {
        pre_icons.unwrap_or_else(capture_icons_if_user_desktop)
    };
    crate::host::before_display_driver_write();
    let out = sudo_add_display(w as u32, h as u32, hz as u32, guid)?;
    let mut expected = retained.clone();
    let vdisp_key = TargetKey::from_parts(out.adapter_luid, out.target_id);
    if let Some(guard) = attach_guard {
        guard.register_target(vdisp_key);
    }
    expected.push(RetainedOutput { key: vdisp_key, managed: true });
    // Ordinary add preserves new hot-plugs too; privacy never sponsors an unknown
    // output that Windows happened to wake during this transaction.
    let private_keep: Vec<_> = if persist_topology { Vec::new() } else { expected.iter().map(|d| d.key).collect() };

    let rollback = |mut e: anyhow::Error, undo_wake: bool| {
        if let Err(cleanup) = sudo_remove_display(guid)
            .and_then(|()| confirm_target_removed(out.adapter_luid, out.target_id)) {
            e = anyhow!("{e:#}; 未确认新虚拟屏已撤回 / Removal of the new virtual display was not confirmed: {cleanup:#}");
        }
        if undo_wake { let _ = turn_off_woken(&before, out.adapter_luid, out.target_id, persist_topology); }
        crate::desktop_icons::schedule_restore(icon_snap.clone());
        // Free the failed new slot first, then try to recover the surviving
        // originals without overwriting the user's saved Windows topology.
        if persist_topology && let Err(restore) = repair_and_confirm(&retained) {
            return anyhow!("{e:#}; 原显示器未能全部恢复 / Previous outputs not fully restored: {restore:#}");
        }
        e
    };
    let abort_attach = |e| rollback(e, false);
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
                None if !persist_topology => {
                    return Err(rollback(anyhow!("隐私屏开启期间未能激活新的虚拟屏（已跳过 Extend 以防唤醒物理屏）"), true));
                }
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
                            return Err(rollback(anyhow!("SudoVDA 虚拟屏未在系统显示路径中出现"), true));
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
        if persist_topology {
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
        } else if allow_explicit_attach {
            log!("vdisplay: target {} arrived cloned/unattached during privacy; retrying on free source without Extend", out.target_id);
            match retry_clone_on_free_source(&before, &out) {
                Ok(()) => { let _ = wait_for_extended_path(out.adapter_luid, out.target_id, Duration::from_secs(1)); }
                Err(e) => log!("vdisplay: target {}: free-source attach during privacy failed: {e:#}", out.target_id),
            }
        }
        let _ = sudo_ping();
    }
    if turn_off_woken(&before, out.adapter_luid, out.target_id, persist_topology) {
        let _ = sudo_ping();
    }
    if update_retained_outputs(&retained, true, &private_keep).map_err(&abort_attach)? {
        thread::sleep(Duration::from_millis(120));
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
        apply_layout_plan(&path.device_name, w as u32, h as u32, hz as u32, &plan, persist_topology)
            .map_err(&abort_attach)?;
        thread::sleep(Duration::from_millis(120));
        let _ = sudo_ping();
    }

    let settled = independent_target_path(out.adapter_luid, out.target_id)
        .ok_or_else(|| abort_attach(anyhow!("SudoVDA 虚拟屏未能保持独立扩展显示")))?;
    if restore_other_display_hz(&before, vdisp_key, &settled.device_name, persist_topology) {
        thread::sleep(Duration::from_millis(50));
        let _ = sudo_ping();
    }
    if dpi_percent > 0 {
        let snapped = snap_dpi(dpi_percent);
        match apply_monitor_dpi(settled.source_adapter_luid, settled.source_id, snapped, None) {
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

    confirm_retained_outputs(&expected).map_err(&abort_attach)?;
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
pub(crate) struct ActivePath {
    pub(crate) device_name: String,
    source_adapter_luid: LUID,
    adapter_luid: LUID,
    source_id: u32,
    target_id: u32,
}

impl ActivePath {
    pub(crate) fn unique<'a>(paths: &'a [Self], name: &str) -> Option<&'a Self> {
        let mut found = paths.iter().filter(|p| p.device_name.eq_ignore_ascii_case(name));
        let path = found.next()?;
        // DPI belongs to the source; cloned targets cannot be scaled independently.
        found.next().is_none().then_some(path)
    }

    pub(crate) fn physical_id(&self) -> Option<String> {
        use windows::Win32::Devices::Display::{DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME};
        let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: self.adapter_luid, id: self.target_id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } != ERROR_SUCCESS.0 as i32 { return None; }
        let n = info.monitorDevicePath.iter().position(|&c| c == 0)?;
        if n == 0 { return None; }
        let path = String::from_utf16(&info.monitorDevicePath[..n]).ok()?.to_ascii_lowercase();
        Some(format!("monitor-{}", crate::term::encode_hex_32(&Sha256::digest(path.as_bytes()).into())))
    }

    pub(crate) fn dpi(&self) -> Option<(u16, u16, u16)> {
        query_monitor_dpi_info(self.source_adapter_luid, self.source_id)
    }

    pub(crate) fn apply_dpi(&self, percent: u16, current: u16, physical_id: Option<&str>) -> Result<()> {
        let same_target = |p: &Self| p.source_id == self.source_id && same_luid(p.source_adapter_luid, self.source_adapter_luid)
            && TargetKey::from_path(p) == TargetKey::from_path(self)
            && physical_id.is_none_or(|id| p.physical_id().as_deref() == Some(id));
        let before = list_active_paths_result()?;
        if !Self::unique(&before, &self.device_name).is_some_and(same_target)
            || !set_monitor_dpi(self.source_adapter_luid, self.source_id, percent, Some(current)) {
            bail!("Cannot set {} to {percent}%", self.device_name);
        }
        let after = list_active_paths_result()?;
        if Self::unique(&after, &self.device_name).filter(|p| same_target(p))
            .and_then(Self::dpi).map(|i| i.0) != Some(percent) {
            bail!("Windows did not confirm {percent}% on {}", self.device_name);
        }
        Ok(())
    }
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

#[derive(Clone, Copy)]
struct RetainedOutput { key: TargetKey, managed: bool }

fn path_key(p: &DISPLAYCONFIG_PATH_INFO) -> TargetKey {
    TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id)
}

// Unplugging an *active* indirect monitor can make Windows recall a different saved
// monitor combination. Remove it from the current topology before the driver unplug.
// Never apply an empty topology, activate the global Extend preset, or save a preference.
struct CloseLayout {
    retained: Vec<RetainedOutput>,
    dormant: Vec<TargetKey>,
    detached: bool,
    private: bool,
}

impl CloseLayout {
    fn plan(all: &[DISPLAYCONFIG_PATH_INFO], target: TargetKey, managed: &[VirtualDisplayInfo], private: bool)
        -> Option<(Self, Vec<DISPLAYCONFIG_PATH_INFO>)>
    {
        let active = |p: &DISPLAYCONFIG_PATH_INFO| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0;
        let owned = |k| managed.iter().any(|d| TargetKey::from_parts(d.adapter_luid, d.target_id) == k);
        if !all.iter().any(|p| active(p) && path_key(p) == target) { return None; }
        let keep: Vec<_> = all.iter().copied().filter(|p| active(p) && path_key(p) != target && (!private || owned(path_key(p)))).collect();
        let retained: Vec<_> = keep.iter().filter_map(|p| {
            let key = path_key(p);
            let managed = owned(key);
            (managed || !crate::privacy::is_headless_placeholder_path(p)).then_some(RetainedOutput { key, managed })
        }).collect();
        if retained.is_empty() { return None; } // Last real display: let Windows provide its headless fallback.
        let mut dormant = Vec::new();
        for p in all {
            let k = path_key(p);
            if (!active(p) || private) && p.targetInfo.targetAvailable.as_bool() && k != target && !owned(k)
                && !keep.iter().any(|q| path_key(q) == k) && !dormant.contains(&k) {
                dormant.push(k);
            }
        }
        Some((Self { retained, dormant, detached: false, private }, keep))
    }

    fn prepare(item: &VirtualDisplayInfo, managed: &[VirtualDisplayInfo], private: bool) -> Result<Option<Self>> {
        let (all, mut modes, flags) = query_supplied_topology(QDC_ALL_PATHS)?;
        let Some((mut guard, keep)) = Self::plan(&all, TargetKey::from_parts(item.adapter_luid, item.target_id), managed, private)
            else { return Ok(None); };
        // Normal machines have no connected-but-disabled monitors to accidentally light.
        if !guard.dormant.is_empty() {
            normalize_topology_positions(&keep, &mut modes);
            let rc = unsafe { SetDisplayConfig(Some(&keep), Some(&modes), SDC_APPLY | flags) };
            guard.detached = rc == ERROR_SUCCESS.0 as i32;
            if !guard.detached { log!("vdisplay: targeted pre-detach unavailable ({rc}); checking layout after driver removal"); }
        }
        Ok(Some(guard))
    }

    fn finish(&self) -> Result<()> {
        // With no dormant connector this is just a survivor check. Otherwise account for
        // the asynchronous driver unplug even when pre-detach already removed the path.
        let mut settle = Instant::now() + Duration::from_millis(if self.dormant.is_empty() { 0 } else { 300 });
        let deadline = settle + Duration::from_millis(3000);
        let mut repairs = 0u8;
        loop {
            let (mut active, mut modes, flags) = query_supplied_topology(QDC_ONLY_ACTIVE_PATHS)?;
            if self.retained.iter().any(|k| !active.iter().any(|p| path_key(p) == k.key))
                && update_retained_outputs(&self.retained, true, &[])? {
                // A mutation invalidates this snapshot, including its mode indices.
                confirm_retained_outputs(&self.retained)?;
                repairs += 1;
                if repairs > 3 || Instant::now() >= deadline {
                    bail!("关闭虚拟屏后布局未稳定 / Display layout did not settle after close");
                }
                settle = Instant::now() + Duration::from_millis(200);
                continue;
            }
            if active.iter().any(|p| self.dormant.contains(&path_key(p))) {
                // Keep genuine hotplugs: only targets already attached *and inactive*
                // in the pre-close snapshot can be unwanted. Never disable the last display.
                if !active.iter().any(|p| self.retained.iter().any(|k| k.key == path_key(p))) {
                    bail!("关闭虚拟屏后，原显示器已不可用 / No previous display available after close");
                }
                if repairs >= 3 {
                    bail!("关闭虚拟屏后布局未稳定 / Display layout did not settle after close");
                }
                active.retain(|p| !self.dormant.contains(&path_key(p)));
                normalize_topology_positions(&active, &mut modes);
                let mut rc = unsafe { SetDisplayConfig(Some(&active), Some(&modes), SDC_APPLY | flags) };
                if rc != ERROR_SUCCESS.0 as i32 {
                    // Virtual-mode/VRR flags cannot always be combined with SDC_ALLOW_CHANGES or
                    // may be rejected after a topology shift; fall back to a plain active snapshot
                    // with SDC_ALLOW_CHANGES (same pattern as privacy::disable_physical_keep_virtual).
                    if let Ok((mut plain_active, mut plain_modes)) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS) {
                        plain_active.retain(|p| !self.dormant.contains(&path_key(p)));
                        if plain_active.iter().any(|p| self.retained.iter().any(|k| k.key == path_key(p))) {
                            normalize_topology_positions(&plain_active, &mut plain_modes);
                            let fallback_rc = unsafe {
                                SetDisplayConfig(
                                    Some(&plain_active),
                                    Some(&plain_modes),
                                    SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
                                )
                            };
                            if fallback_rc != ERROR_SUCCESS.0 as i32 {
                                log!("vdisplay: close-layout fallback failed (primary={rc}, fallback={fallback_rc})");
                            }
                            rc = fallback_rc;
                        }
                    }
                }
                if rc != ERROR_SUCCESS.0 as i32 { bail!("关闭虚拟屏后无法保留原布局 / Keep existing outputs after close: SetDisplayConfig={rc}"); }
                // Modeset succeeded; always observe the settled layout on the next iteration
                // rather than bailing immediately if SetDisplayConfig consumed the initial budget.
                repairs += 1;
                settle = Instant::now() + Duration::from_millis(200);
                continue;
            } else if Instant::now() >= settle {
                return confirm_retained_outputs(&self.retained);
            }
            if Instant::now() >= deadline {
                return confirm_retained_outputs(&self.retained);
            }
            thread::sleep(Duration::from_millis(75));
        }
    }
}

fn source_mode_index(p: &DISPLAYCONFIG_PATH_INFO) -> usize {
    let raw = unsafe { p.sourceInfo.Anonymous.modeInfoIdx };
    if (p.flags & windows::Win32::Graphics::Gdi::DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE) != 0 {
        (raw >> 16) as usize
    } else {
        raw as usize
    }
}

/// Ensure remaining active paths form a contiguous desktop with one source anchored at `(0, 0)`.
/// Dropping a primary or middle monitor (such as a woken physical screen under privacy mode)
/// otherwise leaves non-origin or disconnected `sourceMode.position`s, which `SetDisplayConfig`
/// rejects with `ERROR_INVALID_PARAMETER` (87).
fn normalize_topology_positions(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    modes: &mut [DISPLAYCONFIG_MODE_INFO],
) {
    let mut idxs: Vec<usize> = Vec::new();
    for p in paths {
        let idx = source_mode_index(p);
        if idx < modes.len()
            && modes[idx].infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            && !idxs.contains(&idx)
        {
            idxs.push(idx);
        }
    }
    if idxs.is_empty() {
        return;
    }
    let rect_of = |modes: &[DISPLAYCONFIG_MODE_INFO], idx: usize| -> (i32, i32, u32, u32) {
        let s = unsafe { modes[idx].Anonymous.sourceMode };
        (s.position.x, s.position.y, s.width, s.height)
    };
    let touch = |a: (i32, i32, u32, u32), b: (i32, i32, u32, u32)| -> bool {
        let (ax1, ay1, ax2, ay2) = (a.0 as i64, a.1 as i64, a.0 as i64 + a.2 as i64, a.1 as i64 + a.3 as i64);
        let (bx1, by1, bx2, by2) = (b.0 as i64, b.1 as i64, b.0 as i64 + b.2 as i64, b.1 as i64 + b.3 as i64);
        let x_overlap = ax1.max(bx1) < ax2.min(bx2);
        let y_overlap = ay1.max(by1) < ay2.min(by2);
        let x_touch = ax1.max(bx1) <= ax2.min(bx2);
        let y_touch = ay1.max(by1) <= ay2.min(by2);
        (x_touch && y_overlap) || (y_touch && x_overlap)
    };
    if idxs.len() > 1 {
        for _ in 0..idxs.len() {
            let mut comp = vec![false; idxs.len()];
            let mut stack = vec![0usize];
            comp[0] = true;
            while let Some(u) = stack.pop() {
                let ru = rect_of(modes, idxs[u]);
                for v in 0..idxs.len() {
                    if !comp[v] && touch(ru, rect_of(modes, idxs[v])) {
                        comp[v] = true;
                        stack.push(v);
                    }
                }
            }
            if comp.iter().all(|&c| c) {
                break;
            }
            let mut best: Option<(i64, usize, i32, i32)> = None;
            for u in 0..idxs.len() {
                if !comp[u] { continue; }
                let a = rect_of(modes, idxs[u]);
                let (ax1, ay1, ax2, ay2) = (a.0 as i64, a.1 as i64, a.0 as i64 + a.2 as i64, a.1 as i64 + a.3 as i64);
                for v in 0..idxs.len() {
                    if comp[v] { continue; }
                    let b = rect_of(modes, idxs[v]);
                    let (bx1, by1, bx2, by2) = (b.0 as i64, b.1 as i64, b.0 as i64 + b.2 as i64, b.1 as i64 + b.3 as i64);
                    let mut dx = if bx1 > ax2 { ax2 - bx1 } else if bx2 < ax1 { ax1 - bx2 } else { 0 };
                    let mut dy = if by1 > ay2 { ay2 - by1 } else if by2 < ay1 { ay1 - by2 } else { 0 };
                    let shifted = ((b.0 as i64 + dx) as i32, (b.1 as i64 + dy) as i32, b.2, b.3);
                    if !touch(a, shifted) {
                        if dx != 0 || ax1 == bx2 || ax2 == bx1 {
                            dy = ay1 - by1;
                        } else {
                            dx = ax1 - bx1;
                        }
                    }
                    let dist = dx.abs() + dy.abs();
                    if best.is_none_or(|(d, _, _, _)| dist < d) {
                        best = Some((dist, v, dx as i32, dy as i32));
                    }
                }
            }
            let Some((_, seed, dx, dy)) = best else { break; };
            let mut move_set = vec![false; idxs.len()];
            let mut mstack = vec![seed];
            move_set[seed] = true;
            while let Some(u) = mstack.pop() {
                let ru = rect_of(modes, idxs[u]);
                for v in 0..idxs.len() {
                    if !comp[v] && !move_set[v] && touch(ru, rect_of(modes, idxs[v])) {
                        move_set[v] = true;
                        mstack.push(v);
                    }
                }
            }
            for (i, &mv) in move_set.iter().enumerate() {
                if mv {
                    unsafe {
                        modes[idxs[i]].Anonymous.sourceMode.position.x += dx;
                        modes[idxs[i]].Anonymous.sourceMode.position.y += dy;
                    }
                }
            }
        }
    }
    let has_origin = idxs.iter().any(|&idx| {
        let p = unsafe { modes[idx].Anonymous.sourceMode.position };
        p.x == 0 && p.y == 0
    });
    if !has_origin {
        let anchor = unsafe { modes[idxs[0]].Anonymous.sourceMode.position };
        for &idx in &idxs {
            unsafe {
                modes[idx].Anonymous.sourceMode.position.x -= anchor.x;
                modes[idx].Anonymous.sourceMode.position.y -= anchor.y;
            }
        }
    }
}

fn snapshot_active_displays(managed: &[VirtualDisplayInfo], private: bool) -> Result<(Vec<BeforeDisplay>, Vec<RetainedOutput>)> {
    let (paths, _) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)?;
    let mut retained = Vec::new();
    for p in &paths {
        let key = TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id);
        let managed = managed.iter().any(|v| TargetKey::from_parts(v.adapter_luid, v.target_id) == key);
        // A lost privacy target can temporarily expose a physical fallback. Let
        // self-heal recreate the private screen, but never sponsor the fallback.
        if managed || (!private && !crate::privacy::is_headless_placeholder_path(p)) { retained.push(RetainedOutput { key, managed }); }
    }
    let named = named_active_paths(&paths);
    if retained.iter().any(|k| !named.iter().any(|p| TargetKey::from_path(p) == k.key)) {
        bail!("无法读取原显示器信息，未添加虚拟屏 / Cannot identify a connected display; no display was added");
    }
    let before = named.into_iter().map(|path| {
        let mode = query_display_mode(&path.device_name);
        BeforeDisplay { path, mode }
    }).collect();
    Ok((before, retained))
}

fn query_display_config_win32(
    flags: windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
) -> std::result::Result<
    (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>),
    (&'static str, windows::Win32::Foundation::WIN32_ERROR),
> {
    unsafe {
        for _ in 0..4 {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            let rc = GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count);
            if rc != ERROR_SUCCESS {
                return Err(("GetDisplayConfigBufferSizes", rc));
            }
            if path_count == 0 {
                return Ok((Vec::new(), Vec::new()));
            }
            // QueryDisplayConfig rejects a 0-element mode buffer with ERROR_INVALID_PARAMETER (87)
            // even on headless setups where inactive paths report 0 modes.
            let mode_alloc = mode_count.max(1);
            mode_count = mode_alloc;
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_alloc as usize];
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
                return Err(("QueryDisplayConfig", rc));
            }
        }
        Err(("QueryDisplayConfig", ERROR_INSUFFICIENT_BUFFER))
    }
}

fn query_display_config_raw(
    flags: windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    query_display_config_win32(flags).map_err(|(api, rc)| {
        if rc == ERROR_INSUFFICIENT_BUFFER {
            anyhow::anyhow!("{api} failed: ERROR_INSUFFICIENT_BUFFER after retries")
        } else {
            anyhow::anyhow!("{api} failed: {rc:?}")
        }
    })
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

fn supplied_topology_candidates(
    base_qdc: windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
) -> [(windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS, SET_DISPLAY_CONFIG_FLAGS); 3] {
    use windows::Win32::Devices::Display::{
        QDC_VIRTUAL_REFRESH_RATE_AWARE, SDC_VIRTUAL_MODE_AWARE, SDC_VIRTUAL_REFRESH_RATE_AWARE,
    };
    [
        (
            base_qdc | QDC_VIRTUAL_MODE_AWARE | QDC_VIRTUAL_REFRESH_RATE_AWARE,
            SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_VIRTUAL_MODE_AWARE | SDC_VIRTUAL_REFRESH_RATE_AWARE,
        ),
        (
            base_qdc | QDC_VIRTUAL_MODE_AWARE,
            SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_VIRTUAL_MODE_AWARE,
        ),
        (base_qdc, SDC_USE_SUPPLIED_DISPLAY_CONFIG),
    ]
}

fn query_supplied_topology_with<T>(
    base_qdc: windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
    mut query_fn: impl FnMut(
        windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
    ) -> std::result::Result<T, (&'static str, windows::Win32::Foundation::WIN32_ERROR)>,
) -> Result<(T, SET_DISPLAY_CONFIG_FLAGS)> {
    use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED};
    // Probe with the real QueryDisplayConfig call: GetDisplayConfigBufferSizes silently ignores
    // unrecognized modifier bits (e.g. Windows 11's QDC_VIRTUAL_REFRESH_RATE_AWARE on Windows 10),
    // which would otherwise cause QueryDisplayConfig to fail with ERROR_INVALID_PARAMETER (87).
    let candidates = supplied_topology_candidates(base_qdc);
    let mut last_err = None;
    for (idx, (qdc, sdc)) in candidates.into_iter().enumerate() {
        match query_fn(qdc) {
            Ok(data) => return Ok((data, sdc)),
            Err((api, rc))
                if idx + 1 < 3
                    && (rc == ERROR_INVALID_PARAMETER || rc == ERROR_NOT_SUPPORTED) =>
            {
                last_err = Some((api, rc));
            }
            Err((api, rc)) => {
                if rc == ERROR_INSUFFICIENT_BUFFER {
                    bail!("{api} failed: ERROR_INSUFFICIENT_BUFFER after retries");
                }
                bail!("{api} failed: {rc:?}");
            }
        }
    }
    let (api, rc) = last_err.unwrap();
    bail!("{api} failed: {rc:?}")
}

fn query_supplied_topology(
    base_qdc: windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>, SET_DISPLAY_CONFIG_FLAGS)> {
    let ((paths, modes), flags) = query_supplied_topology_with(base_qdc, query_display_config_win32)?;
    Ok((paths, modes, flags))
}

fn retry_clone_on_free_source(before: &[BeforeDisplay], out: &SudoAddOut) -> Result<()> {
    use windows::Win32::Devices::Display::SDC_VALIDATE;
    let (all, modes, flags) = query_supplied_topology(QDC_ALL_PATHS)?;
    let plan = free_source_plan(&all, &modes, before, out)?;
    let _ = sudo_ping();
    for (step, action) in [("validate", SDC_VALIDATE), ("apply", SDC_APPLY)] {
        let rc = unsafe { SetDisplayConfig(Some(&plan), Some(&modes), flags | action) };
        if rc != ERROR_SUCCESS.0 as i32 { bail!("temporary independent path {step} returned Windows {rc}"); }
    }
    log!("vdisplay: explicitly attached target {} on free source {}", out.target_id, plan.last().unwrap().sourceInfo.id);
    Ok(())
}

pub(crate) fn activate_inactive_target(adapter_luid: LUID, target_id: u32) -> bool {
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

/// Returns pre-attach display targets that were active `before` but are no longer
/// present in `current_active` (e.g. when Windows CCD applies a cached topology
/// that silently drops an existing physical display while adding a 2nd virtual display).
#[cfg(test)]
pub(crate) fn find_dropped_before_targets(
    before: &[TargetKey],
    current_active: &[TargetKey],
) -> Vec<TargetKey> {
    let mut dropped = Vec::new();
    for &k in before {
        if !current_active.contains(&k) && !dropped.contains(&k) {
            dropped.push(k);
        }
    }
    dropped
}

/// Builds a conflict-free CCD active path set that keeps currently active targets
/// in `keep_active_targets` (or all currently active targets when empty) and
/// re-activates each target in `dropped_targets` on an unused source ID.
pub(crate) fn build_restore_dropped_paths(
    all_paths: &[DISPLAYCONFIG_PATH_INFO],
    dropped_targets: &[TargetKey],
    keep_active_targets: &[TargetKey],
) -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    if dropped_targets.is_empty() {
        return None;
    }
    let mut result: Vec<DISPLAYCONFIG_PATH_INFO> = all_paths
        .iter()
        .copied()
        .filter(|p| {
            (p.flags & DISPLAYCONFIG_PATH_ACTIVE) != 0
                && (keep_active_targets.is_empty()
                    || keep_active_targets.contains(&TargetKey::from_parts(
                        p.targetInfo.adapterId,
                        p.targetInfo.id,
                    )))
        })
        .collect();
    let source = |p: &DISPLAYCONFIG_PATH_INFO| (p.sourceInfo.adapterId.LowPart, p.sourceInfo.adapterId.HighPart, p.sourceInfo.id);
    let key = |p: &DISPLAYCONFIG_PATH_INFO| TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id);
    let mut choices = Vec::new();
    for &k in dropped_targets {
        if result.iter().any(|p| key(p) == k) { continue; }
        choices.push(all_paths.iter().filter(|p| key(p) == k && p.flags & DISPLAYCONFIG_PATH_ACTIVE == 0
            && p.targetInfo.targetAvailable.as_bool() && !result.iter().any(|q| source(p) == source(q)))
            .map(|p| (source(p), *p)).collect::<Vec<_>>());
    }
    if choices.is_empty() { return None; }

    // Reassign a source if another target needs it. Returning a partial set would
    // let a successful SetDisplayConfig hide the fact that an old screen is dark.
    type Choice = ((u32, i32, u32), DISPLAYCONFIG_PATH_INFO);
    fn assign(i: usize, choices: &[Vec<Choice>], chosen: &mut [Option<Choice>], seen: &mut Vec<(u32, i32, u32)>) -> bool {
        for &c in &choices[i] {
            if seen.contains(&c.0) { continue; }
            seen.push(c.0);
            if let Some(j) = chosen.iter().position(|old| old.is_some_and(|v| v.0 == c.0))
                && !assign(j, choices, chosen, seen) { continue; }
            chosen[i] = Some(c);
            return true;
        }
        false
    }
    let mut chosen = vec![None; choices.len()];
    for i in 0..chosen.len() {
        if !assign(i, &choices, &mut chosen, &mut Vec::new()) { return None; }
    }
    for (_, mut p) in chosen.into_iter().flatten() {
        p.flags |= DISPLAYCONFIG_PATH_ACTIVE;
        p.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
        p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
        result.push(p);
    }
    Some(result)
}

fn missing_retained(before: &[RetainedOutput], all: &[DISPLAYCONFIG_PATH_INFO]) -> Vec<TargetKey> {
    before.iter().filter_map(|d| {
        let mut rows = all.iter().filter(|p| TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id) == d.key);
        if rows.clone().any(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0) { return None; }
        // Only a known physical target with explicit "unavailable" rows counts as
        // unplugged. A disappearing managed screen (or an unidentifiable target) is a failure.
        let unplugged = !d.managed && rows.clone().next().is_some() && rows.all(|p| !p.targetInfo.targetAvailable.as_bool());
        (!unplugged).then_some(d.key)
    }).collect()
}

// Fast path: one cheap active-path read. Look at all paths only to distinguish
// an inactive attached connector from a disconnected one, or build a repair.
fn update_retained_outputs(before: &[RetainedOutput], repair: bool, keep_active: &[TargetKey]) -> Result<bool> {
    if before.is_empty() { return Ok(false); }
    let (active, _) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS)?;
    if before.iter().all(|d| active.iter().any(|p|
        TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id) == d.key)) { return Ok(false); }
    let (all, modes) = query_display_config_raw(QDC_ALL_PATHS)?;
    let missing = missing_retained(before, &all);
    if missing.is_empty() { return Ok(false); }
    if !repair { bail!("原显示器未全部激活 / Previous outputs not all active: {missing:?}"); }
    let plan = build_restore_dropped_paths(&all, &missing, keep_active).ok_or_else(||
        anyhow!("无法同时恢复原显示器 / Cannot restore all previous outputs together: {missing:?}"))?;
    let rc = unsafe { SetDisplayConfig(Some(&plan), (!modes.is_empty()).then_some(modes.as_slice()),
        SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES) };
    if rc != ERROR_SUCCESS.0 as i32 { bail!("Restore previous outputs: SetDisplayConfig={rc}"); }
    Ok(true) // requested, not yet observed
}

fn confirm_retained_outputs(before: &[RetainedOutput]) -> Result<()> {
    let deadline = Instant::now() + Duration::from_millis(400);
    loop {
        match update_retained_outputs(before, false, &[]) {
            Ok(_) => return Ok(()),
            Err(e) if Instant::now() >= deadline => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(80)),
        }
    }
}

fn repair_and_confirm(before: &[RetainedOutput]) -> Result<()> {
    update_retained_outputs(before, true, &[])?;
    confirm_retained_outputs(before)
}

pub(crate) fn list_active_paths_result() -> Result<Vec<ActivePath>> {
    let (paths, _) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)?;
    Ok(named_active_paths(&paths))
}

fn named_active_paths(paths: &[DISPLAYCONFIG_PATH_INFO]) -> Vec<ActivePath> {
    unsafe {
        let mut out = Vec::with_capacity(paths.len());
        for p in paths {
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
        out
    }
}

pub(crate) fn list_active_paths() -> Vec<ActivePath> {
    list_active_paths_result().unwrap_or_default()
}

fn attaching_device_names_for(targets: &[TargetKey], active_paths: &[ActivePath]) -> Vec<String> {
    if targets.is_empty() {
        return Vec::new();
    }
    let mut names = Vec::new();
    for path in active_paths {
        let key = TargetKey::from_path(path);
        if targets.contains(&key)
            && !names
                .iter()
                .any(|n: &String| n.eq_ignore_ascii_case(&path.device_name))
        {
            names.push(path.device_name.clone());
        }
    }
    names
}

/// Turns off the screens that came on with the new display (`keep_*`) but were
/// off `before`: Windows gives a new monitor combination its default "extend
/// all", which also lights up screens the user turned off (ROG's own panel).
/// Preserves the pre-attach primary monitor and physical screen positions in the
/// same `SetDisplayConfig` call and saves the clean layout to Windows' database.
pub(crate) fn turn_off_woken_flags(persist_topology: bool) -> SET_DISPLAY_CONFIG_FLAGS {
    let base = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
    if persist_topology {
        base | SDC_SAVE_TO_DATABASE
    } else {
        base
    }
}

fn turn_off_woken(before: &[BeforeDisplay], keep_luid: LUID, keep_target: u32, persist_topology: bool) -> bool {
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

        let sdc_flags = turn_off_woken_flags(persist_topology);
        let mut rc = SetDisplayConfig(
            Some(&paths),
            Some(&modes),
            sdc_flags,
        );
        if rc != ERROR_SUCCESS.0 as i32 && restored_positions {
            log!(
                "vdisplay: position-preserving turn_off_woken returned {rc}; retrying with default positions"
            );
            rc = SetDisplayConfig(
                Some(&paths),
                Some(&orig_modes),
                sdc_flags,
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
    confirm_target_removed(item.adapter_luid, item.target_id)
}

fn confirm_target_removed(adapter: LUID, target: u32) -> Result<()> {
    wait_path_removed_with_ping(
        Duration::from_millis(1500),
        || {
            let (paths, _) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)?;
            Ok(raw_target_present(&paths, adapter, target))
        },
        || {
            let _ = sudo_ping();
        },
    )
}

fn raw_target_present(paths: &[DISPLAYCONFIG_PATH_INFO], luid: LUID, id: u32) -> bool {
    paths.iter().any(|p| p.targetInfo.id == id && same_luid(p.targetInfo.adapterId, luid))
}

#[cfg(test)]
fn wait_path_removed(timeout: Duration, present: impl FnMut() -> Result<bool>) -> Result<()> {
    wait_path_removed_with_ping(timeout, present, || {})
}

fn wait_path_removed_with_ping(
    timeout: Duration,
    mut present: impl FnMut() -> Result<bool>,
    mut ping: impl FnMut(),
) -> Result<()> {
    let deadline = Instant::now() + timeout;
    let mut last_ping = Instant::now();
    loop {
        let observed = present();
        if matches!(observed, Ok(false)) { return Ok(()) }
        if Instant::now() >= deadline {
            observed.context("无法确认虚拟屏是否关闭 / Could not query the active display topology")?;
            bail!("Windows 仍显示此虚拟屏处于活动状态 / Display is still active");
        }
        if last_ping.elapsed() >= Duration::from_millis(500) {
            ping();
            last_ping = Instant::now();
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
    pub(crate) restore_size: Option<(u32, u32)>,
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
                && br.right > br.left
                && br.bottom > br.top
            {
                *br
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
        .filter_map(|(name, cur, target)| {
            let cur_w = cur.right - cur.left;
            let cur_h = cur.bottom - cur.top;
            let tgt_w = target.right - target.left;
            let tgt_h = target.bottom - target.top;
            let size_drifted = tgt_w > 0 && tgt_h > 0 && (cur_w != tgt_w || cur_h != tgt_h);
            let pos_drifted = cur.left != target.left || cur.top != target.top;
            if !pos_drifted && !size_drifted {
                return None;
            }
            Some(DisplayMove {
                device_name: name.clone(),
                x: target.left,
                y: target.top,
                set_primary: target.left == 0 && target.top == 0,
                restore_size: size_drifted.then_some((tgt_w as u32, tgt_h as u32)),
            })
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
    // Win32 ChangeDisplaySettingsExW requires CDS_NORESET to be paired with CDS_UPDATEREGISTRY,
    // and staging the new primary (0, 0) first with explicit width/height avoids DISP_CHANGE_FAILED
    // on displays that were just re-activated via SetDisplayConfig without updating the GDI registry.
    let base_flags = CDS_UPDATEREGISTRY | CDS_NORESET;
    let mut ordered_moves: Vec<&DisplayMove> = plan.other_moves.iter().collect();
    ordered_moves.sort_by_key(|m| !m.set_primary);

    for mv in ordered_moves {
        let wide = HSTRING::from(mv.device_name.as_str());
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if !unsafe { EnumDisplaySettingsW(&wide, ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() {
            return Err(format!("EnumDisplaySettingsW({}) failed", mv.device_name));
        }
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if let Some((rw, rh)) = mv.restore_size {
            dm.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
            dm.dmPelsWidth = rw;
            dm.dmPelsHeight = rh;
        } else if dm.dmPelsWidth > 0 && dm.dmPelsHeight > 0 {
            dm.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
        } else {
            dm.dmFields = DM_POSITION;
        }
        dm.Anonymous1.Anonymous2.dmPosition = POINTL { x: mv.x, y: mv.y };
        let mut flags = base_flags;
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
        } else if dm.dmPelsWidth > 0 && dm.dmPelsHeight > 0 {
            dm.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
        } else {
            dm.dmFields = DM_POSITION;
        }
        dm.Anonymous1.Anonymous2.dmPosition = POINTL { x: vc.x, y: vc.y };
        let mut flags = base_flags;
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

pub(crate) fn patch_ccd_modes_for_layout(
    paths: &mut [DISPLAYCONFIG_PATH_INFO],
    modes: &mut [DISPLAYCONFIG_MODE_INFO],
    path_names: &[String],
    vdisp_name: &str,
    w: u32,
    h: u32,
    plan: &LayoutPlan,
) -> bool {
    let mut touched = false;
    let apply_for_name = |paths: &mut [DISPLAYCONFIG_PATH_INFO],
                          modes: &mut [DISPLAYCONFIG_MODE_INFO],
                          dev: &str,
                          x: i32,
                          y: i32,
                          size: Option<(u32, u32)>|
     -> bool {
        let mut hit = false;
        for (p, name) in paths.iter_mut().zip(path_names.iter()) {
            if !name.eq_ignore_ascii_case(dev) {
                continue;
            }
            let src_idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
            if src_idx >= modes.len() || modes[src_idx].infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                continue;
            }
            modes[src_idx].Anonymous.sourceMode.position = POINTL { x, y };
            if let Some((rw, rh)) = size {
                modes[src_idx].Anonymous.sourceMode.width = rw;
                modes[src_idx].Anonymous.sourceMode.height = rh;
                p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            }
            hit = true;
        }
        hit
    };

    for mv in &plan.other_moves {
        if apply_for_name(paths, modes, &mv.device_name, mv.x, mv.y, mv.restore_size) {
            touched = true;
        }
    }
    if let Some(vc) = &plan.vdisp_change {
        let size = vc.apply_mode.then_some((w, h));
        if apply_for_name(paths, modes, vdisp_name, vc.x, vc.y, size) {
            touched = true;
        }
    }
    touched
}

fn apply_layout_via_ccd(
    vdisp_name: &str,
    w: u32,
    h: u32,
    hz: u32,
    plan: &LayoutPlan,
    persist_topology: bool,
) -> Result<()> {
    let (mut paths, mut modes) = query_display_config_raw(QDC_ONLY_ACTIVE_PATHS)?;
    let path_names: Vec<String> = paths
        .iter()
        .map(|p| {
            let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                },
                ..Default::default()
            };
            let ok = unsafe { DisplayConfigGetDeviceInfo(&mut src_name.header) } == ERROR_SUCCESS.0 as i32;
            if ok {
                let end = src_name
                    .viewGdiDeviceName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(src_name.viewGdiDeviceName.len());
                String::from_utf16_lossy(&src_name.viewGdiDeviceName[..end])
            } else {
                String::new()
            }
        })
        .collect();
    if !patch_ccd_modes_for_layout(&mut paths, &mut modes, &path_names, vdisp_name, w, h, plan) {
        bail!("SetDisplayConfig layout patch matched no active displays");
    }
    let flags = turn_off_woken_flags(persist_topology);
    let rc = unsafe { SetDisplayConfig(Some(&paths), Some(&modes), flags) };
    if rc != ERROR_SUCCESS.0 as i32 {
        bail!("SetDisplayConfig layout commit failed: {rc}");
    }
    if plan.vdisp_change.as_ref().is_some_and(|v| v.apply_mode) && hz > 0 {
        let wide = HSTRING::from(vdisp_name);
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if unsafe { EnumDisplaySettingsW(&wide, ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool()
            && dm.dmDisplayFrequency != hz
        {
            dm.dmSize = size_of::<DEVMODEW>() as u16;
            dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
            dm.dmPelsWidth = w;
            dm.dmPelsHeight = h;
            dm.dmDisplayFrequency = hz;
            let f = if persist_topology { CDS_UPDATEREGISTRY } else { CDS_TYPE(0) };
            let r = unsafe { ChangeDisplaySettingsExW(&wide, Some(&dm), None, f, None) };
            if r != DISP_CHANGE_SUCCESSFUL {
                log!("vdisplay: post-CCD refresh rate set {w}x{h}@{hz} on {vdisp_name} returned {r:?}");
            }
        }
    }
    Ok(())
}

fn apply_layout_plan(vdisp_name: &str, w: u32, h: u32, hz: u32, plan: &LayoutPlan, persist_topology: bool) -> Result<()> {
    if !persist_topology {
        return apply_layout_via_ccd(vdisp_name, w, h, hz, plan, false);
    }
    let gdi_res = match stage_and_commit_layout(vdisp_name, w, h, hz, plan, true) {
        Ok(()) => Ok(()),
        Err(first_err) if plan.vdisp_change.as_ref().is_some_and(|v| v.apply_mode) => {
            stage_and_commit_layout(vdisp_name, w, h, hz, plan, false).map_err(|retry_err| {
                format!("ChangeDisplaySettingsExW({vdisp_name} {w}x{h}@{hz}) failed: {first_err}; retry: {retry_err}")
            })
        }
        Err(first_err) => Err(format!("ChangeDisplaySettingsExW({vdisp_name}) failed: {first_err}")),
    };
    match gdi_res {
        Ok(()) => Ok(()),
        Err(gdi_err) => {
            log!("vdisplay: {gdi_err}; falling back to atomic SetDisplayConfig layout commit");
            apply_layout_via_ccd(vdisp_name, w, h, hz, plan, true)
                .with_context(|| format!("{gdi_err}; CCD fallback also failed"))
        }
    }
}

/// Returns `(device_name, target_hz)` for pre-attach displays whose actual
/// refresh rate drifted (for example `180Hz -> 60Hz` or `180Hz -> 120Hz`) when
/// Windows CCD loaded a cached topology for the newly added virtual display.
pub(crate) fn plan_other_hz_restores(
    before: &[(TargetKey, u32)],
    current_others: &[(TargetKey, String, u32)],
) -> Vec<(String, u32)> {
    let mut restores = Vec::new();
    for (key, name, cur_hz) in current_others {
        let Some(&(_, before_hz)) = before.iter().find(|(bk, _)| bk == key) else {
            continue;
        };
        if before_hz <= 1 {
            continue;
        }
        let same = *cur_hz == before_hz
            || (*cur_hz > 1
                && crate::monitors::normalize_refresh_hz(*cur_hz)
                    == crate::monitors::normalize_refresh_hz(before_hz));
        if !same {
            restores.push((name.clone(), before_hz));
        }
    }
    restores
}

fn restore_other_display_hz(
    before: &[BeforeDisplay],
    exclude_key: TargetKey,
    exclude_name: &str,
    persist_topology: bool,
) -> bool {
    let before_hz: Vec<(TargetKey, u32)> = before
        .iter()
        .filter_map(|b| b.mode.map(|m| (TargetKey::from_path(&b.path), m.hz)))
        .collect();
    if before_hz.is_empty() {
        return false;
    }
    let mut current_others: Vec<(TargetKey, String, u32)> = Vec::new();
    for p in list_active_paths() {
        let key = TargetKey::from_path(&p);
        if key == exclude_key || p.device_name.eq_ignore_ascii_case(exclude_name) {
            continue;
        }
        let Some(m) = query_display_mode(&p.device_name) else {
            continue;
        };
        if current_others
            .iter()
            .any(|(_, name, _)| name.eq_ignore_ascii_case(&p.device_name))
        {
            continue;
        }
        current_others.push((key, p.device_name, m.hz));
    }
    let restores = plan_other_hz_restores(&before_hz, &current_others);
    if restores.is_empty() {
        return false;
    }
    let flags = if persist_topology { CDS_UPDATEREGISTRY } else { CDS_TYPE(0) };
    let mut changed = false;
    for (dev_name, target_hz) in restores {
        let wide = HSTRING::from(dev_name.as_str());
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if !unsafe { EnumDisplaySettingsW(&wide, ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() {
            continue;
        }
        let prev_hz = dm.dmDisplayFrequency;
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        dm.dmDisplayFrequency = target_hz;
        let r = unsafe { ChangeDisplaySettingsExW(&wide, Some(&dm), None, flags, None) };
        if r == DISP_CHANGE_SUCCESSFUL {
            log!(
                "vdisplay: restored pre-attach refresh rate on {dev_name}: {prev_hz}Hz -> {target_hz}Hz"
            );
            changed = true;
        } else {
            log!(
                "vdisplay: restoring pre-attach refresh rate {target_hz}Hz on {dev_name} (was {prev_hz}Hz) returned {r:?}"
            );
        }
    }
    changed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DpiApply {
    Unchanged,
    Applied,
    Failed,
}

fn dpi_percent_from_rel(min_scale_rel: i32, cur_scale_rel: i32) -> Option<u16> {
    let recommended_idx = min_scale_rel.checked_neg()?;
    let cur_idx = recommended_idx.checked_add(cur_scale_rel)?;
    usize::try_from(cur_idx).ok().and_then(|i| DPI_SCALE_STEPS.get(i).copied())
}

/// Queries the current per-monitor DPI scaling percentage (e.g. `100`, `125`, `150`, `175`)
/// for a display source via `DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE`.
pub(crate) fn query_monitor_dpi(adapter_luid: LUID, source_id: u32) -> Option<u16> {
    query_monitor_dpi_info(adapter_luid, source_id).map(|info| info.0)
}

pub(crate) fn query_monitor_dpi_info(adapter_luid: LUID, source_id: u32) -> Option<(u16, u16, u16)> {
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
    let (min, cur, max) = (get_pkt.min_scale_rel, get_pkt.cur_scale_rel, get_pkt.max_scale_rel);
    if min > 0 || !(min..=max).contains(&cur) { return None; }
    let max_idx = max.checked_sub(min)? as usize;
    Some((dpi_percent_from_rel(min, cur)?, DPI_SCALE_STEPS[0], DPI_SCALE_STEPS[max_idx.min(DPI_SCALE_STEPS.len() - 1)]))
}

/// With an observed scale, restore exactly, without clamping or changing a source
/// that no longer reports that scale. New-display preferences may snap to a valid step.
pub(crate) fn set_monitor_dpi(adapter_luid: LUID, source_id: u32, target_percent: u16, exact_from: Option<u16>) -> bool {
    let target = if exact_from.is_some() { target_percent } else { snap_dpi(target_percent) };
    target_percent != 0 && apply_monitor_dpi(adapter_luid, source_id, target, exact_from) != DpiApply::Failed
}

fn compute_dpi_scale_rel(
    min_scale_rel: i32,
    cur_scale_rel: i32,
    max_scale_rel: i32,
    target_percent: u16,
    exact_from: Option<u16>,
) -> Option<(i32, bool)> {
    if min_scale_rel > max_scale_rel { return None; }
    let recommended_idx = min_scale_rel.checked_neg()?;
    let target_idx = DPI_SCALE_STEPS
        .iter()
        .position(|&v| v == target_percent)
        .map(|i| i as i32)?;
    let requested = target_idx.checked_sub(recommended_idx)?;
    // Restoring a user's existing scale must not clamp it to a *different* value,
    // or overwrite a change that happened since we measured it.
    if let Some(observed) = exact_from
        && (dpi_percent_from_rel(min_scale_rel, cur_scale_rel) != Some(observed)
            || !(min_scale_rel..=max_scale_rel).contains(&requested))
    { return None; }
    let rel = requested.clamp(min_scale_rel, max_scale_rel);
    Some((rel, rel != cur_scale_rel))
}

/// Immediately sets per-monitor DPI scaling (`target_percent` in `DPI_SCALE_STEPS`)
/// using Windows' `DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE` packet. Skips the
/// write when the monitor is already at the requested scale.
fn apply_monitor_dpi(adapter_luid: LUID, source_id: u32, target_percent: u16, exact_from: Option<u16>) -> DpiApply {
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
        exact_from,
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
            state: Mutex::new(State { displays: vec![display], closing: vec![], attaching_count: 0, attaching_targets: vec![], config: Default::default(),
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

        mgr.on_peer_connected("peer");
        mgr.on_peer_disconnected("peer", &["test-display".into()]);
        assert_eq!(mgr.inner.state.lock().unwrap().displays[0].expires_at, None);
        mgr.resume_idle_expiry();
        let resumed = mgr.inner.state.lock().unwrap().displays[0].expires_at.unwrap();
        mgr.resume_idle_expiry();
        assert_eq!(mgr.inner.state.lock().unwrap().displays[0].expires_at, Some(resumed));
        mgr.on_peer_connected("peer");
        mgr.close_if_grace_expired("test-display", resumed).unwrap();
        assert_eq!(mgr.inner.state.lock().unwrap().displays[0].expires_at, None);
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
        let state = Mutex::new(State { displays: vec![info.clone()], closing: vec![], attaching_count: 0, attaching_targets: vec![],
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
            assert_eq!(st.closing.iter().map(|c| c.0).collect::<Vec<_>>(), [info.guid]);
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
        let state = Mutex::new(State { displays: vec![info.clone()], closing: vec![], attaching_count: 0, attaching_targets: vec![], config: PersistentConfig::default(),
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
            assert_eq!(state.try_lock().unwrap().closing.iter().map(|c| c.0).collect::<Vec<_>>(), [info.guid]);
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
    fn privacy_temporary_close_prunes_dead_ghost_only_when_ccd_confirms_absent() {
        let dir = std::env::temp_dir().join(format!("rc-vdisp-temp-close-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vdisplays.txt");
        let info = VirtualDisplayInfo {
            slot: 1, id: "temp-1".into(), guid: GUID::from_u128(11), device_name: "DISPLAY9".into(),
            adapter_luid: LUID::default(), target_id: 9, width: 1920, height: 1080, hz: 60,
            dpi_percent: 100, kind: DisplayKind::Temporary, source: DisplaySource::Remote { peer_id: "p1".into(), peer_name: "P1".into() },
            peer_slot: 0, expires_at: None,
        };
        let state = Mutex::new(State {
            displays: vec![info.clone()], closing: vec![], attaching_count: 0, attaching_targets: vec![], config: PersistentConfig::default(),
            driver_override: None, driver_probe_cache: None,
        });
        let notified = std::cell::Cell::new(0);
        // 1. Driver error while CCD still reports display active -> error preserved, record kept.
        let err = close_privacy_temporary_inner(
            &state, &path, "temp-1",
            |_| bail!("driver crashed 0x8007050B"),
            |_| bail!("still active in CCD"),
            || notified.set(notified.get() + 1),
        ).unwrap_err();
        assert!(err.to_string().contains("0x8007050B"));
        assert_eq!(state.lock().unwrap().displays.len(), 1);
        assert_eq!(notified.get(), 0);

        // 2. Driver error when CCD confirms virtual display is already gone -> dead ghost pruned, Ok(()).
        close_privacy_temporary_inner(
            &state, &path, "temp-1",
            |_| bail!("driver crashed 0x8007050B"),
            |_| Ok(()),
            || notified.set(notified.get() + 1),
        ).unwrap();
        assert!(state.lock().unwrap().displays.is_empty());
        assert_eq!(notified.get(), 1);
        let _ = std::fs::remove_dir_all(&dir);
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
            attaching_count: 0,
            attaching_targets: Vec::new(),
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
    fn plan_remote_restore_fills_missing_slots_and_respects_cap() {
        let mk = |slot: u8, id: &str, kind: DisplayKind, source: DisplaySource, w: u16, h: u16, hz: u16, dpi: u16| VirtualDisplayInfo {
            slot,
            id: id.into(),
            guid: GUID::from_u128(slot as u128),
            device_name: format!(r"\\.\DISPLAY{slot}"),
            adapter_luid: LUID::default(),
            target_id: slot as u32,
            width: w,
            height: h,
            hz,
            dpi_percent: dpi,
            kind,
            source,
            peer_slot: slot.saturating_sub(1),
            expires_at: None,
        };
        let peer_a = || DisplaySource::Remote { peer_id: "peer-a".into(), peer_name: "A".into() };
        let peer_b = || DisplaySource::Remote { peer_id: "peer-b".into(), peer_name: "B".into() };
        let spec_a = crate::proto::VdisplaySpec { width: 2560, height: 1440, hz: 120, dpi_percent: 125 };
        let spec_b = crate::proto::VdisplaySpec { width: 1920, height: 1080, hz: 60, dpi_percent: 100 };
        let spec_c = crate::proto::VdisplaySpec { width: 1280, height: 720, hz: 60, dpi_percent: 100 };

        // 2 alive (one with clamped DPI 100 vs saved 125) out of 3 remembered -> only create the 3rd.
        let displays = vec![
            mk(1, "d1", DisplayKind::Temporary, peer_a(), 2560, 1440, 120, 100),
            mk(2, "d2", DisplayKind::Temporary, peer_a(), 1920, 1080, 60, 100),
        ];
        let plan = plan_remote_restore(&displays, "peer-a", &[spec_a, spec_b, spec_c], MAX_VIRTUAL_DISPLAYS);
        assert_eq!(plan.existing.len(), 2);
        assert_eq!(plan.existing[0].saved_index, Some(0));
        assert_eq!(plan.existing[1].saved_index, Some(1));
        assert_eq!(plan.to_create, vec![(2, spec_c)]);
        assert_eq!(plan.skipped_due_to_limit, 0);

        // Host-wide cap: 2 persistent + 1 other peer = 3 occupied -> only 1 free slot, never evict.
        let busy = vec![
            mk(1, "p1", DisplayKind::Persistent, DisplaySource::Local, 1920, 1080, 60, 100),
            mk(2, "p2", DisplayKind::Persistent, DisplaySource::Local, 1920, 1080, 60, 100),
            mk(3, "b1", DisplayKind::Temporary, peer_b(), 1920, 1080, 60, 100),
        ];
        let plan = plan_remote_restore(&busy, "peer-a", &[spec_a, spec_b, spec_c], MAX_VIRTUAL_DISPLAYS);
        assert!(plan.existing.is_empty());
        assert_eq!(plan.to_create, vec![(0, spec_a)]);
        assert_eq!(plan.skipped_due_to_limit, 2);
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
        assert_eq!(compute_dpi_scale_rel(0, 0, 4, 100, None), Some((0, false)));
        // Asking for 150% (index 2) needs change to rel=2.
        assert_eq!(compute_dpi_scale_rel(0, 0, 4, 150, None), Some((2, true)));
        // Recommended 150% (min=-2), currently 100% (cur=-2): asking for 100% is a no-op.
        assert_eq!(compute_dpi_scale_rel(-2, -2, 2, 100, None), Some((-2, false)));
        // Recommended 150% (min=-2), currently 150% (cur=0): asking for 100% changes to -2.
        assert_eq!(compute_dpi_scale_rel(-2, 0, 2, 100, None), Some((-2, true)));
        // Clamped to max_scale_rel and compared against cur_scale_rel.
        assert_eq!(compute_dpi_scale_rel(0, 2, 2, 300, None), Some((2, false)));
        // Invalid step returns None.
        assert_eq!(compute_dpi_scale_rel(0, 0, 4, 110, None), None);
        assert_eq!(snap_dpi(500), 500);
    }

    #[test]
    fn restore_reused_virtual_dpi_is_exact_and_preserves_later_edits() {
        // Before the switch this screen was at 125%; Windows then reported 225%.
        assert_eq!(compute_dpi_scale_rel(-3, 2, 3, 125, Some(225)), Some((-2, true)));
        assert_eq!(compute_dpi_scale_rel(-3, -2, 3, 125, Some(225)), None);
        // A different device limit must never turn a request to restore 350% into 150%.
        assert_eq!(compute_dpi_scale_rel(0, 0, 2, 350, Some(100)), None);
        assert_eq!(compute_dpi_scale_rel(0, 0, 8, 350, Some(100)), Some((8, true)));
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
                restore_size: None,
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
                restore_size: None,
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

    #[test]
    fn close_live_display_if_present_is_idempotent_after_completed_removal() {
        let dir = std::env::temp_dir().join(format!("rc-vdisp-idemp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vdisplays.txt");
        let info = VirtualDisplayInfo {
            slot: 2,
            id: "v2".into(),
            guid: GUID::from_u128(22),
            device_name: r"\\.\DISPLAY22".into(),
            adapter_luid: LUID::default(),
            target_id: 22,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
            kind: DisplayKind::Temporary,
            source: DisplaySource::Remote { peer_id: "p1".into(), peer_name: "P1".into() },
            peer_slot: 0,
            expires_at: None,
        };
        let state = Mutex::new(State {
            displays: vec![info.clone()],
            closing: vec![],
            attaching_count: 0,
            attaching_targets: vec![],
            config: PersistentConfig::default(),
            driver_override: None,
            driver_probe_cache: None,
        });
        let remove_calls = std::cell::Cell::new(0);
        let first = close_live_display_if_present(
            &state,
            &path,
            "v2",
            |_| {
                remove_calls.set(remove_calls.get() + 1);
                Ok(())
            },
            |_| Ok(()),
            || {},
        )
        .unwrap();
        assert_eq!(first.as_ref().map(|d| d.id.as_str()), Some("v2"));
        assert_eq!(remove_calls.get(), 1);
        assert!(state.lock().unwrap().displays.is_empty());

        let second = close_live_display_if_present(
            &state,
            &path,
            "v2",
            |_| panic!("second idempotent close must not call driver remove"),
            |_| panic!("second idempotent close must not call confirm"),
            || panic!("second idempotent close must not notify"),
        )
        .unwrap();
        assert!(second.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn close_layout_preserves_rog_outputs_and_excludes_hotplug_and_last_screen() {
        let path = |gpu, id, on, attached: bool| {
            let mut p = DISPLAYCONFIG_PATH_INFO::default();
            p.targetInfo.adapterId.LowPart = gpu;
            p.targetInfo.id = id;
            p.targetInfo.targetAvailable = attached.into();
            p.flags = if on { DISPLAYCONFIG_PATH_ACTIVE } else { 0 };
            p
        };
        // One physical and four virtual outputs; two dormant physical targets, an
        // alternate inactive route to the active output, and an unplugged connector.
        let all = [path(1, 44, true, true), path(2, 21, true, true), path(2, 18, true, true),
            path(2, 19, true, true), path(2, 20, true, true), path(1, 45, false, true),
            path(1, 46, false, true), path(1, 44, false, true), path(1, 47, false, false),
            path(1, 21, false, true)];
        let target = path_key(&all[1]);
        let (guard, keep) = CloseLayout::plan(&all, target, &[], false).unwrap();
        assert_eq!(keep.iter().map(path_key).collect::<Vec<_>>(), [all[0], all[2], all[3], all[4]].iter().map(path_key).collect::<Vec<_>>());
        assert_eq!(guard.dormant, [all[5], all[6], all[9]].iter().map(path_key).collect::<Vec<_>>());
        assert!(CloseLayout::plan(&all[1..2], target, &[], false).is_none());
        assert!(CloseLayout::plan(&[all[1], path(1, 4, true, false)], target, &[], false).is_none());
    }

    #[test]
    fn normalize_topology_positions_reanchors_origin_and_compacts_gap_for_virtual_and_plain_modes() {
        use windows::Win32::Graphics::Gdi::DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE;
        let make_mode = |x: i32, y: i32, w: u32, h: u32| {
            let mut m = DISPLAYCONFIG_MODE_INFO::default();
            m.infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
            m.Anonymous.sourceMode.width = w;
            m.Anonymous.sourceMode.height = h;
            m.Anonymous.sourceMode.position = POINTL { x, y };
            m
        };

        // Case 1: QDC_VIRTUAL_MODE_AWARE (sourceModeInfoIdx in high 16 bits); woken physical at (0,0)
        // was stripped, leaving virtual display at (2880, 0). Must re-anchor to (0, 0).
        let mut p_vma = DISPLAYCONFIG_PATH_INFO::default();
        p_vma.flags = DISPLAYCONFIG_PATH_ACTIVE | DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE;
        p_vma.sourceInfo.Anonymous.modeInfoIdx = (1u32 << 16) | 0x0003;
        let mut modes_vma = vec![make_mode(0, 0, 2880, 1800), make_mode(2880, 0, 2560, 1440)];
        normalize_topology_positions(&[p_vma], &mut modes_vma);
        assert_eq!(unsafe { modes_vma[1].Anonymous.sourceMode.position }, POINTL { x: 0, y: 0 });

        // Case 2: Plain modeInfoIdx; middle display stripped leaving a horizontal gap and no (0,0).
        let mut p1 = DISPLAYCONFIG_PATH_INFO::default();
        p1.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p1.sourceInfo.Anonymous.modeInfoIdx = 1;
        let mut p2 = DISPLAYCONFIG_PATH_INFO::default();
        p2.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p2.sourceInfo.Anonymous.modeInfoIdx = 2;
        let mut modes_plain = vec![
            make_mode(0, 0, 1920, 1080),
            make_mode(1920, 0, 2560, 1440),
            make_mode(6400, 0, 1920, 1080),
        ];
        normalize_topology_positions(&[p1, p2], &mut modes_plain);
        assert_eq!(unsafe { modes_plain[1].Anonymous.sourceMode.position }, POINTL { x: 0, y: 0 });
        assert_eq!(unsafe { modes_plain[2].Anonymous.sourceMode.position }, POINTL { x: 2560, y: 0 });

        // Case 3: Corner-only touching monitors must align to share a positive-length edge.
        let mut modes_corner = vec![
            make_mode(0, 0, 1920, 1080),
            make_mode(0, 0, 1920, 1080),
            make_mode(1920, 1080, 1920, 1080),
        ];
        normalize_topology_positions(&[p1, p2], &mut modes_corner);
        assert_eq!(unsafe { modes_corner[1].Anonymous.sourceMode.position }, POINTL { x: 0, y: 0 });
        assert_eq!(unsafe { modes_corner[2].Anonymous.sourceMode.position }, POINTL { x: 1920, y: 0 });
    }

    #[test]
    fn query_supplied_topology_degrades_cleanly_on_win10_flag_rejection() {
        use windows::Win32::{
            Devices::Display::{
                QDC_VIRTUAL_REFRESH_RATE_AWARE, SDC_VIRTUAL_MODE_AWARE,
                SDC_VIRTUAL_REFRESH_RATE_AWARE,
            },
            Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED},
        };

        // Win10: QDC_VIRTUAL_REFRESH_RATE_AWARE is rejected by QueryDisplayConfig with 87.
        let mut seen = Vec::new();
        let (tag, flags) = query_supplied_topology_with(QDC_ALL_PATHS, |qdc| {
            seen.push(qdc);
            if (qdc.0 & QDC_VIRTUAL_REFRESH_RATE_AWARE.0) != 0 {
                Err(("QueryDisplayConfig", ERROR_INVALID_PARAMETER))
            } else {
                Ok("win10-vma")
            }
        })
        .unwrap();
        assert_eq!(tag, "win10-vma");
        assert_eq!(flags, SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_VIRTUAL_MODE_AWARE);
        assert_eq!(
            seen,
            vec![
                QDC_ALL_PATHS | QDC_VIRTUAL_MODE_AWARE | QDC_VIRTUAL_REFRESH_RATE_AWARE,
                QDC_ALL_PATHS | QDC_VIRTUAL_MODE_AWARE,
            ]
        );

        // Deeper fallback: both modifier flags rejected -> falls back to plain base_qdc.
        let mut seen_plain = Vec::new();
        let (tag, flags) = query_supplied_topology_with(QDC_ONLY_ACTIVE_PATHS, |qdc| {
            seen_plain.push(qdc);
            if qdc != QDC_ONLY_ACTIVE_PATHS {
                Err(("QueryDisplayConfig", ERROR_NOT_SUPPORTED))
            } else {
                Ok("plain")
            }
        })
        .unwrap();
        assert_eq!(tag, "plain");
        assert_eq!(flags, SDC_USE_SUPPLIED_DISPLAY_CONFIG);
        assert_eq!(seen_plain.len(), 3);

        // Win11: succeeds on the first attempt with full VRR flags.
        let mut win11_calls = 0;
        let (tag, flags) = query_supplied_topology_with(QDC_ALL_PATHS, |_| {
            win11_calls += 1;
            Ok("win11-vrr")
        })
        .unwrap();
        assert_eq!(tag, "win11-vrr");
        assert_eq!(
            flags,
            SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_VIRTUAL_MODE_AWARE | SDC_VIRTUAL_REFRESH_RATE_AWARE
        );
        assert_eq!(win11_calls, 1);

        // Non-flag error (e.g. ERROR_ACCESS_DENIED) must fail immediately without downgrading.
        let mut err_calls = 0;
        let err = query_supplied_topology_with::<()>(QDC_ALL_PATHS, |_| {
            err_calls += 1;
            Err(("QueryDisplayConfig", ERROR_ACCESS_DENIED))
        })
        .unwrap_err();
        assert_eq!(err_calls, 1);
        assert!(format!("{err:#}").contains("QueryDisplayConfig failed"));
    }

    #[test]
    fn find_dropped_before_targets_and_build_restore_paths_reattaches_vanished_physical() {
        let phys_luid = LUID { LowPart: 10, HighPart: 0 };
        let virt_luid = LUID { LowPart: 99, HighPart: 0 };
        let phys_rog = TargetKey::from_parts(phys_luid, 300);
        let v1 = TargetKey::from_parts(virt_luid, 1);
        let v2 = TargetKey::from_parts(virt_luid, 2);

        let before = vec![phys_rog, v1];
        let current_active = vec![v1, v2];
        let dropped = find_dropped_before_targets(&before, &current_active);
        assert_eq!(dropped, vec![phys_rog]);

        let mk_path = |adapter: LUID, source_id: u32, target_id: u32, active: bool, available: bool| {
            let mut p = DISPLAYCONFIG_PATH_INFO::default();
            p.sourceInfo.adapterId = adapter;
            p.sourceInfo.id = source_id;
            p.sourceInfo.Anonymous.modeInfoIdx = 0;
            p.targetInfo.adapterId = adapter;
            p.targetInfo.id = target_id;
            p.targetInfo.Anonymous.modeInfoIdx = 1;
            p.targetInfo.targetAvailable = available.into();
            if active {
                p.flags = DISPLAYCONFIG_PATH_ACTIVE;
            }
            p
        };

        let all_paths = vec![
            mk_path(phys_luid, 0, 300, false, true),
            mk_path(phys_luid, 1, 300, false, true),
            mk_path(virt_luid, 0, 1, true, true),
            mk_path(virt_luid, 1, 2, true, true),
        ];
        // Both connectors still exist, but only one can use the sole free source.
        // A partial plan may never be presented as recovery of both outputs.
        let other = TargetKey::from_parts(phys_luid, 301);
        let conflict = [mk_path(phys_luid, 0, 300, false, true), mk_path(phys_luid, 0, 301, false, true)];
        assert!(build_restore_dropped_paths(&conflict, &[phys_rog, other], &[]).is_none(),
            "partial restore must not count as complete");
        let flexible = [conflict[0], mk_path(phys_luid, 1, 300, false, true), conflict[1]];
        let full = build_restore_dropped_paths(&flexible, &[phys_rog, other], &[]).unwrap();
        assert_eq!(full.iter().map(|p| p.sourceInfo.id).collect::<Vec<_>>(), [1, 0]);
        let unplugged = [mk_path(phys_luid, 0, 300, false, false)];
        let physical = RetainedOutput { key: phys_rog, managed: false };
        let managed = RetainedOutput { key: phys_rog, managed: true };
        assert!(missing_retained(&[physical], &unplugged).is_empty());
        assert_eq!(missing_retained(&[managed], &unplugged), [phys_rog]);
        assert_eq!(missing_retained(&[physical], &[]), [phys_rog]); // ambiguous, do not declare success
        assert_eq!(missing_retained(&[physical], &flexible), [phys_rog]);
        assert!(missing_retained(&[physical], &full).is_empty());
        // Private recovery must not actively keep an incidental physical fallback.
        let mixed = [mk_path(phys_luid, 0, 300, true, true), mk_path(virt_luid, 0, 1, false, true),
            mk_path(virt_luid, 1, 2, true, true)];
        let private = build_restore_dropped_paths(&mixed, &[v1], &[v1, v2]).unwrap();
        assert_eq!(private.len(), 2);
        assert!(private.iter().all(|p| same_luid(p.targetInfo.adapterId, virt_luid)));
        let keep_active = vec![phys_rog, v1, v2];
        let restored = build_restore_dropped_paths(&all_paths, &dropped, &keep_active)
            .expect("must build restore path set containing phys_rog, v1, and v2");
        assert_eq!(restored.len(), 3);
        let targets: Vec<TargetKey> = restored
            .iter()
            .map(|p| TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id))
            .collect();
        assert!(targets.contains(&phys_rog));
        assert!(targets.contains(&v1));
        assert!(targets.contains(&v2));
        for p in &restored {
            assert_ne!(p.flags & DISPLAYCONFIG_PATH_ACTIVE, 0);
        }
        // Restored path must have invalid mode indices so Windows picks a valid mode cleanly.
        let restored_phys = restored
            .iter()
            .find(|p| TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id) == phys_rog)
            .unwrap();
        assert_eq!(unsafe { restored_phys.sourceInfo.Anonymous.modeInfoIdx }, DISPLAYCONFIG_PATH_MODE_IDX_INVALID);
        assert_eq!(unsafe { restored_phys.targetInfo.Anonymous.modeInfoIdx }, DISPLAYCONFIG_PATH_MODE_IDX_INVALID);
        // No duplicate (source adapter, source id) pairs.
        for i in 0..restored.len() {
            for j in (i + 1)..restored.len() {
                let clash = same_luid(restored[i].sourceInfo.adapterId, restored[j].sourceInfo.adapterId)
                    && restored[i].sourceInfo.id == restored[j].sourceInfo.id;
                assert!(!clash, "source IDs collided between path {i} and path {j}");
            }
        }
    }

    #[test]
    fn turn_off_woken_flags_omits_database_save_when_not_persisting() {
        let normal = turn_off_woken_flags(true);
        let privacy = turn_off_woken_flags(false);
        assert_ne!(normal & SDC_SAVE_TO_DATABASE, SET_DISPLAY_CONFIG_FLAGS(0));
        assert_eq!(privacy & SDC_SAVE_TO_DATABASE, SET_DISPLAY_CONFIG_FLAGS(0));
    }

    #[test]
    fn wait_path_removed_with_ping_keeps_driver_alive_during_slow_teardown() {
        let mut polls = 0u32;
        let mut pings = 0u32;
        let res = wait_path_removed_with_ping(
            Duration::from_millis(1200),
            || {
                polls += 1;
                Ok(polls < 12)
            },
            || {
                pings += 1;
            },
        );
        assert!(res.is_ok());
        assert!(pings >= 1, "slow teardown polling must invoke sudo_ping keepalive");
    }

    #[test]
    fn patch_ccd_modes_for_layout_moves_primary_and_restores_drifted_size() {
        let mut p_phys = DISPLAYCONFIG_PATH_INFO::default();
        p_phys.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p_phys.sourceInfo.Anonymous.modeInfoIdx = 0;
        p_phys.targetInfo.Anonymous.modeInfoIdx = 10;

        let mut p_v1 = DISPLAYCONFIG_PATH_INFO::default();
        p_v1.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p_v1.sourceInfo.Anonymous.modeInfoIdx = 1;
        p_v1.targetInfo.Anonymous.modeInfoIdx = 11;

        let mut p_v2 = DISPLAYCONFIG_PATH_INFO::default();
        p_v2.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p_v2.sourceInfo.Anonymous.modeInfoIdx = 2;
        p_v2.targetInfo.Anonymous.modeInfoIdx = 12;

        let mut m0 = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            ..Default::default()
        };
        m0.Anonymous.sourceMode.width = 3840;
        m0.Anonymous.sourceMode.height = 2160;
        m0.Anonymous.sourceMode.position = POINTL { x: 6400, y: 0 };

        let mut m1 = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            ..Default::default()
        };
        m1.Anonymous.sourceMode.width = 3840;
        m1.Anonymous.sourceMode.height = 2160;
        m1.Anonymous.sourceMode.position = POINTL { x: 0, y: 0 };

        let mut m2 = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            ..Default::default()
        };
        m2.Anonymous.sourceMode.width = 2560;
        m2.Anonymous.sourceMode.height = 1440;
        m2.Anonymous.sourceMode.position = POINTL { x: 3840, y: 0 };

        let mut paths = vec![p_phys, p_v1, p_v2];
        let mut modes = vec![m0, m1, m2];
        let names = vec![
            r"\\.\DISPLAY44".to_string(),
            r"\\.\DISPLAY18".to_string(),
            r"\\.\DISPLAY19".to_string(),
        ];
        let plan = LayoutPlan {
            other_moves: vec![
                DisplayMove {
                    device_name: r"\\.\DISPLAY18".into(),
                    x: 3840,
                    y: 0,
                    set_primary: false,
                    restore_size: Some((2560, 1440)),
                },
                DisplayMove {
                    device_name: r"\\.\DISPLAY44".into(),
                    x: 0,
                    y: 0,
                    set_primary: true,
                    restore_size: None,
                },
            ],
            vdisp_change: Some(VirtualDisplayChange {
                x: 6400,
                y: 0,
                set_primary: false,
                apply_mode: false,
            }),
        };

        assert!(patch_ccd_modes_for_layout(
            &mut paths,
            &mut modes,
            &names,
            r"\\.\DISPLAY19",
            2560,
            1440,
            &plan,
        ));
        unsafe {
            assert_eq!(modes[0].Anonymous.sourceMode.position, POINTL { x: 0, y: 0 });
            assert_eq!((modes[0].Anonymous.sourceMode.width, modes[0].Anonymous.sourceMode.height), (3840, 2160));
            assert_eq!(modes[1].Anonymous.sourceMode.position, POINTL { x: 3840, y: 0 });
            assert_eq!((modes[1].Anonymous.sourceMode.width, modes[1].Anonymous.sourceMode.height), (2560, 1440));
            assert_eq!(paths[1].targetInfo.Anonymous.modeInfoIdx, DISPLAYCONFIG_PATH_MODE_IDX_INVALID);
            assert_eq!(modes[2].Anonymous.sourceMode.position, POINTL { x: 6400, y: 0 });
        }
    }

    #[test]
    fn plan_other_hz_restores_detects_drifted_refresh_rates_only() {
        let k1 = TargetKey { luid_low: 1, luid_high: 0, target_id: 1 };
        let k2 = TargetKey { luid_low: 1, luid_high: 0, target_id: 2 };
        let k3 = TargetKey { luid_low: 1, luid_high: 0, target_id: 3 };
        let k4 = TargetKey { luid_low: 1, luid_high: 0, target_id: 4 };
        let k_new = TargetKey { luid_low: 1, luid_high: 0, target_id: 9 };

        let before = vec![(k1, 180), (k2, 180), (k3, 59), (k4, 0)];
        let current = vec![
            (k1, r"\\.\DISPLAY33".to_string(), 60),
            (k2, r"\\.\DISPLAY34".to_string(), 120),
            (k3, r"\\.\DISPLAY1".to_string(), 60),
            (k4, r"\\.\DISPLAY2".to_string(), 60),
            (k_new, r"\\.\DISPLAY35".to_string(), 180),
        ];

        assert_eq!(
            plan_other_hz_restores(&before, &current),
            vec![
                (r"\\.\DISPLAY33".to_string(), 180),
                (r"\\.\DISPLAY34".to_string(), 180),
            ]
        );
    }

    #[test]
    fn attach_guard_tracks_and_clears_on_commit_and_drop() {
        let state = Mutex::new(State {
            displays: Vec::new(),
            closing: Vec::new(),
            attaching_count: 0,
            attaching_targets: Vec::new(),
            config: PersistentConfig::default(),
            driver_override: None,
            driver_probe_cache: None,
        });
        let target = TargetKey { luid_low: 7, luid_high: 0, target_id: 42 };
        let info = VirtualDisplayInfo {
            slot: 1,
            id: "v1".into(),
            guid: GUID::from_u128(1),
            device_name: r"\\.\DISPLAY2".into(),
            adapter_luid: LUID { LowPart: 7, HighPart: 0 },
            target_id: 42,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
            kind: DisplayKind::Temporary,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        };

        // Commit clears attaching_count and attaching_targets in the same lock as displays push.
        let mut guard = AttachGuard::enter(&state);
        assert_eq!(state.lock().unwrap().attaching_count, 1);
        guard.register_target(target);
        assert_eq!(state.lock().unwrap().attaching_targets, vec![target]);
        guard.commit(|st| st.displays.push(info.clone()));
        {
            let st = state.lock().unwrap();
            assert_eq!(st.attaching_count, 0);
            assert!(st.attaching_targets.is_empty());
            assert_eq!(st.displays.len(), 1);
        }

        // Drop without commit automatically cleans up on error/rollback.
        {
            let mut guard = AttachGuard::enter(&state);
            guard.register_target(target);
            assert_eq!(state.lock().unwrap().attaching_count, 1);
            assert_eq!(state.lock().unwrap().attaching_targets, vec![target]);
        }
        let st = state.lock().unwrap();
        assert_eq!(st.attaching_count, 0);
        assert!(st.attaching_targets.is_empty());
    }

    #[test]
    fn attaching_device_names_maps_only_registered_targets() {
        let target = TargetKey { luid_low: 7, luid_high: 0, target_id: 42 };
        let other = TargetKey { luid_low: 7, luid_high: 0, target_id: 99 };
        let paths = vec![
            ActivePath {
                device_name: r"\\.\DISPLAY1".into(),
                source_adapter_luid: LUID { LowPart: 7, HighPart: 0 },
                adapter_luid: LUID { LowPart: 7, HighPart: 0 },
                source_id: 0,
                target_id: 99,
            },
            ActivePath {
                device_name: r"\\.\DISPLAY2".into(),
                source_adapter_luid: LUID { LowPart: 7, HighPart: 0 },
                adapter_luid: LUID { LowPart: 7, HighPart: 0 },
                source_id: 1,
                target_id: 42,
            },
        ];
        assert!(attaching_device_names_for(&[], &paths).is_empty());
        assert_eq!(
            attaching_device_names_for(&[target], &paths),
            vec![r"\\.\DISPLAY2".to_string()]
        );
        assert_eq!(
            attaching_device_names_for(&[target, other], &paths),
            vec![r"\\.\DISPLAY1".to_string(), r"\\.\DISPLAY2".to_string()]
        );
    }
}
