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
            DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
            DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TOPOLOGY_CLONE,
            DISPLAYCONFIG_TOPOLOGY_ID, DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo,
            GetDisplayConfigBufferSizes, QDC_DATABASE_CURRENT, QDC_ONLY_ACTIVE_PATHS,
            QDC_VIRTUAL_MODE_AWARE, QueryDisplayConfig, SDC_ALLOW_CHANGES, SDC_APPLY,
            SDC_SAVE_TO_DATABASE, SDC_TOPOLOGY_EXTEND, SDC_USE_SUPPLIED_DISPLAY_CONFIG,
            SetDisplayConfig,
        },
        Foundation::{ERROR_SUCCESS, LUID, POINTL, RECT},
        Graphics::Gdi::{
            CDS_NORESET, CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW,
            DEVMODEW_0, DEVMODEW_0_1, DISP_CHANGE_SUCCESSFUL, DISPLAYCONFIG_PATH_ACTIVE,
            DISPLAYCONFIG_PATH_MODE_IDX_INVALID, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
            DM_PELSWIDTH, DM_POSITION, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
        },
        System::IO::DeviceIoControl,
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
    stop: AtomicBool,
    /// Wakes the watchdog when a display is added or on shutdown.
    wake: std::sync::Condvar,
    watchdog: Mutex<Option<JoinHandle<()>>>,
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
                config,
                driver_override: None,
                driver_probe_cache: None,
            }),
            on_change: Mutex::new(on_change),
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
                while !inner.stop.load(Ordering::Relaxed) {
                    // No display to keep alive: sleep until one is added.
                    if st.displays.is_empty() {
                        st = inner.wake.wait(st).unwrap();
                        continue;
                    }
                    let now = Instant::now();
                    let expired_ids: Vec<String> = st
                        .displays
                        .iter()
                        .filter(|d| d.expires_at.is_some_and(|t| t <= now))
                        .map(|d| d.id.clone())
                        .collect();
                    drop(st);

                    if let Err(e) = sudo_ping() {
                        log!("vdisplay: watchdog ping failed: {e:#}");
                    }

                    for id in expired_ids {
                        log!("vdisplay: grace period expired, removing virtual display {id}");
                        if let Err(e) = mgr.close_by_id(&id) {
                            log!("vdisplay: failed to remove expired display {id}: {e:#}");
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
            if let Err(e) = self.create_persistent_slot(d.slot, d.width, d.height, d.hz, d.dpi_percent, false) {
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

    pub fn last_local_spec(&self) -> (u16, u16, u16) {
        let st = self.inner.state.lock().unwrap();
        (st.config.last_width, st.config.last_height, st.config.last_hz)
    }

    /// Creates a locally owned persistent virtual display (Settings page / CLI).
    pub fn add_persistent(&self, width: u16, height: u16, hz: u16) -> Result<VirtualDisplayInfo> {
        let (w, h, hz) = validate_spec(width, height, hz)?;
        let slot = {
            let st = self.inner.state.lock().unwrap();
            if st.displays.len() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
            next_free_slot(&st.displays).ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?
        };
        self.create_persistent_slot(slot, w, h, hz, 0, true)
    }

    fn create_persistent_slot(
        &self,
        slot: u8,
        w: u16,
        h: u16,
        hz: u16,
        dpi_percent: u16,
        save_config: bool,
    ) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        if !vdisplay_driver::driver_installed() {
            bail!("未安装虚拟屏驱动（请先运行 vdisplay install 或在设置页安装）");
        }
        {
            let st = self.inner.state.lock().unwrap();
            if let Some(existing) = st.displays.iter().find(|d| d.slot == slot) {
                return Ok(existing.clone());
            }
            if st.displays.len() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
        }

        let guid = derive_persistent_guid(&self.inner.host_id, slot);
        let hw = attach_sudo_display(w, h, hz, dpi_percent, guid)?;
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
            if save_config {
                st.config.last_width = w;
                st.config.last_height = h;
                st.config.last_hz = hz;
                sync_persistent_config(&mut st, &self.inner.config_path);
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
            let slot = next_free_slot(&st.displays)
                .ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?;
            let peer_slot = next_free_peer_slot(&st.displays, peer_id);
            (slot, peer_slot)
        };

        let guid = derive_remote_guid(peer_id, peer_slot);
        let hw = attach_sudo_display(w, h, hz, dpi_percent, guid)?;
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

    pub fn close_by_slot(&self, slot: u8) -> Result<VirtualDisplayInfo> {
        let id = {
            let st = self.inner.state.lock().unwrap();
            st.displays
                .iter()
                .find(|d| d.slot == slot)
                .map(|d| d.id.clone())
                .ok_or_else(|| anyhow!("没有序号为 {slot} 的虚拟屏"))?
        };
        self.close_by_id(&id)
    }

    pub fn close_by_id(&self, id: &str) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        let removed = {
            let mut st = self.inner.state.lock().unwrap();
            let Some(pos) = st
                .displays
                .iter()
                .position(|d| d.id.eq_ignore_ascii_case(id))
            else {
                bail!("虚拟屏不存在: {id}");
            };
            let item = st.displays.remove(pos);
            if item.kind == DisplayKind::Persistent {
                sync_persistent_config(&mut st, &self.inner.config_path);
            }
            item
        };

        if let Err(e) = sudo_remove_display(removed.guid) {
            log!("vdisplay: SudoVDA remove {} failed: {e:#}", removed.id);
        } else {
            wait_path_removed(removed.adapter_luid, removed.target_id, Duration::from_millis(1500));
            log!(
                "vdisplay: closed slot {} ({}) {}",
                removed.slot,
                removed.id,
                removed.device_name
            );
        }
        self.notify();
        Ok(removed)
    }

    /// Cancels the 2-minute deletion grace timer for all temporary/auto displays owned by `peer_id`.
    pub fn on_peer_connected(&self, peer_id: &str) {
        let mut changed = false;
        {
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
    pub fn on_peer_disconnected(&self, peer_id: &str) {
        let mut changed = false;
        let deadline = Instant::now() + TEMP_GRACE_DURATION;
        {
            let mut st = self.inner.state.lock().unwrap();
            for d in &mut st.displays {
                if d.kind != DisplayKind::Persistent
                    && let DisplaySource::Remote { peer_id: owner, .. } = &d.source
                    && owner == peer_id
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

fn next_free_slot(displays: &[VirtualDisplayInfo]) -> Option<u8> {
    (1..=MAX_VIRTUAL_DISPLAYS as u8).find(|s| !displays.iter().any(|d| d.slot == *s))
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

fn sync_persistent_config(st: &mut State, path: &Path) {
    st.config.displays = st
        .displays
        .iter()
        .filter(|d| d.kind == DisplayKind::Persistent)
        .map(|d| SavedPersistentDisplay {
            slot: d.slot,
            width: d.width,
            height: d.height,
            hz: d.hz,
            dpi_percent: d.dpi_percent,
        })
        .collect();
    if let Err(e) = st.config.save(path) {
        log!("vdisplay: failed to save {}: {e:#}", path.display());
    }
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
) -> Result<AttachedDisplay> {
    let before = list_active_paths();
    let out = sudo_add_display(w as u32, h as u32, hz as u32, guid)?;

    let Some(mut path) = wait_for_target_path(out.adapter_luid, out.target_id, Duration::from_secs(3)) else {
        // Remove it, or the driver keeps an orphan display nobody tracks.
        let _ = sudo_remove_display(guid);
        bail!("SudoVDA 虚拟屏未在系统显示路径中出现");
    };
    // SudoVDA drops every display when no IOCTL comes for ~3 s, and the
    // watchdog only pings once this display is listed: ping along the way.
    let _ = sudo_ping();

    // Laptops often default a newly attached display to Clone mode: either same-adapter
    // (sharing DISPLAY1's GdiDeviceName) or cross-adapter (separate DISPLAYx with
    // DISPLAYCONFIG_TOPOLOGY_CLONE and unattached GDI state).
    let need_extend = is_cloned_path(&path)
        || current_topology_is_clone()
        || query_display_mode(&path.device_name).is_none();
    if need_extend {
        log!(
            "vdisplay: target {} on {} arrived cloned/unattached, switching to Extend topology",
            path.target_id,
            path.device_name
        );
        unsafe {
            let rc = SetDisplayConfig(None, None, SDC_TOPOLOGY_EXTEND | SDC_APPLY);
            if rc != ERROR_SUCCESS.0 as i32 {
                log!("vdisplay: SetDisplayConfig(SDC_TOPOLOGY_EXTEND) returned {rc}");
            }
        }
        if let Some(extended) = wait_for_extended_path(
            out.adapter_luid,
            out.target_id,
            Duration::from_millis(3000),
        ) {
            path = extended;
        }
        let _ = sudo_ping();
    }
    if turn_off_woken(&before, out.adapter_luid, out.target_id) {
        let _ = sudo_ping();
        path = find_target_path(out.adapter_luid, out.target_id).unwrap_or(path);
    }

    // Apply requested resolution/refresh rate if Windows picked a different mode,
    // or move to rightmost top-aligned edge if overlapping another monitor.
    let mode = query_display_mode(&path.device_name);
    let overlaps = mode.is_some_and(|m| overlaps_other_display(&path.device_name, m.rect));
    let mode_mismatch = mode.is_none_or(|m| {
        m.width != w as u32 || m.height != h as u32 || m.hz.abs_diff(hz as u32) > 1
    });
    if mode_mismatch || overlaps {
        let (x, y) = if overlaps || mode.is_none() {
            (rightmost_other_display_x(&path.device_name), 0)
        } else {
            let m = mode.unwrap();
            (m.rect.left, m.rect.top)
        };
        if let Err(e) = apply_display_mode(&path.device_name, w as u32, h as u32, hz as u32, x, y) {
            log!("vdisplay: apply_display_mode on {} failed: {e:#}", path.device_name);
        }
        thread::sleep(Duration::from_millis(120));
        let _ = sudo_ping();
    }

    let settled = find_target_path(out.adapter_luid, out.target_id).unwrap_or(path);
    let applied_dpi = if dpi_percent > 0 {
        let snapped = snap_dpi(dpi_percent);
        let ok = set_monitor_dpi(settled.adapter_luid, settled.source_id, snapped);
        if !ok {
            log!(
                "vdisplay: set_monitor_dpi({snapped}%) returned false on {}",
                settled.device_name
            );
        }
        thread::sleep(Duration::from_millis(50));
        snapped
    } else {
        100
    };

    let final_mode = query_display_mode(&settled.device_name);
    let actual_w = final_mode.map_or(w, |m| m.width.clamp(2, u16::MAX as u32) as u16);
    let actual_h = final_mode.map_or(h, |m| m.height.clamp(2, u16::MAX as u32) as u16);
    let actual_hz = final_mode.map_or(hz, |m| {
        if m.hz > 1 {
            if m.hz.abs_diff(hz as u32) <= 1 {
                hz
            } else {
                m.hz.min(u16::MAX as u32) as u16
            }
        } else {
            hz
        }
    });

    Ok(AttachedDisplay {
        device_name: settled.device_name,
        adapter_luid: out.adapter_luid,
        target_id: out.target_id,
        width: actual_w,
        height: actual_h,
        hz: actual_hz,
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
    adapter_luid: LUID,
    source_id: u32,
    target_id: u32,
}

fn same_luid(a: LUID, b: LUID) -> bool {
    a.LowPart == b.LowPart && a.HighPart == b.HighPart
}

fn list_active_paths() -> Vec<ActivePath> {
    unsafe {
        let flags = QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE;
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        if GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) != ERROR_SUCCESS {
            return Vec::new();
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
            return Vec::new();
        }
        paths.truncate(path_count as usize);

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
                adapter_luid: p.targetInfo.adapterId,
                source_id: p.sourceInfo.id,
                target_id: p.targetInfo.id,
            });
        }
        out
    }
}

/// Turns off the screens that came on with the new display (`keep_*`) but were
/// off `before`: Windows gives a new monitor combination its default "extend
/// all", which also lights up screens the user turned off (ROG's own panel).
/// Saved to the database, so the same combination comes up this way next time.
fn turn_off_woken(before: &[ActivePath], keep_luid: LUID, keep_target: u32) -> bool {
    let was_on = |luid: LUID, id: u32| {
        before.iter().any(|b| same_luid(b.adapter_luid, luid) && b.target_id == id)
    };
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
        let rc = SetDisplayConfig(
            Some(&paths),
            Some(&modes),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE,
        );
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

fn is_cloned_path(path: &ActivePath) -> bool {
    let paths = list_active_paths();
    paths.iter().any(|other| {
        !(same_luid(other.adapter_luid, path.adapter_luid) && other.target_id == path.target_id)
            && other.device_name.eq_ignore_ascii_case(&path.device_name)
    })
}

fn wait_for_target_path(
    adapter_luid: LUID,
    target_id: u32,
    timeout: Duration,
) -> Option<ActivePath> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(p) = find_target_path(adapter_luid, target_id) {
            return Some(p);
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
    while Instant::now() < deadline {
        if let Some(p) = find_target_path(adapter_luid, target_id)
            && !is_cloned_path(&p)
            && query_display_mode(&p.device_name).is_some()
        {
            return Some(p);
        }
        thread::sleep(Duration::from_millis(50));
    }
    find_target_path(adapter_luid, target_id)
}

fn wait_path_removed(adapter_luid: LUID, target_id: u32, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if find_target_path(adapter_luid, target_id).is_none() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[derive(Clone, Copy)]
struct DisplayModeInfo {
    rect: RECT,
    width: u32,
    height: u32,
    hz: u32,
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

fn overlaps_other_display(exclude_name: &str, rect: RECT) -> bool {
    for p in list_active_paths() {
        if p.device_name.eq_ignore_ascii_case(exclude_name) {
            continue;
        }
        if let Some(other) = query_display_mode(&p.device_name) {
            let r = other.rect;
            if rect.left < r.right && rect.right > r.left && rect.top < r.bottom && rect.bottom > r.top {
                return true;
            }
        }
    }
    false
}

fn rightmost_other_display_x(exclude_name: &str) -> i32 {
    let mut max_right: Option<i32> = None;
    for p in list_active_paths() {
        if p.device_name.eq_ignore_ascii_case(exclude_name) {
            continue;
        }
        if let Some(m) = query_display_mode(&p.device_name) {
            max_right = Some(max_right.map_or(m.rect.right, |cur| cur.max(m.rect.right)));
        }
    }
    max_right.unwrap_or(0)
}

fn apply_display_mode(device_name: &str, w: u32, h: u32, hz: u32, x: i32, y: i32) -> Result<()> {
    let wide = HSTRING::from(device_name);
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let _ = unsafe { EnumDisplaySettingsW(&wide, ENUM_CURRENT_SETTINGS, &mut dm) };
    dm.dmSize = size_of::<DEVMODEW>() as u16;
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_POSITION;
    dm.dmPelsWidth = w;
    dm.dmPelsHeight = h;
    dm.dmDisplayFrequency = hz;
    dm.Anonymous1 = DEVMODEW_0 {
        Anonymous2: DEVMODEW_0_1 {
            dmPosition: POINTL { x, y },
            dmDisplayOrientation: Default::default(),
            dmDisplayFixedOutput: Default::default(),
        },
    };

    let r1 = unsafe {
        ChangeDisplaySettingsExW(&wide, Some(&dm), None, CDS_UPDATEREGISTRY | CDS_NORESET, None)
    };
    let r2 = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
    if r1 != DISP_CHANGE_SUCCESSFUL || r2 != DISP_CHANGE_SUCCESSFUL {
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_POSITION;
        let r3 = unsafe {
            ChangeDisplaySettingsExW(&wide, Some(&dm), None, CDS_UPDATEREGISTRY | CDS_NORESET, None)
        };
        let r4 = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
        if r3 != DISP_CHANGE_SUCCESSFUL || r4 != DISP_CHANGE_SUCCESSFUL {
            bail!(
                "ChangeDisplaySettingsExW({device_name} {w}x{h}@{hz}) failed: {r1:?}/{r2:?} retry {r3:?}/{r4:?}"
            );
        }
    }
    Ok(())
}

/// Immediately sets per-monitor DPI scaling (`target_percent` in `DPI_SCALE_STEPS`)
/// using Windows' `DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE` packet.
pub fn set_monitor_dpi(adapter_luid: LUID, source_id: u32, target_percent: u16) -> bool {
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
        return false;
    }

    let recommended_idx = get_pkt.min_scale_rel.unsigned_abs() as i32;
    let Some(target_idx) = DPI_SCALE_STEPS
        .iter()
        .position(|&v| v == target_percent)
        .map(|i| i as i32)
    else {
        return false;
    };

    let rel = (target_idx - recommended_idx).clamp(get_pkt.min_scale_rel, get_pkt.max_scale_rel);
    let mut set_pkt = DisplayConfigDpiSet {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE),
            size: size_of::<DisplayConfigDpiSet>() as u32,
            adapterId: adapter_luid,
            id: source_id,
        },
        scale_rel: rel,
    };
    unsafe { DisplayConfigSetDeviceInfo(&mut set_pkt.header) == ERROR_SUCCESS.0 as i32 }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
