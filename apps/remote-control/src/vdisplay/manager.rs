use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS,
            QDC_VIRTUAL_MODE_AWARE, SDC_ALLOW_CHANGES, SDC_APPLY,
            SDC_USE_SUPPLIED_DISPLAY_CONFIG,
        },
        Foundation::{ERROR_SUCCESS, LUID},
        Graphics::Gdi::{DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_PATH_MODE_IDX_INVALID},
    },
    core::GUID,
};

use super::{
    config::{
        DesiredSpec, DisplayKind, DisplaySource, DriverState, MAX_VIRTUAL_DISPLAYS, ObservedMode,
        PersistentConfig, RestoreOutcome, SavedPersistentDisplay, TEMP_GRACE_DURATION,
        VdisplayCapabilities, VirtualDisplayInfo, VirtualSpec, derive_persistent_guid,
        derive_privacy_guid, derive_remote_guid, guid_to_string, validate_spec,
    },
    driver::{RealHw, VdisplayHw},
    topology::{
        ActivePath, TargetKey, find_ready_target_path_with, has_physical_active_output_keys,
        independent_path, is_headless_placeholder_path, is_physical_output_path_keys, list_active_paths,
        managed_sources_distinct, matches_exact_targets, physical_layout_matches, physical_output_ready,
        place_extended_sources, refresh_matches, same_logical_key, same_logical_target, same_source,
        source_unused,
    },
};
use crate::{
    ccd::{self, same_luid, snap_dpi},
    log, vdisplay_driver,
};

// Retrying a partial batch after a failed rollback would treat the broken desktop as the baseline.
#[derive(Debug)]
struct RollbackFailed(String);

impl std::fmt::Display for RollbackFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Marker attached only when privacy CCD writes or rollback failure left display topology uncertain.
#[derive(Debug)]
pub(super) struct TopologyUncertain;

impl std::fmt::Display for TopologyUncertain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("物理隐私拓扑状态未确认")
    }
}

impl std::error::Error for TopologyUncertain {}

#[derive(Clone)]
pub(super) struct PhysicalSnapshot {
    pub(super) paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    pub(super) modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    primary_dpi: Option<u16>,
}

#[derive(Clone)]
pub(super) struct PrivacyDpi {
    display_id: String,
    percent: u16,
    restore: Option<u16>,
}

#[derive(Clone, Default)]
pub(super) struct DesiredTopology {
    pub(super) physical_privacy: bool,
    pub(super) virtuals: Vec<VirtualSpec>,
    pub(super) physical_snapshot: Option<PhysicalSnapshot>,
    pub(super) privacy_dpi: Option<PrivacyDpi>,
}

impl DesiredTopology {
    fn effective_dpi(&self, spec: &VirtualSpec) -> u16 {
        let normal = spec.mode.dpi_percent;
        match self.privacy_dpi.as_ref().filter(|d| d.display_id == spec.id) {
            Some(d) if self.physical_privacy => d.percent,
            Some(d) if normal == 0 => d.restore.unwrap_or(0),
            _ => normal,
        }
    }

    pub(super) fn is_protected(&self, id: &str) -> bool {
        self.physical_privacy
            && self.virtuals.len() == 1
            && self.virtuals[0].id.eq_ignore_ascii_case(id)
    }

    pub(super) fn normal_count(&self) -> usize {
        self.virtuals.iter().filter(|v| v.slot != 0).count()
    }
}

#[derive(Clone, Debug)]
pub(super) struct LiveDisplay {
    pub(super) device_name: String,
    pub(super) adapter_luid: LUID,
    pub(super) target_id: u32,
    pub(super) observed: ObservedMode,
}

pub(super) struct State {
    pub(super) desired: DesiredTopology,
    pub(super) live: HashMap<String, LiveDisplay>,
    pub(super) pending_target: Option<TargetKey>,
    pub(super) config: PersistentConfig,
    pub(super) driver_override: Option<DriverState>,
    pub(super) driver_probe_cache: Option<(Instant, DriverState)>,
    pub(super) drift_recheck_until: Option<Instant>,
    pub(super) persistent_replug_attempted: HashSet<String>,
}

impl State {
    fn has_active_lease(&self) -> bool {
        !self.desired.virtuals.is_empty()
            || !self.live.is_empty()
            || self.pending_target.is_some()
    }

    fn build_info(&self, spec: &VirtualSpec) -> VirtualDisplayInfo {
        let live = self.live.get(&spec.id);
        let (device_name, adapter_luid, target_id, obs) = match live {
            Some(l) => (l.device_name.clone(), l.adapter_luid, l.target_id, l.observed),
            None => (
                String::new(),
                LUID::default(),
                0,
                ObservedMode {
                    width: spec.mode.width,
                    height: spec.mode.height,
                    hz: spec.mode.hz,
                    dpi_percent: spec.mode.dpi_percent,
                },
            ),
        };
        VirtualDisplayInfo {
            slot: spec.slot,
            id: spec.id.clone(),
            guid: spec.guid,
            device_name,
            adapter_luid,
            target_id,
            width: obs.width,
            height: obs.height,
            hz: obs.hz,
            dpi_percent: obs.dpi_percent,
            kind: spec.kind,
            source: spec.source.clone(),
            peer_slot: spec.peer_slot,
            expires_at: spec.expires_at,
            protected: self.desired.is_protected(&spec.id),
        }
    }

    pub(super) fn list_infos(&self) -> Vec<VirtualDisplayInfo> {
        let mut list: Vec<_> = self.desired.virtuals.iter().map(|s| self.build_info(s)).collect();
        list.sort_by_key(|d| d.slot);
        list
    }
}

pub(super) struct ManagerInner {
    pub(super) host_id: String,
    pub(super) config_path: PathBuf,
    pub(super) hw: Arc<dyn VdisplayHw>,
    pub(super) op_lock: Mutex<()>,
    pub(super) driver_op_lock: Mutex<()>,
    pub(super) state: Mutex<State>,
    pub(super) on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub(super) restore_cancelled: AtomicBool,
    pub(super) stop: AtomicBool,
    pub(super) wake: Condvar,
    pub(super) keepalive: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct VirtualDisplayManager {
    pub(super) inner: Arc<ManagerInner>,
}

struct PendingGuard<'a> {
    inner: &'a ManagerInner,
}
impl<'a> PendingGuard<'a> {
    fn set_target(&self, key: TargetKey) {
        self.inner.state.lock().unwrap().pending_target = Some(key);
        self.inner.wake.notify_all();
    }
}
impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        self.inner.state.lock().unwrap().pending_target = None;
    }
}

fn reset_path_modes(paths: &mut [DISPLAYCONFIG_PATH_INFO]) {
    for p in paths {
        p.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
        p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    }
}

fn snapshot_physicals_restored(
    snap: &PhysicalSnapshot,
    active: &[DISPLAYCONFIG_PATH_INFO],
    all: &[DISPLAYCONFIG_PATH_INFO],
) -> bool {
    if snap.paths.is_empty() {
        return has_physical_active_output_keys(active, &[]);
    }
    let mut restored_any = false;
    for sp in &snap.paths {
        let sk = TargetKey::from_raw(sp);
        if active.iter().any(|p| same_logical_target(p, sk)) {
            restored_any = true;
            continue;
        }
        if all
            .iter()
            .any(|p| same_logical_target(p, sk) && p.targetInfo.targetAvailable.as_bool())
        {
            return false;
        }
    }
    restored_any || has_physical_active_output_keys(active, &[])
}

fn remap_mode_idx(
    src_modes: &[DISPLAYCONFIG_MODE_INFO],
    dst_modes: &mut Vec<DISPLAYCONFIG_MODE_INFO>,
    remap: &mut HashMap<u32, u32>,
    idx: u32,
) -> u32 {
    if idx == DISPLAYCONFIG_PATH_MODE_IDX_INVALID || (idx as usize) >= src_modes.len() {
        return DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    }
    *remap.entry(idx).or_insert_with(|| {
        let next = dst_modes.len() as u32;
        dst_modes.push(src_modes[idx as usize]);
        next
    })
}

fn remap_path_modes(
    mut path: DISPLAYCONFIG_PATH_INFO,
    from: &[DISPLAYCONFIG_MODE_INFO],
    modes: &mut Vec<DISPLAYCONFIG_MODE_INFO>,
    indices: &mut HashMap<u32, u32>,
) -> DISPLAYCONFIG_PATH_INFO {
    path.sourceInfo.Anonymous.modeInfoIdx =
        remap_mode_idx(from, modes, indices, unsafe { path.sourceInfo.Anonymous.modeInfoIdx });
    path.targetInfo.Anonymous.modeInfoIdx =
        remap_mode_idx(from, modes, indices, unsafe { path.targetInfo.Anonymous.modeInfoIdx });
    path
}

/// Returns (any expected, missing required). A snapshot member may be unplugged on privacy exit.
fn append_snapshot_paths(
    snap: &PhysicalSnapshot,
    all: &[DISPLAYCONFIG_PATH_INFO],
    plan: &mut Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: &mut Vec<DISPLAYCONFIG_MODE_INFO>,
    skip: impl Fn(TargetKey) -> bool,
    require_all: bool,
) -> (bool, bool) {
    let mut indices = HashMap::new();
    let mut placed = vec![None; snap.paths.len()];
    let mut expected = false;
    for (i, sp) in snap.paths.iter().enumerate() {
        let key = TargetKey::from_raw(sp);
        if skip(key) {
            continue;
        }
        expected = true;
        // A clone's first snapshot member may have been skipped or unplugged.
        let clone_of = snap.paths[..i].iter().zip(&placed)
            .find_map(|(q, &idx)| if same_source(q, sp) { idx } else { None });
        let Some(mut p) = all.iter().copied().filter(|p| {
            same_logical_target(p, key) && !is_headless_placeholder_path(p)
                && match clone_of {
                    Some(j) => same_source(p, &plan[j]),
                    None => source_unused(p, plan),
                }
        }).min_by_key(|p| !same_source(p, sp)) else {
            if require_all {
                return (true, true);
            }
            continue;
        };
        let saved = remap_path_modes(*sp, &snap.modes, modes, &mut indices);
        let src = unsafe { saved.sourceInfo.Anonymous.modeInfoIdx };
        let tgt = unsafe { saved.targetInfo.Anonymous.modeInfoIdx };
        if let Some(m) = modes.get_mut(src as usize) {
            m.adapterId = p.sourceInfo.adapterId;
            m.id = p.sourceInfo.id;
        }
        if let Some(m) = modes.get_mut(tgt as usize) {
            m.adapterId = p.targetInfo.adapterId;
            m.id = p.targetInfo.id;
        }
        p.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p.sourceInfo.Anonymous.modeInfoIdx = src;
        p.targetInfo.Anonymous.modeInfoIdx = tgt;
        if tgt != DISPLAYCONFIG_PATH_MODE_IDX_INVALID
            || (sp.targetInfo.refreshRate.Numerator != 0 && sp.targetInfo.refreshRate.Denominator != 0)
        {
            p.targetInfo.refreshRate = sp.targetInfo.refreshRate;
        }
        p.targetInfo.rotation = sp.targetInfo.rotation;
        p.targetInfo.scaling = sp.targetInfo.scaling;
        placed[i] = Some(plan.len());
        plan.push(p);
    }
    (expected, false)
}

/// Returns true if a desired target is missing from the plan.
fn append_desired_paths(
    hw: &dyn VdisplayHw,
    desired_keys: &[TargetKey],
    all: &[DISPLAYCONFIG_PATH_INFO],
    current_modes: &[DISPLAYCONFIG_MODE_INFO],
    plan: &mut Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: &mut Vec<DISPLAYCONFIG_MODE_INFO>,
    current_indices: &mut HashMap<u32, u32>,
) -> bool {
    for &key in desired_keys {
        let mut p = if let Some(mut p) = all.iter().copied().find(|p| {
            p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 && p.targetInfo.targetAvailable.as_bool()
                && same_luid(p.sourceInfo.adapterId, p.targetInfo.adapterId)
                && same_logical_target(p, key) && source_unused(p, plan)
        }) {
            if p.targetInfo.id != key.target_id {
                p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            }
            remap_path_modes(p, current_modes, modes, current_indices)
        } else if let Some(mut p) = find_ready_target_path_with(all, key, plan, |a, t| hw.target_device_path(a, t)) {
            reset_path_modes(std::slice::from_mut(&mut p));
            p
        } else {
            return true;
        };
        p.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p.targetInfo.id = key.target_id;
        plan.push(p);
    }
    false
}

pub(super) fn apply_ccd_plan(
    hw: &dyn VdisplayHw,
    plan: &mut [DISPLAYCONFIG_PATH_INFO],
    modes: &mut [DISPLAYCONFIG_MODE_INFO],
    uses_modes: bool,
) -> i32 {
    submit_ccd_plan(hw, plan, modes, uses_modes, true)
}

fn submit_ccd_plan(
    hw: &dyn VdisplayHw,
    plan: &mut [DISPLAYCONFIG_PATH_INFO],
    modes: &mut [DISPLAYCONFIG_MODE_INFO],
    mut uses_modes: bool,
    allow_mode_reset: bool,
) -> i32 {
    let flags = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
    if uses_modes && !modes.is_empty() {
        ccd::normalize_topology_positions(plan, modes);
    } else if uses_modes {
        reset_path_modes(plan);
        uses_modes = false;
    }
    let mode_arg = uses_modes.then_some(&*modes);
    let rc = hw.set_display_config(Some(plan), mode_arg, flags);
    if rc != ERROR_SUCCESS.0 as i32 {
        let rc_reset = if allow_mode_reset && uses_modes && matches!(rc, 87 | 1610 | 50) {
            reset_path_modes(plan);
            let r = hw.set_display_config(Some(plan), None, flags);
            if r == ERROR_SUCCESS.0 as i32 {
                return r;
            }
            Some(r)
        } else {
            None
        };
        let summary: Vec<String> = plan
            .iter()
            .map(|p| {
                format!(
                    "{}:{}->{}:0x{:x}(a={})",
                    p.sourceInfo.adapterId.LowPart,
                    p.sourceInfo.id,
                    p.targetInfo.adapterId.LowPart,
                    p.targetInfo.id,
                    p.targetInfo.targetAvailable.as_bool() as u8
                )
            })
            .collect();
        log!(
            "vdisplay: apply_ccd_plan rc={rc} reset_rc={rc_reset:?} paths={} uses_modes={uses_modes} modes={} plan=[{}]",
            plan.len(),
            modes.len(),
            summary.join(",")
        );
    }
    rc
}

impl VirtualDisplayManager {
    pub fn new(
        host_id: String,
        config_path: PathBuf,
        on_change: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self> {
        let config = PersistentConfig::load(&config_path);
        let mgr = Self::with_hw(host_id, config_path, config, on_change, Arc::new(RealHw));
        mgr.start_keepalive()?;
        Ok(mgr)
    }

    pub(crate) fn is_topology_uncertain(err: &anyhow::Error) -> bool {
        err.is::<TopologyUncertain>() || err.is::<RollbackFailed>()
    }

    #[cfg(test)]
    pub(crate) fn tag_topology_uncertain(err: anyhow::Error) -> anyhow::Error {
        err.context(TopologyUncertain)
    }

    pub(super) fn with_hw(
        host_id: String,
        config_path: PathBuf,
        config: PersistentConfig,
        on_change: Option<Arc<dyn Fn() + Send + Sync>>,
        hw: Arc<dyn VdisplayHw>,
    ) -> Self {
        Self {
            inner: Arc::new(ManagerInner {
                host_id,
                config_path,
                hw,
                op_lock: Mutex::new(()),
                driver_op_lock: Mutex::new(()),
                state: Mutex::new(State {
                    desired: DesiredTopology::default(),
                    live: HashMap::new(),
                    pending_target: None,
                    config,
                    driver_override: None,
                    driver_probe_cache: None,
                    drift_recheck_until: None,
                    persistent_replug_attempted: HashSet::new(),
                }),
                on_change: Mutex::new(on_change),
                restore_cancelled: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                wake: Condvar::new(),
                keepalive: Mutex::new(None),
            }),
        }
    }

    #[cfg(test)]
    pub(crate) fn empty_for_test() -> Self {
        Self::with_hw(
            "test-host".into(),
            PathBuf::new(),
            PersistentConfig::default(),
            None,
            Arc::new(RealHw),
        )
    }

    pub(super) fn start_keepalive(&self) -> Result<()> {
        let inner = self.inner.clone();
        let handle = thread::Builder::new()
            .name("vdisplay-keepalive".into())
            .spawn(move || {
                let mgr = VirtualDisplayManager { inner: inner.clone() };
                let mut last_maint = Instant::now();
                let mut last_drift_check = Instant::now();
                let mut st = inner.state.lock().unwrap();
                while !inner.stop.load(Ordering::Relaxed) {
                    if !st.has_active_lease() {
                        st = inner.wake.wait(st).unwrap();
                        continue;
                    }
                    let fast_recheck = match st.drift_recheck_until {
                        Some(until) if Instant::now() < until => true,
                        Some(_) => {
                            st.drift_recheck_until = None;
                            false
                        }
                        None => false,
                    };
                    drop(st);
                    if let Err(e) = inner.hw.sudo_ping() {
                        log!("vdisplay: keepalive ping failed: {e:#}");
                    }
                    if !inner.stop.load(Ordering::Relaxed)
                        && last_maint.elapsed() >= Duration::from_secs(5)
                    {
                        last_maint = Instant::now();
                        mgr.try_cleanup_expired();
                        mgr.try_reconcile_missing_persistent();
                    }
                    if !inner.stop.load(Ordering::Relaxed)
                        && (fast_recheck || last_drift_check.elapsed() >= Duration::from_secs(2))
                    {
                        last_drift_check = Instant::now();
                        mgr.try_calibrate_drifted_virtuals();
                    }
                    st = inner.state.lock().unwrap();
                    if !inner.stop.load(Ordering::Relaxed) {
                        let wait_dur = if st.drift_recheck_until.is_some_and(|t| Instant::now() < t)
                        {
                            Duration::from_millis(500)
                        } else {
                            Duration::from_secs(1)
                        };
                        st = inner.wake.wait_timeout(st, wait_dur).unwrap().0;
                    }
                }
            })
            .context("无法启动虚拟屏保活心跳线程")?;
        *self.inner.keepalive.lock().unwrap() = Some(handle);
        Ok(())
    }

    pub fn capabilities(&self) -> VdisplayCapabilities {
        VdisplayCapabilities {
            supported: self.driver_state(false) == DriverState::Installed,
            max_displays: MAX_VIRTUAL_DISPLAYS as u8,
        }
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.inner.on_change.lock().unwrap() = Some(cb);
    }

    fn notify(&self) {
        if let Some(cb) = self.inner.on_change.lock().unwrap().clone() {
            cb();
        }
    }

    pub fn driver_state(&self, fresh: bool) -> DriverState {
        {
            let st = self.inner.state.lock().unwrap();
            if let Some(ov) = st.driver_override.clone() {
                return ov;
            }
            if !fresh
                && let Some((at, ref cached)) = st.driver_probe_cache
                && at.elapsed() < Duration::from_secs(2)
            {
                return cached.clone();
            }
        }
        let probed = self.inner.hw.driver_probe();
        self.inner.state.lock().unwrap().driver_probe_cache = Some((Instant::now(), probed.clone()));
        probed
    }

    pub fn list(&self) -> Vec<VirtualDisplayInfo> {
        self.inner.state.lock().unwrap().list_infos()
    }

    pub fn is_protected(&self, id: &str) -> bool {
        self.inner.state.lock().unwrap().desired.is_protected(id)
    }

    pub fn protected_display_id(&self) -> Option<String> {
        let st = self.inner.state.lock().unwrap();
        (st.desired.physical_privacy && st.desired.virtuals.len() == 1)
            .then(|| st.desired.virtuals[0].id.clone())
    }

    pub fn has_active_physical_output(&self) -> bool {
        let keys: Vec<TargetKey> = {
            let st = self.inner.state.lock().unwrap();
            st.desired
                .virtuals
                .iter()
                .filter_map(|v| st.live.get(&v.id))
                .map(|l| TargetKey::from_parts(l.adapter_luid, l.target_id))
                .collect()
        };
        match self.inner.hw.query_config(QDC_ONLY_ACTIVE_PATHS) {
            Ok((paths, _)) => has_physical_active_output_keys(&paths, &keys),
            Err(_) => true,
        }
    }

    pub(crate) fn privacy_target_display_id(&self) -> Option<String> {
        let st = self.inner.state.lock().unwrap();
        if !st.desired.physical_privacy {
            return None;
        }
        st.desired
            .virtuals
            .iter()
            .find(|v| v.slot == 0)
            .or_else(|| st.desired.virtuals.first())
            .map(|v| v.id.clone())
    }

    pub fn is_physical_privacy_active(&self) -> bool {
        self.inner.state.lock().unwrap().desired.physical_privacy
    }

    pub fn is_physical_privacy_healthy(&self) -> bool {
        let (priv_on, keys) = {
            let st = self.inner.state.lock().unwrap();
            let keys: Vec<TargetKey> = st
                .desired
                .virtuals
                .iter()
                .filter_map(|v| st.live.get(&v.id))
                .map(|l| TargetKey::from_parts(l.adapter_luid, l.target_id))
                .collect();
            (st.desired.physical_privacy, keys)
        };
        if !priv_on || keys.is_empty() {
            log!("vdisplay: is_physical_privacy_healthy=false: priv_on={priv_on} keys={}", keys.len());
            return false;
        }
        let paths = match self.inner.hw.query_config(QDC_ONLY_ACTIVE_PATHS) {
            Ok((paths, _)) => paths,
            Err(e) => {
                log!("vdisplay: is_physical_privacy_healthy=false: query_config failed: {e:#}");
                return false;
            }
        };
        let virtual_active = keys.iter().any(|&k| paths.iter().any(|p| same_logical_target(p, k)));
        let physical_active = has_physical_active_output_keys(&paths, &keys);
        if paths.is_empty() || !virtual_active || physical_active {
            log!(
                "vdisplay: is_physical_privacy_healthy=false: active={} virtual_active={virtual_active} physical_active={physical_active}",
                paths.len(),
            );
            return false;
        }
        true
    }

    pub(crate) fn list_live_with_paths(&self, active_paths: &[ActivePath]) -> Vec<VirtualDisplayInfo> {
        let mut st = self.inner.state.lock().unwrap();
        let specs = st.desired.virtuals.clone();
        let mut live_out = Vec::with_capacity(specs.len());
        for spec in &specs {
            let Some(entry) = st.live.get_mut(&spec.id) else { continue };
            let key = TargetKey::from_parts(entry.adapter_luid, entry.target_id);
            if let Some(p) = active_paths
                .iter()
                .find(|p| same_logical_key(TargetKey::from_path(p), key))
            {
                if !p.device_name.is_empty()
                    && !entry.device_name.eq_ignore_ascii_case(&p.device_name)
                {
                    entry.device_name = p.device_name.clone();
                }
                live_out.push(st.build_info(spec));
            }
        }
        live_out.sort_by_key(|d| d.slot);
        live_out
    }

    pub(crate) fn with_stable_topology<T>(&self, f: impl FnOnce() -> T) -> T {
        let _op = self.inner.op_lock.lock().unwrap();
        f()
    }

    pub(crate) fn is_attaching(&self) -> bool {
        self.inner.state.lock().unwrap().pending_target.is_some()
    }

    pub(crate) fn attaching_device_names(&self) -> Vec<String> {
        let Some(target) = self.inner.state.lock().unwrap().pending_target else {
            return Vec::new();
        };
        list_active_paths()
            .into_iter()
            .filter(|p| same_logical_key(TargetKey::from_path(p), target) && !p.device_name.is_empty())
            .map(|p| p.device_name)
            .collect()
    }

    pub(crate) fn lock_for_dpi(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner.op_lock.lock().unwrap()
    }

    pub(crate) fn set_virtual_dpi(&self, id: &str, path: &ActivePath, percent: u16) -> Result<()> {
        // Never hold state lock across CCD/DPI I/O.
        let (slot, kind) = {
            let st = self.inner.state.lock().unwrap();
            let spec = st
                .desired
                .virtuals
                .iter()
                .find(|v| v.id == id)
                .context("Virtual display is no longer active")?;
            let live = st
                .live
                .get(id)
                .filter(|l| {
                    same_logical_key(
                        TargetKey::from_parts(l.adapter_luid, l.target_id),
                        TargetKey::from_path(path),
                    )
                })
                .context("Virtual display is no longer active")?;
            let _ = live;
            (spec.slot, spec.kind)
        };
        let applied = self.inner.hw.set_virtual_scale(path, percent)?;
        let mut st = self.inner.state.lock().unwrap();
        if st.desired.privacy_dpi.as_ref().is_some_and(|d| d.display_id == id) {
            st.desired.privacy_dpi = None;
        }
        if let Some(spec) = st.desired.virtuals.iter_mut().find(|v| v.id == id) {
            spec.mode.dpi_percent = applied;
        }
        if let Some(live) = st.live.get_mut(id) {
            live.observed.dpi_percent = applied;
        }
        if kind == DisplayKind::Persistent {
            let mut desired = st
                .config
                .displays
                .iter()
                .find(|d| d.slot == slot)
                .context("Persistent display entry missing")?
                .desired_spec();
            desired.dpi_percent = applied;
            st.config.upsert_persistent(slot, desired, &self.inner.config_path)?;
        }
        Ok(())
    }

    pub fn last_local_spec(&self) -> (u16, u16, u16) {
        let st = self.inner.state.lock().unwrap();
        (st.config.last_width, st.config.last_height, st.config.last_hz)
    }

    /// Single convergence engine: drives SudoVDA + CCD + mode/DPI to match `next`.
    /// Must be called while holding `self.inner.op_lock` and WITHOUT holding `self.inner.state`.
    pub(super) fn apply_locked(&self, next: DesiredTopology) -> Result<()> {
        self.apply_locked_cancelable(next, None)
    }

    fn apply_locked_cancelable(
        &self,
        mut next: DesiredTopology,
        cancel: Option<&AtomicBool>,
    ) -> Result<()> {
        next.virtuals.sort_by_key(|v| v.slot);
        let hw = &*self.inner.hw;
        let is_cancelled = || cancel.is_some_and(|c| c.load(Ordering::Acquire));

        let (prev_desired, mut working_live) = {
            let st = self.inner.state.lock().unwrap();
            (st.desired.clone(), st.live.clone())
        };

        let guard = PendingGuard { inner: &self.inner };
        let mut added_in_call = Vec::new();
        let mut did_add = false;

        // Step 1 (Reversible): add any new virtual displays via SudoVDA and wait for QDC_ALL_PATHS.
        let (initial_paths, initial_modes) = hw.query_config(QDC_ALL_PATHS)?;
        let prev_managed_keys: Vec<TargetKey> = prev_desired
            .virtuals
            .iter()
            .filter_map(|v| working_live.get(&v.id))
            .map(|l| TargetKey::from_parts(l.adapter_luid, l.target_id))
            .collect();
        let before = (!prev_desired.physical_privacy && !next.physical_privacy).then(|| PhysicalSnapshot {
            paths: initial_paths.iter().copied().filter(|p| {
                p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 && !is_headless_placeholder_path(p)
            }).collect(),
            modes: initial_modes,
            primary_dpi: None,
        });
        // ALL_PATHS includes inactive source alternatives for an active target.
        // Only targets that were available but had no active path were disabled.
        let mut disabled = Vec::new();
        if let Some(snap) = &before {
            for path in &initial_paths {
                if !is_physical_output_path_keys(path, &prev_managed_keys) {
                    continue;
                }
                let key = TargetKey::from_raw(path);
                if !snap.paths.iter().any(|p| same_logical_target(p, key))
                    && !disabled.iter().any(|&k| same_logical_key(k, key))
                {
                    disabled.push(key);
                }
            }
        }
        let rollback = |mut cause: anyhow::Error, added: &[(GUID, TargetKey)]| {
            for &(guid, _) in added.iter().rev() {
                if let Err(e) = hw.sudo_remove(guid) {
                    cause = cause.context(RollbackFailed(format!("撤销本次新增虚拟屏失败：{e:#}")));
                }
            }
            if let Some(before) = &before {
                let removed: Vec<_> = added.iter().map(|(_, k)| *k)
                    .chain(disabled.iter().copied()).collect();
                let deadline = hw.now() + Duration::from_millis(2500);
                if !before.paths.is_empty()
                    && let Err(e) = self.apply_normal_ccd(&[], &removed, Some(before), deadline, true)
                {
                    cause = cause.context(RollbackFailed(format!("未能确认原显示布局已恢复：{e:#}")));
                }
            }
            self.resync_from_hw_locked();
            cause
        };
        for spec in &next.virtuals {
            let already_ready = working_live.get(&spec.id).is_some_and(|l| {
                let key = TargetKey::from_parts(l.adapter_luid, l.target_id);
                find_ready_target_path_with(&initial_paths, key, &[], |a, t| {
                    hw.target_device_path(a, t)
                })
                .is_some()
            });
            if already_ready {
                continue;
            }
            if is_cancelled() {
                return Err(rollback(anyhow!("已取消开启物理隐私屏"), &added_in_call));
            }
            hw.before_driver_write();
            let _ = hw.sudo_ping();
            let out = hw.sudo_add(spec.mode, spec.guid).map_err(|e| rollback(e, &added_in_call))?;
            let key = TargetKey::from_parts(out.adapter_luid, out.target_id);
            guard.set_target(key);
            did_add = true;
            // SudoVDA can return an existing target during a service handoff.
            let existed = initial_paths.iter().any(|p| {
                same_logical_target(p, key)
                    && (p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 || p.targetInfo.targetAvailable.as_bool())
            }) || working_live.get(&spec.id).is_some_and(|old| {
                same_logical_key(TargetKey::from_parts(old.adapter_luid, old.target_id), key)
            });
            if !existed {
                added_in_call.push((spec.guid, key));
            }
            working_live.insert(
                spec.id.clone(),
                LiveDisplay {
                    device_name: String::new(),
                    adapter_luid: out.adapter_luid,
                    target_id: out.target_id,
                    observed: ObservedMode {
                        width: spec.mode.width,
                        height: spec.mode.height,
                        hz: spec.mode.hz,
                        dpi_percent: spec.mode.dpi_percent,
                    },
                },
            );
            self.wait_target_ready(key, Duration::from_secs(4), cancel)
                .map_err(|e| rollback(e.context("未写入拓扑前不可用：虚拟屏目标未就绪"), &added_in_call))?;
        }

        let desired_keys: Vec<TargetKey> = next
            .virtuals
            .iter()
            .filter_map(|v| working_live.get(&v.id))
            .map(|l| TargetKey::from_parts(l.adapter_luid, l.target_id))
            .collect();
        let removed_specs: Vec<VirtualSpec> = prev_desired
            .virtuals
            .iter()
            .filter(|old| !next.virtuals.iter().any(|n| n.id == old.id))
            .cloned()
            .collect();
        let mut removed_keys: Vec<TargetKey> = removed_specs
            .iter()
            .filter_map(|v| working_live.get(&v.id))
            .map(|l| TargetKey::from_parts(l.adapter_luid, l.target_id))
            .collect();

        // An inherited SudoVDA target can identify as HDMI until the driver returns its key.
        let mut physical = before.as_ref().filter(|_| did_add).cloned();
        if let Some(snap) = &mut physical {
            snap.paths.retain(|p| is_physical_output_path_keys(p, &prev_managed_keys)
                && !desired_keys.iter().any(|&k| same_logical_target(p, k)));
            removed_keys.extend(disabled.iter().copied().filter(|&key| {
                !desired_keys.iter().any(|&k| same_logical_key(k, key))
            }));
        }

        // Step 2: Converge CCD topology.
        let deadline = hw.now() + Duration::from_millis(2500);
        let mut privacy_ccd_applied = false;
        let entering = next.physical_privacy && !prev_desired.physical_privacy;
        let ccd_res = if next.physical_privacy {
            if entering
                && let Some(snapshot) = &next.physical_snapshot
                && let Some(percent) = snapshot.primary_dpi
                && let Some(primary) = next.virtuals.first()
                && let Some(&key) = desired_keys.first()
            {
                let existing = !added_in_call.iter().any(|(_, k)| same_logical_key(*k, key));
                let restore = if existing {
                    hw.query_config(QDC_ONLY_ACTIVE_PATHS)
                        .ok()
                        .and_then(|(active, _)| {
                            independent_path(&active, key).and_then(|path| {
                                hw.query_dpi(path.sourceInfo.adapterId, path.sourceInfo.id)
                            })
                        })
                } else {
                    None
                };
                next.privacy_dpi = Some(PrivacyDpi {
                    display_id: primary.id.clone(),
                    percent,
                    restore,
                });
            }
            self.apply_privacy_ccd(
                &desired_keys,
                Duration::from_millis(6000),
                &mut privacy_ccd_applied,
                cancel,
            )
        } else if prev_desired.physical_privacy {
            Ok(())
        } else if !desired_keys.is_empty() || !removed_keys.is_empty() {
            self.apply_normal_ccd(
                &desired_keys, &removed_keys, physical.as_ref(),
                deadline, false,
            ).map(|_| ())
        } else {
            Ok(())
        };

        if let Err(e) = ccd_res {
            let mut e = if did_add {
                rollback(e, &added_in_call)
            } else {
                self.resync_from_hw_locked();
                e
            };
            if privacy_ccd_applied || (prev_desired.physical_privacy && next.physical_privacy) {
                let mut st = self.inner.state.lock().unwrap();
                if st.desired.physical_snapshot.is_none() {
                    st.desired.physical_snapshot = next.physical_snapshot;
                }
                st.desired.physical_privacy = true;
                e = e.context(TopologyUncertain);
            }
            return Err(e);
        }

        // Step 3 (Irreversible last): sudo_remove removed virtual displays.
        // Judge success directly from sudo_remove's return value (not confirm_target_removed on inactive paths).
        let mut remove_err: Option<anyhow::Error> = None;
        for spec in &removed_specs {
            match hw.sudo_remove(spec.guid) {
                Ok(()) => {
                    working_live.remove(&spec.id);
                }
                Err(e) => {
                    log!("vdisplay: sudo_remove({}) failed: {e:#}", spec.id);
                    if remove_err.is_none() {
                        remove_err = Some(e.context("驱动未能关闭虚拟屏"));
                    }
                    // Keep in `next.virtuals` so memory reflects actual driver state.
                    if !next.virtuals.iter().any(|v| v.id == spec.id) {
                        next.virtuals.push(spec.clone());
                    }
                }
            }
        }
        next.virtuals.sort_by_key(|v| v.slot);

        // When exiting physical privacy with 0 remaining virtual displays, Windows usually
        // restores its saved database topology automatically on sudo_remove; if not, restore snapshot.
        let mut exit_restore_err: Option<anyhow::Error> = None;
        if prev_desired.physical_privacy && !next.physical_privacy && remove_err.is_none() {
            if next.virtuals.is_empty() {
                let is_physical_back = |snap_ref: Option<&PhysicalSnapshot>| -> bool {
                    let Ok((active, _)) = hw.query_config(QDC_ONLY_ACTIVE_PATHS) else {
                        return false;
                    };
                    match snap_ref {
                        Some(snap) if !snap.paths.is_empty() => {
                            let all = hw.query_config(QDC_ALL_PATHS).map(|(p, _)| p).unwrap_or_default();
                            snapshot_physicals_restored(snap, &active, &all)
                        }
                        _ => has_physical_active_output_keys(&active, &[]),
                    }
                };
                let deadline = hw.now() + Duration::from_millis(1500);
                let mut physical_back = false;
                let snap_ref = prev_desired.physical_snapshot.as_ref();
                while hw.now() < deadline {
                    if is_physical_back(snap_ref) {
                        physical_back = true;
                        break;
                    }
                    hw.sleep(Duration::from_millis(75));
                }
                if !physical_back {
                    let rc = hw.restore_database_current();
                    if rc == ERROR_SUCCESS.0 as i32 {
                        let db_deadline = hw.now() + Duration::from_millis(500);
                        while hw.now() < db_deadline {
                            if is_physical_back(snap_ref) {
                                physical_back = true;
                                break;
                            }
                            hw.sleep(Duration::from_millis(75));
                        }
                    } else {
                        log!("vdisplay: SDC_USE_DATABASE_CURRENT restore failed: rc={rc}");
                    }
                }
                if !physical_back
                    && let Some(snap) = snap_ref
                    && !snap.paths.is_empty()
                    && let Err(e) =
                        self.restore_non_privacy_ccd(Some(snap), &[], &[], Duration::from_millis(1500))
                {
                    exit_restore_err = Some(e);
                }
            } else {
                if !removed_keys.is_empty() {
                    let deadline = hw.now() + Duration::from_millis(1500);
                    while hw.now() < deadline {
                        let Ok((all, _)) = hw.query_config(QDC_ALL_PATHS) else {
                            break;
                        };
                        let still_present = removed_keys.iter().any(|&rk| {
                            all.iter().any(|p| {
                                same_logical_target(p, rk) && p.targetInfo.targetAvailable.as_bool()
                            })
                        });
                        if !still_present {
                            break;
                        }
                        hw.sleep(Duration::from_millis(75));
                    }
                }
                if let Err(e) = self.restore_non_privacy_ccd(
                    prev_desired.physical_snapshot.as_ref(),
                    &desired_keys,
                    &removed_keys,
                    Duration::from_millis(2500),
                ) {
                    exit_restore_err = Some(e);
                }
            }
        }

        if prev_desired.physical_privacy
            && !next.physical_privacy
            && (remove_err.is_some() || exit_restore_err.is_some())
        {
            next.physical_privacy = true;
            next.physical_snapshot = prev_desired.physical_snapshot;
        }

        // Step 4: Full-fleet idempotent mode & DPI calibration for all active managed virtual displays.
        if let Err(e) = self.calibrate_layout(
            &mut next, &mut working_live, &desired_keys, &removed_keys, physical.as_ref(),
        ) {
            if removed_specs.is_empty() {
                return Err(rollback(e, &added_in_call));
            }
            // A completed removal cannot be undone. Commit the actual remaining set.
            remove_err.get_or_insert(e);
        }

        // Step 4.5: Under physical privacy, Step 3 (PnP departure) or Step 4 (GDI mode/DPI calibration)
        // can wake physical monitors on some GPUs. Re-isolate them inside op_lock before releasing it
        // (fast no-op when CCD is already clean).
        let mut reisolate_err: Option<anyhow::Error> = None;
        if next.physical_privacy {
            let final_keys: Vec<TargetKey> = next
                .virtuals
                .iter()
                .filter_map(|v| working_live.get(&v.id))
                .map(|l| TargetKey::from_parts(l.adapter_luid, l.target_id))
                .collect();
            if !final_keys.is_empty()
                && let Err(e) = self.apply_privacy_ccd(
                    &final_keys,
                    Duration::from_millis(3000),
                    &mut privacy_ccd_applied,
                    None,
                )
            {
                log!("vdisplay: post-calibrate physical privacy re-isolation failed: {e:#}");
                reisolate_err = Some(e.context(TopologyUncertain));
            }
        }

        // Do not lend a removed target's scale to a future reuse of its GUID.
        // A surviving target keeps its restore value until readback confirms it.
        if next.privacy_dpi.as_ref().is_some_and(|d| !next.virtuals.iter().any(|v| v.id == d.display_id)) {
            next.privacy_dpi = None;
        } else if !next.physical_privacy && next.privacy_dpi.is_some() {
            exit_restore_err = Some(anyhow!("物理屏已恢复，但未能确认虚拟屏的原始缩放"));
        }

        // Step 5: Commit state.
        {
            let mut st = self.inner.state.lock().unwrap();
            st.pending_target = None;
            if !removed_specs.is_empty() && !next.virtuals.is_empty() {
                st.drift_recheck_until = Some(Instant::now() + Duration::from_secs(3));
            }
            st.desired = next;
            st.live = working_live;
            st.persistent_replug_attempted.clear();
        }
        drop(guard);
        self.inner.wake.notify_all();
        self.notify();

        if let Some(e) = reisolate_err.or(remove_err).or(exit_restore_err) {
            return Err(e);
        }
        Ok(())
    }

    fn resync_from_hw_locked(&self) {
        let hw = &*self.inner.hw;
        let Ok((active, _)) = hw.query_config(QDC_ONLY_ACTIVE_PATHS) else {
            return;
        };
        let all = hw.query_config(QDC_ALL_PATHS).map(|(p, _)| p).unwrap_or_default();
        let mut st = self.inner.state.lock().unwrap();
        let keys: Vec<(String, TargetKey)> = st
            .desired
            .virtuals
            .iter()
            .filter_map(|v| {
                st.live
                    .get(&v.id)
                    .map(|l| (v.id.clone(), TargetKey::from_parts(l.adapter_luid, l.target_id)))
            })
            .collect();
        for (id, key) in &keys {
            if let Some(p) = active.iter().find(|p| same_logical_target(p, *key)) {
                if let Some(l) = st.live.get_mut(id) {
                    l.adapter_luid = p.targetInfo.adapterId;
                    if (p.targetInfo.id & 0xFF00_0000) == 0 {
                        l.target_id = p.targetInfo.id;
                    }
                    if let Some(name) = hw.source_device_name(p)
                        && !name.is_empty()
                    {
                        l.device_name = name;
                    }
                }
            }
        }
        let managed_keys: Vec<TargetKey> = keys.iter().map(|(_, k)| *k).collect();
        if st.desired.physical_privacy {
            let physicals_restored = match st.desired.physical_snapshot.as_ref() {
                Some(snap) if !snap.paths.is_empty() => {
                    snapshot_physicals_restored(snap, &active, &all)
                }
                _ => has_physical_active_output_keys(&active, &managed_keys),
            };
            if physicals_restored {
                st.desired.physical_privacy = false;
            }
        }
    }

    fn wait_target_ready(
        &self,
        key: TargetKey,
        timeout: Duration,
        cancel: Option<&AtomicBool>,
    ) -> Result<DISPLAYCONFIG_PATH_INFO> {
        let hw = &*self.inner.hw;
        let deadline = hw.now() + timeout;
        let mut last_ping = hw.now();
        loop {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                bail!("已取消等待虚拟屏就绪");
            }
            let (all, _) = hw.query_config(QDC_ALL_PATHS)?;
            if let Some(p) =
                find_ready_target_path_with(&all, key, &[], |a, t| hw.target_device_path(a, t))
            {
                return Ok(p);
            }
            let now = hw.now();
            if now >= deadline {
                bail!("目标 {} 在 {} ms 内未就绪", key.target_id, timeout.as_millis());
            }
            if now.saturating_duration_since(last_ping) >= Duration::from_secs(1) {
                let _ = hw.sudo_ping();
                last_ping = now;
            }
            hw.sleep(Duration::from_millis(75));
        }
    }

    fn apply_privacy_ccd(
        &self,
        required: &[TargetKey],
        timeout: Duration,
        applied_once: &mut bool,
        cancel: Option<&AtomicBool>,
    ) -> Result<()> {
        if required.is_empty() {
            bail!("未指定隔离目标");
        }
        let hw = &*self.inner.hw;
        let started = hw.now();
        let deadline = started + timeout;
        let mut last_rc = None;
        let mut last_step: &'static str = "none";
        loop {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                if *applied_once {
                    bail!("已写入独占拓扑后被取消，状态未证实");
                }
                bail!("已取消开启物理隐私屏");
            }
            let (active, _) = hw.query_config(QDC_ONLY_ACTIVE_PATHS)?;
            let pred = if !matches_exact_targets(&active, required) {
                "exact_targets"
            } else if !managed_sources_distinct(&active, required) {
                "sources_distinct"
            } else if has_physical_active_output_keys(&active, required) {
                "physical_active"
            } else {
                return Ok(());
            };
            if hw.now() >= deadline {
                log!(
                    "vdisplay: ccd_timeout fn=apply_privacy_ccd pred={pred} step={last_step} last_rc={last_rc:?} elapsed_ms={} desktop={} active={} desired={} applied_once={}",
                    hw.now().saturating_duration_since(started).as_millis(),
                    hw.desktop_status(),
                    active.len(),
                    required.len(),
                    *applied_once,
                );
                if *applied_once {
                    bail!(
                        "已写入独占拓扑但状态未证实：当前活动路径数为 {}，期望 {}",
                        active.len(),
                        required.len()
                    );
                }
                match last_rc {
                    Some(rc) => bail!("未写入拓扑前不可用：独占 SetDisplayConfig 返回 {rc}"),
                    None => bail!("未写入拓扑前不可用：未能凑齐隔离虚拟屏路径"),
                }
            }
            let (all, mut modes) = hw.query_config(QDC_ALL_PATHS)?;
            let mut plan: Vec<DISPLAYCONFIG_PATH_INFO> = Vec::with_capacity(required.len());
            let mut pending: Vec<TargetKey> = Vec::new();
            let mut uses_modes = false;
            for &key in required {
                if let Some(mut p) = all.iter().copied().find(|p| {
                    (p.flags & DISPLAYCONFIG_PATH_ACTIVE) != 0
                        && p.targetInfo.targetAvailable.as_bool()
                        && same_luid(p.sourceInfo.adapterId, p.targetInfo.adapterId)
                        && same_logical_target(p, key)
                        && source_unused(p, &plan)
                }) {
                    if p.targetInfo.id != key.target_id {
                        p.targetInfo.id = key.target_id;
                        p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                    }
                    // A target-ID alias does not invalidate the calibrated source mode.
                    p.flags |= DISPLAYCONFIG_PATH_ACTIVE;
                    uses_modes = true;
                    plan.push(p);
                } else {
                    pending.push(key);
                }
            }
            for key in pending {
                if let Some(mut p) =
                    find_ready_target_path_with(&all, key, &plan, |a, t| hw.target_device_path(a, t))
                {
                    p.flags = DISPLAYCONFIG_PATH_ACTIVE;
                    p.targetInfo.id = key.target_id;
                    p.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                    p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                    plan.push(p);
                }
            }
            if plan.len() == required.len() {
                let rc = apply_ccd_plan(hw, &mut plan, &mut modes, uses_modes);
                if rc == ERROR_SUCCESS.0 as i32 {
                    *applied_once = true;
                    let settle_deadline =
                        (hw.now() + Duration::from_millis(1000)).min(deadline);
                    while hw.now() < settle_deadline {
                        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                            bail!("已写入独占拓扑后被取消，状态未证实");
                        }
                        hw.sleep(Duration::from_millis(100));
                        if let Ok((active, _)) = hw.query_config(QDC_ONLY_ACTIVE_PATHS)
                            && matches_exact_targets(&active, required)
                            && managed_sources_distinct(&active, required)
                            && !has_physical_active_output_keys(&active, required)
                        {
                            return Ok(());
                        }
                    }
                    last_step = "post_apply_verify";
                    if hw.now() < deadline {
                        let _ = hw.sudo_ping();
                    }
                    continue;
                } else {
                    last_rc = Some(rc);
                    last_step = "sdc_err";
                }
            } else {
                last_step = "plan_incomplete";
            }
            let _ = hw.sudo_ping();
            hw.sleep(Duration::from_millis(120));
        }
    }

    /// Returns whether Windows had to reapply the layout.
    fn apply_normal_ccd(
        &self,
        desired_keys: &[TargetKey],
        removed_keys: &[TargetKey],
        physical: Option<&PhysicalSnapshot>,
        deadline: Instant,
        settle: bool,
    ) -> Result<bool> {
        let hw = &*self.inner.hw;
        let started = hw.now();
        let mut applied = false;
        let mut last_rc = None;
        let mut last_fail: &'static str = "none";
        let mut last_step: &'static str = "none";
        let mut last_active_len = 0usize;
        let samples = if settle { 3 } else { 1 };
        loop {
            for n in 1..=samples {
                let (active, mut modes) = hw.query_config(QDC_ONLY_ACTIVE_PATHS)?;
                last_active_len = active.len();
                let failed = if removed_keys.iter().any(|&k| active.iter().any(|p| same_logical_target(p, k))) {
                    Some("removed_present")
                } else if !managed_sources_distinct(&active, desired_keys) {
                    Some("sources_distinct")
                } else if physical.is_some_and(|s| !physical_layout_matches(s, &active, &modes)) {
                    Some("physical_layout")
                } else if physical.is_some_and(|_| place_extended_sources(&active, &mut modes, desired_keys)) {
                    Some("extended_pos")
                } else {
                    None
                };
                if let Some(pred) = failed {
                    last_fail = pred;
                    break;
                }
                if n == samples {
                    return Ok(applied);
                }
                if hw.now() >= deadline {
                    log!(
                        "vdisplay: ccd_timeout fn=apply_normal_ccd pred=settle_timeout step={last_step} last_rc={last_rc:?} elapsed_ms={} desktop={} active={} desired={}",
                        hw.now().saturating_duration_since(started).as_millis(),
                        hw.desktop_status(),
                        last_active_len,
                        desired_keys.len(),
                    );
                    bail!("校准后未能确认显示布局稳定");
                }
                hw.sleep(Duration::from_millis(75));
            }
            if hw.now() >= deadline {
                log!(
                    "vdisplay: ccd_timeout fn=apply_normal_ccd pred={last_fail} step={last_step} last_rc={last_rc:?} elapsed_ms={} desktop={} active={} desired={}",
                    hw.now().saturating_duration_since(started).as_millis(),
                    hw.desktop_status(),
                    last_active_len,
                    desired_keys.len(),
                );
                match last_rc {
                    Some(rc) => bail!("设置显示拓扑失败：SetDisplayConfig 返回 {rc}"),
                    None => bail!("未能确认原物理屏布局及虚拟屏独立显示源"),
                }
            }

            let (all, current_modes) = hw.query_config(QDC_ALL_PATHS)?;
            let (mut plan, mut modes) = (Vec::new(), Vec::new());
            let mut current_indices = HashMap::new();
            if physical.is_some_and(|snap| {
                append_snapshot_paths(snap, &all, &mut plan, &mut modes, |_| false, true).1
            }) {
                last_step = "snapshot_missing";
                hw.sleep(Duration::from_millis(120));
                continue;
            }

            // Retain unrelated active paths, but not a cross-adapter alias of a managed target.
            let managed_paths: Vec<_> = desired_keys.iter().chain(removed_keys)
                .filter_map(|k| hw.target_device_path(k.luid(), k.target_id)).collect();
            for &p in &all {
                if p.flags & DISPLAYCONFIG_PATH_ACTIVE == 0 || is_headless_placeholder_path(&p)
                    || plan.iter().any(|q| same_logical_target(q, TargetKey::from_raw(&p)))
                    || desired_keys.iter().chain(removed_keys).any(|&k| same_logical_target(&p, k))
                    || hw.target_device_path(p.targetInfo.adapterId, p.targetInfo.id)
                        .is_some_and(|name| managed_paths.contains(&name))
                {
                    continue;
                }
                plan.push(remap_path_modes(p, &current_modes, &mut modes, &mut current_indices));
            }
            let missing = append_desired_paths(
                hw, desired_keys, &all, &current_modes, &mut plan, &mut modes, &mut current_indices,
            );
            if !missing {
                if plan.is_empty() {
                    return Ok(applied); // Last headless virtual is removed by the driver in step 3.
                }
                let uses_modes = !modes.is_empty();
                if physical.is_some() {
                    place_extended_sources(&plan, &mut modes, desired_keys);
                }
                // Never retry a known physical layout by stripping its modes.
                let allow_reset = physical.is_none_or(|s| s.paths.is_empty());
                let rc = submit_ccd_plan(hw, &mut plan, &mut modes, uses_modes, allow_reset);
                applied |= rc == ERROR_SUCCESS.0 as i32;
                if rc != ERROR_SUCCESS.0 as i32 {
                    last_rc = Some(rc);
                    last_step = "sdc_err";
                } else {
                    last_rc = None;
                    last_step = "applied";
                }
            } else {
                last_step = "desired_missing";
            }
            hw.sleep(Duration::from_millis(120));
        }
    }

    fn restore_non_privacy_ccd(
        &self,
        snapshot: Option<&PhysicalSnapshot>,
        desired_keys: &[TargetKey],
        removed_keys: &[TargetKey],
        timeout: Duration,
    ) -> Result<()> {
        let hw = &*self.inner.hw;
        let started = hw.now();
        let deadline = started + timeout;
        let mut last_rc = None;
        loop {
            let (all, current_modes) = hw.query_config(QDC_ALL_PATHS)?;
            let (mut plan, mut modes) = (Vec::new(), Vec::new());
            let snap_expected = snapshot.is_some_and(|snap| {
                let skip = |key| desired_keys.iter().chain(removed_keys).any(|&k| same_logical_key(key, k));
                append_snapshot_paths(snap, &all, &mut plan, &mut modes, skip, false).0
            });
            let missing = append_desired_paths(
                hw, desired_keys, &all, &current_modes, &mut plan, &mut modes, &mut HashMap::new(),
            );

            let last_fail = if !missing && !plan.is_empty() {
                // Returning the physical primary to (0,0) displaces its virtual stand-in.
                if snap_expected {
                    place_extended_sources(&plan, &mut modes, desired_keys);
                }
                let uses_modes = !modes.is_empty();
                let rc = apply_ccd_plan(hw, &mut plan, &mut modes, uses_modes);
                if rc == ERROR_SUCCESS.0 as i32 {
                    return Ok(());
                }
                last_rc = Some(rc);
                "sdc_err"
            } else if plan.is_empty() && desired_keys.is_empty() && !snap_expected {
                return Ok(());
            } else if missing {
                "desired_missing"
            } else {
                "plan_empty"
            };

            if hw.now() >= deadline {
                let active_len = all.iter().filter(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0).count();
                log!(
                    "vdisplay: ccd_timeout fn=restore_non_privacy_ccd pred={last_fail} last_rc={last_rc:?} elapsed_ms={} desktop={} active={} desired={}",
                    hw.now().saturating_duration_since(started).as_millis(),
                    hw.desktop_status(),
                    active_len,
                    desired_keys.len(),
                );
                match last_rc {
                    Some(rc) => bail!("退出隐私屏恢复显示拓扑失败：SetDisplayConfig 返回 {rc}"),
                    None => bail!("退出隐私屏未能恢复显示拓扑"),
                }
            }
            hw.sleep(Duration::from_millis(120));
        }
    }

    fn calibrate_layout(
        &self,
        desired: &mut DesiredTopology,
        live: &mut HashMap<String, LiveDisplay>,
        keys: &[TargetKey],
        removed: &[TargetKey],
        physical: Option<&PhysicalSnapshot>,
    ) -> Result<()> {
        self.calibrate_all_virtuals(desired, live);
        if physical.is_some() {
            let deadline = self.inner.hw.now() + Duration::from_millis(2500);
            // A repair can reset virtual modes, so verify the layout after the last mode write.
            while self.apply_normal_ccd(keys, removed, physical, deadline, true)? {
                self.calibrate_all_virtuals(desired, live);
            }
        }
        Ok(())
    }

    fn calibrate_all_virtuals(
        &self,
        desired: &mut DesiredTopology,
        live: &mut HashMap<String, LiveDisplay>,
    ) {
        if desired.virtuals.is_empty() {
            return;
        }
        let hw = &*self.inner.hw;
        let Ok((active, _)) = hw
            .query_config(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)
            .or_else(|_| hw.query_config(QDC_ONLY_ACTIVE_PATHS))
        else {
            return;
        };
        for spec in &desired.virtuals {
            let Some(entry) = live.get_mut(&spec.id) else {
                continue;
            };
            let key = TargetKey::from_parts(entry.adapter_luid, entry.target_id);
            // Mode and DPI are per source. Never calibrate a physical clone through its virtual alias.
            let Some(path) = independent_path(&active, key) else {
                continue;
            };
            let percent = desired.effective_dpi(spec);
            let persist = spec.kind == DisplayKind::Persistent && !desired.physical_privacy;
            match self.calibrate_virtual(spec, path, entry, percent, persist) {
                Ok(()) => {
                    if let Some(d) = desired.privacy_dpi.as_mut().filter(|d| d.display_id == spec.id) {
                        if desired.physical_privacy {
                            d.percent = entry.observed.dpi_percent;
                        } else if spec.mode.dpi_percent > 0 || d.restore.is_none_or(|old| old == entry.observed.dpi_percent) {
                            desired.privacy_dpi = None;
                        }
                    }
                }
                Err(e) => log!("vdisplay: calibrate {} failed: {e:#}", spec.id),
            }
        }
    }

    fn calibrate_virtual(
        &self, spec: &VirtualSpec, path: &DISPLAYCONFIG_PATH_INFO, entry: &mut LiveDisplay,
        percent: u16, persist: bool,
    ) -> Result<()> {
        let hw = &*self.inner.hw;
        entry.adapter_luid = path.targetInfo.adapterId;
        if path.targetInfo.id & 0xFF00_0000 == 0 {
            entry.target_id = path.targetInfo.id;
        }
        let mode = hw.source_device_name(path).filter(|n| !n.is_empty())
            .context("虚拟屏显示源名称不可用").and_then(|name| {
                entry.device_name = name;
                let s = spec.mode;
                let result = hw.apply_mode(&entry.device_name, s.width.into(), s.height.into(), s.hz.into(), persist);
                if let Some(m) = hw.query_mode(&entry.device_name) {
                    entry.observed.width = m.width as u16;
                    entry.observed.height = m.height as u16;
                    entry.observed.hz = crate::monitors::normalize_refresh_hz(m.hz);
                }
                result
            });
        entry.observed.dpi_percent = self.calibrate_dpi(TargetKey::from_parts(entry.adapter_luid, entry.target_id), percent)?;
        mode
    }

    fn calibrate_dpi(&self, key: TargetKey, percent: u16) -> Result<u16> {
        let hw = &*self.inner.hw;
        // GDI can change the topology. Resolve the independent source after the mode change.
        let (active, _) = hw.query_config(QDC_ONLY_ACTIVE_PATHS)?;
        let s = &independent_path(&active, key).context("虚拟屏没有独立显示源")?.sourceInfo;
        let current = hw.query_dpi(s.adapterId, s.id);
        let want = snap_dpi(percent);
        if percent == 0 || current == Some(want) {
            return Ok(current.unwrap_or(0));
        }
        // Only accept a different readback at the actual system limit.
        let applied = hw.apply_dpi(s.adapterId, s.id, want);
        if applied != ccd::DpiApply::Failed && let Some((n, min, max)) = hw.dpi_info(s.adapterId, s.id)
            && n == want.clamp(min, max)
        {
            return Ok(n);
        }
        bail!("未能确认虚拟屏缩放 {want}%")
    }

    fn capture_physical_snapshot(&self, managed_keys: &[TargetKey]) -> Option<PhysicalSnapshot> {
        let (paths, modes) = self.inner.hw.query_config(QDC_ONLY_ACTIVE_PATHS).ok()?;
        let phys: Vec<_> = paths
            .into_iter()
            .filter(|p| is_physical_output_path_keys(p, managed_keys))
            .collect();
        let primary_dpi = phys.iter().find(|p| matches!(ccd::source_rect(p, &modes), Some((0, 0, _, _))))
            .and_then(|p| self.inner.hw.query_dpi(p.sourceInfo.adapterId, p.sourceInfo.id))
            .filter(|&dpi| dpi > 0);
        (!phys.is_empty()).then_some(PhysicalSnapshot { paths: phys, modes, primary_dpi })
    }

    pub fn set_physical_privacy(
        &self,
        on: bool,
        peer_id: &str,
        peer_name: &str,
        fallback_spec: DesiredSpec,
    ) -> Result<Option<String>> {
        self.set_physical_privacy_with_restore(on, peer_id, peer_name, fallback_spec, &[], None)
    }

    pub fn set_physical_privacy_with_restore(
        &self,
        on: bool,
        peer_id: &str,
        peer_name: &str,
        fallback_spec: DesiredSpec,
        restore: &[crate::proto::VdisplaySpec],
        cancel: Option<&AtomicBool>,
    ) -> Result<Option<String>> {
        let _op = self.inner.op_lock.lock().unwrap();
        if on {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                bail!("已取消开启物理隐私屏");
            }
            let (width, height, hz) =
                validate_spec(fallback_spec.width, fallback_spec.height, fallback_spec.hz)?;
            let spec = DesiredSpec { width, height, hz, dpi_percent: fallback_spec.dpi_percent };
            if self.inner.hw.driver_probe() != DriverState::Installed {
                bail!("未安装虚拟屏驱动");
            }
            let _ = self.cleanup_expired_locked();
            let (displays, desired_specs, mut next, saved_cfg, managed_keys) = {
                let st = self.inner.state.lock().unwrap();
                let desired_specs: HashMap<String, DesiredSpec> = st
                    .desired
                    .virtuals
                    .iter()
                    .map(|v| (v.id.clone(), v.mode))
                    .collect();
                let keys: Vec<TargetKey> = st
                    .desired
                    .virtuals
                    .iter()
                    .filter_map(|v| st.live.get(&v.id))
                    .map(|l| TargetKey::from_parts(l.adapter_luid, l.target_id))
                    .collect();
                (
                    st.list_infos(),
                    desired_specs,
                    st.desired.clone(),
                    st.config.displays.clone(),
                    keys,
                )
            };
            if next.physical_privacy && self.is_physical_privacy_healthy() {
                return Ok(next.virtuals.first().map(|v| v.id.clone()));
            }
            if next.physical_snapshot.is_none() {
                next.physical_snapshot = self.capture_physical_snapshot(&managed_keys);
            }
            next.physical_privacy = true;
            let req = &restore[..restore.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
            if !req.is_empty() {
                let plan = plan_remote_restore_with_desired(
                    &displays,
                    &desired_specs,
                    peer_id,
                    req,
                    MAX_VIRTUAL_DISPLAYS,
                );
                for (_, s) in &plan.to_create {
                    let Ok((w, h, r)) = validate_spec(s.width, s.height, s.hz) else {
                        continue;
                    };
                    let Some(slot) = next_free_remote_slot(&next.virtuals, &saved_cfg) else {
                        break;
                    };
                    let peer_slot = next_free_peer_slot(&next.virtuals, peer_id);
                    let guid = derive_remote_guid(peer_id, peer_slot);
                    next.virtuals.push(VirtualSpec {
                        slot,
                        id: guid_to_string(&guid),
                        guid,
                        mode: DesiredSpec { width: w, height: h, hz: r, dpi_percent: s.dpi_percent },
                        kind: DisplayKind::Temporary,
                        source: DisplaySource::Remote {
                            peer_id: peer_id.into(),
                            peer_name: peer_name.into(),
                        },
                        peer_slot,
                        expires_at: None,
                    });
                }
            }
            if next.virtuals.is_empty() {
                let guid = derive_privacy_guid(&self.inner.host_id);
                next.virtuals.push(VirtualSpec {
                    slot: 0,
                    id: guid_to_string(&guid),
                    guid,
                    mode: spec,
                    kind: DisplayKind::Auto,
                    source: DisplaySource::Remote {
                        peer_id: peer_id.into(),
                        peer_name: peer_name.into(),
                    },
                    peer_slot: 0,
                    expires_at: None,
                });
            }
            self.apply_locked_cancelable(next, cancel)?;
            let primary_id = self
                .inner
                .state
                .lock()
                .unwrap()
                .desired
                .virtuals
                .first()
                .map(|v| v.id.clone());
            Ok(primary_id)
        } else {
            let mut next = self.inner.state.lock().unwrap().desired.clone();
            if !next.physical_privacy
                && !next.virtuals.iter().any(|v| v.slot == 0)
                && next.physical_snapshot.is_none()
                && next.privacy_dpi.is_none()
            {
                return Ok(None);
            }
            next.physical_privacy = false;
            next.physical_snapshot = None;
            next.virtuals.retain(|v| v.slot != 0);
            self.apply_locked(next)?;
            // Re-check any temporary displays whose grace expired while protected under privacy.
            let _ = self.cleanup_expired_locked();
            Ok(None)
        }
    }

    pub fn reconcile(&self) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        let next = self.inner.state.lock().unwrap().desired.clone();
        if next.virtuals.is_empty() && !next.physical_privacy {
            return Ok(());
        }
        self.apply_locked(next)
    }

    pub fn add_persistent(&self, width: u16, height: u16, hz: u16) -> Result<VirtualDisplayInfo> {
        let (width, height, hz) = validate_spec(width, height, hz)?;
        let _op = self.inner.op_lock.lock().unwrap();
        self.create_persistent_locked(DesiredSpec { width, height, hz, dpi_percent: 0 })
    }

    fn create_persistent_locked(&self, desired: DesiredSpec) -> Result<VirtualDisplayInfo> {
        if self.inner.hw.driver_probe() != DriverState::Installed {
            bail!("未安装虚拟屏驱动（请先运行 vdisplay install 或在插件页安装）");
        }
        let (slot, mut next) = {
            let st = self.inner.state.lock().unwrap();
            if st.desired.normal_count() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
            let s = next_free_persistent_slot(&st.desired.virtuals, &st.config.displays)
                .ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?;
            (s, st.desired.clone())
        };
        let guid = derive_persistent_guid(&self.inner.host_id, slot);
        let id = guid_to_string(&guid);
        next.virtuals.push(VirtualSpec {
            slot,
            id: id.clone(),
            guid,
            mode: desired,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        });
        self.apply_locked(next)?;
        let (info, save_res) = {
            let mut st = self.inner.state.lock().unwrap();
            let save_res = st.config.upsert_persistent(slot, desired, &self.inner.config_path);
            let info = st
                .desired
                .virtuals
                .iter()
                .find(|v| v.id == id)
                .map(|v| st.build_info(v))
                .context("虚拟屏创建后状态丢失")?;
            (info, save_res)
        };
        save_res.context("虚拟屏已创建，但保存常驻配置失败（重启后不会自动恢复）")?;
        Ok(info)
    }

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
        let (width, height, hz) = validate_spec(width, height, hz)?;
        let _op = self.inner.op_lock.lock().unwrap();
        let _ = self.cleanup_expired_locked();
        if self.inner.hw.driver_probe() != DriverState::Installed {
            bail!("对方未安装虚拟屏驱动");
        }
        let (slot, peer_slot, mut next) = {
            let st = self.inner.state.lock().unwrap();
            if st.desired.normal_count() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
            let slot = next_free_remote_slot(&st.desired.virtuals, &st.config.displays)
                .ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?;
            let peer_slot = next_free_peer_slot(&st.desired.virtuals, peer_id);
            (slot, peer_slot, st.desired.clone())
        };
        let guid = derive_remote_guid(peer_id, peer_slot);
        let id = guid_to_string(&guid);
        next.virtuals.push(VirtualSpec {
            slot,
            id: id.clone(),
            guid,
            mode: DesiredSpec { width, height, hz, dpi_percent },
            kind,
            source: DisplaySource::Remote {
                peer_id: peer_id.into(),
                peer_name: peer_name.into(),
            },
            peer_slot,
            expires_at: None,
        });
        self.apply_locked(next)?;
        let st = self.inner.state.lock().unwrap();
        st.desired
            .virtuals
            .iter()
            .find(|v| v.id == id)
            .map(|v| st.build_info(v))
            .context("虚拟屏创建后状态丢失")
    }

    pub fn close_by_slot(&self, slot: u8) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        let live_id = {
            self.inner
                .state
                .lock()
                .unwrap()
                .desired
                .virtuals
                .iter()
                .find(|d| d.slot == slot)
                .map(|d| d.id.clone())
        };
        if let Some(id) = live_id {
            return self
                .close_by_id_locked(&id)?
                .with_context(|| format!("虚拟屏不存在: {id}"));
        }
        let guid = derive_persistent_guid(&self.inner.host_id, slot);
        let saved = {
            let mut st = self.inner.state.lock().unwrap();
            st.config
                .remove_persistent(slot, &self.inner.config_path)?
                .with_context(|| format!("没有序号为 {slot} 的虚拟屏"))?
        };
        let _ = self.inner.hw.sudo_remove(guid);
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
            protected: false,
        })
    }

    pub fn close_by_id_if_present(&self, id: &str) -> Result<Option<VirtualDisplayInfo>> {
        let _op = self.inner.op_lock.lock().unwrap();
        self.close_by_id_locked(id)
    }

    fn close_by_id_locked(&self, id: &str) -> Result<Option<VirtualDisplayInfo>> {
        let (item_info, mut next) = {
            let st = self.inner.state.lock().unwrap();
            let Some(spec) = st
                .desired
                .virtuals
                .iter()
                .find(|d| d.id.eq_ignore_ascii_case(id))
            else {
                return Ok(None);
            };
            if st.desired.is_protected(&spec.id) {
                bail!("当前隐私保护屏正在使用，请先关闭隐私屏再关闭该虚拟屏");
            }
            let info = st.build_info(spec);
            let mut next = st.desired.clone();
            next.virtuals.retain(|v| !v.id.eq_ignore_ascii_case(id));
            (info, next)
        };
        next.virtuals.sort_by_key(|v| v.slot);
        let applied = self.apply_locked(next);
        if item_info.kind == DisplayKind::Persistent {
            let mut st = self.inner.state.lock().unwrap();
            if !st.desired.virtuals.iter().any(|v| v.id.eq_ignore_ascii_case(id)) {
                st.config.remove_persistent(item_info.slot, &self.inner.config_path)
                    .context("虚拟屏已关闭，但保存配置失败（下次启动可能恢复）")?;
            }
        }
        applied?;
        Ok(Some(item_info))
    }

    pub fn owned_temporary_snapshot(&self, peer_id: &str) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let st = self.inner.state.lock().unwrap();
        let mut sorted = st.list_infos();
        sorted.sort_by_key(|d| d.slot);
        sorted
            .iter()
            .filter(|d| {
                d.slot != 0
                    && d.kind == DisplayKind::Temporary
                    && matches!(&d.source, DisplaySource::Remote { peer_id: o, .. } if o == peer_id)
            })
            .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
            .map(memory_entry_from_info)
            .collect()
    }

    pub fn owned_temporary_snapshot_matched(
        &self,
        peer_id: &str,
        requested: &[crate::proto::VdisplaySpec],
    ) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let st = self.inner.state.lock().unwrap();
        let displays = st.list_infos();
        let desired_specs: HashMap<String, DesiredSpec> = st
            .desired
            .virtuals
            .iter()
            .map(|v| (v.id.clone(), v.mode))
            .collect();
        plan_remote_restore_with_desired(
            &displays,
            &desired_specs,
            peer_id,
            requested,
            st.desired.normal_count(),
        )
        .existing
    }

    pub fn restore_remote_displays(
        &self,
        peer_id: &str,
        peer_name: &str,
        requested: &[crate::proto::VdisplaySpec],
        should_cancel: impl Fn() -> bool,
    ) -> RestoreOutcome {
        let req = &requested[..requested.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
        if req.is_empty() {
            return RestoreOutcome {
                snapshot: self.owned_temporary_snapshot(peer_id),
                error: None,
            };
        }
        if self.inner.hw.driver_probe() != DriverState::Installed {
            return RestoreOutcome {
                snapshot: self.owned_temporary_snapshot(peer_id),
                error: Some("对方未安装虚拟屏驱动，无法恢复已记住的虚拟屏".into()),
            };
        }
        let _op = self.inner.op_lock.lock().unwrap();
        let _ = self.cleanup_expired_locked();
        let (displays, desired_specs, mut next, saved_cfg) = {
            let st = self.inner.state.lock().unwrap();
            let desired_specs: HashMap<String, DesiredSpec> = st
                .desired
                .virtuals
                .iter()
                .map(|v| (v.id.clone(), v.mode))
                .collect();
            (
                st.list_infos(),
                desired_specs,
                st.desired.clone(),
                st.config.displays.clone(),
            )
        };
        let plan = plan_remote_restore_with_desired(
            &displays,
            &desired_specs,
            peer_id,
            req,
            MAX_VIRTUAL_DISPLAYS,
        );
        let (mut snapshot, mut first_err) = (plan.existing, None::<String>);
        let mut matched = snapshot.iter().filter(|e| e.saved_index.is_some()).count();

        // Batch-create all missing remembered displays in a single apply() when possible;
        // fall back to one-by-one if the batch fails so partial progress is preserved.
        let mut batch_specs: Vec<(u8, VirtualSpec)> = Vec::new();
        for (idx, s) in &plan.to_create {
            if should_cancel() {
                break;
            }
            let (width, height, hz) = match validate_spec(s.width, s.height, s.hz) {
                Ok(v) => v,
                Err(e) => {
                    first_err.get_or_insert_with(|| format!("{e:#}"));
                    continue;
                }
            };
            let Some(slot) = next_free_remote_slot(&next.virtuals, &saved_cfg) else {
                break;
            };
            let peer_slot = next_free_peer_slot(&next.virtuals, peer_id);
            let guid = derive_remote_guid(peer_id, peer_slot);
            let vspec = VirtualSpec {
                slot,
                id: guid_to_string(&guid),
                guid,
                mode: DesiredSpec { width, height, hz, dpi_percent: s.dpi_percent },
                kind: DisplayKind::Temporary,
                source: DisplaySource::Remote {
                    peer_id: peer_id.into(),
                    peer_name: peer_name.into(),
                },
                peer_slot,
                expires_at: None,
            };
            next.virtuals.push(vspec.clone());
            batch_specs.push((*idx, vspec));
        }

        if !batch_specs.is_empty() && !should_cancel() {
            match self.apply_locked(next) {
                Ok(()) => {
                    let st = self.inner.state.lock().unwrap();
                    for (idx, vspec) in batch_specs {
                        if let Some(v) = st.desired.virtuals.iter().find(|d| d.id == vspec.id) {
                            let info = st.build_info(v);
                            let mut e = memory_entry_from_info(&info);
                            e.saved_index = Some(idx);
                            snapshot.push(e);
                            matched += 1;
                        }
                    }
                }
                Err(e) if batch_specs.len() > 1 && !e.is::<RollbackFailed>() => {
                    for (idx, vspec) in batch_specs {
                        if should_cancel() {
                            break;
                        }
                        let mut one = self.inner.state.lock().unwrap().desired.clone();
                        one.virtuals.push(vspec.clone());
                        match self.apply_locked(one) {
                            Ok(()) => {
                                let st = self.inner.state.lock().unwrap();
                                if let Some(v) =
                                    st.desired.virtuals.iter().find(|d| d.id == vspec.id)
                                {
                                    let info = st.build_info(v);
                                    let mut e = memory_entry_from_info(&info);
                                    e.saved_index = Some(idx);
                                    snapshot.push(e);
                                    matched += 1;
                                }
                            }
                            Err(e) => {
                                first_err.get_or_insert_with(|| format!("{e:#}"));
                                if e.is::<RollbackFailed>() {
                                    break;
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    first_err.get_or_insert_with(|| format!("{e:#}"));
                }
            }
        }

        let error = (matched < req.len()).then(|| {
            if plan.skipped_due_to_limit > 0 && first_err.is_none() {
                format!("虚拟屏名额不足，已恢复 {matched}/{}", req.len())
            } else if let Some(err) = first_err {
                format!("部分虚拟屏未能恢复，已恢复 {matched}/{} ({err})", req.len())
            } else {
                format!("已恢复虚拟屏 {matched}/{}", req.len())
            }
        });
        RestoreOutcome { snapshot, error }
    }

    pub fn on_peer_connected(&self, peer_id: &str) {
        let changed = {
            let _op = self.inner.op_lock.lock().unwrap();
            let mut st = self.inner.state.lock().unwrap();
            st.desired.virtuals.iter_mut().fold(false, |acc, d| {
                if matches!(&d.source, DisplaySource::Remote { peer_id: o, .. } if o == peer_id)
                    && d.expires_at.take().is_some()
                {
                    true
                } else {
                    acc
                }
            })
        };
        if changed {
            self.notify();
        }
    }

    pub fn on_peer_disconnected(&self, peer_id: &str, _protected: &[String]) {
        let changed = {
            let _op = self.inner.op_lock.lock().unwrap();
            if crate::host::peer_has_desktop(peer_id) {
                return;
            }
            let deadline = Instant::now() + TEMP_GRACE_DURATION;
            let mut st = self.inner.state.lock().unwrap();
            // Always stamp `expires_at` on the VirtualSpec even if currently protected;
            // `cleanup_expired_locked` skips protected displays until protection lifts.
            st.desired.virtuals.iter_mut().fold(false, |acc, d| {
                if d.slot != 0
                    && d.kind != DisplayKind::Persistent
                    && d.expires_at.is_none()
                    && matches!(&d.source, DisplaySource::Remote { peer_id: o, .. } if o == peer_id)
                {
                    d.expires_at = Some(deadline);
                    true
                } else {
                    acc
                }
            })
        };
        if changed {
            self.notify();
        }
    }

    pub(crate) fn transfer_owner(&self, from: &str, to: &str, to_name: &str) {
        if from == to {
            return;
        }
        let changed = {
            let _op = self.inner.op_lock.lock().unwrap();
            let mut st = self.inner.state.lock().unwrap();
            st.desired.virtuals.iter_mut().fold(false, |acc, d| {
                if let DisplaySource::Remote { peer_id, peer_name } = &mut d.source
                    && peer_id == from
                {
                    *peer_id = to.to_owned();
                    *peer_name = to_name.to_owned();
                    if d.kind != DisplayKind::Persistent {
                        d.expires_at = None;
                    }
                    true
                } else {
                    acc
                }
            })
        };
        if changed {
            self.notify();
        }
    }

    pub fn cleanup_expired(&self) -> usize {
        let _op = self.inner.op_lock.lock().unwrap();
        self.cleanup_expired_locked()
    }

    pub(super) fn try_cleanup_expired(&self) -> usize {
        let Ok(_op) = self.inner.op_lock.try_lock() else {
            return 0;
        };
        self.cleanup_expired_locked()
    }

    pub(super) fn try_reconcile_missing_persistent(&self) -> bool {
        let (persistent_keys, missing_live, all_missing_attempted) = {
            let st = self.inner.state.lock().unwrap();
            let mut keys = Vec::new();
            let mut missing_live = false;
            let mut all_missing_attempted = true;
            for v in &st.desired.virtuals {
                if v.kind == DisplayKind::Persistent {
                    if let Some(l) = st.live.get(&v.id) {
                        keys.push(TargetKey::from_parts(l.adapter_luid, l.target_id));
                    } else {
                        missing_live = true;
                        if !st.persistent_replug_attempted.contains(&v.id) {
                            all_missing_attempted = false;
                        }
                    }
                }
            }
            (keys, missing_live, all_missing_attempted)
        };
        if missing_live && all_missing_attempted {
            return false;
        }
        if !missing_live {
            if persistent_keys.is_empty() {
                return false;
            }
            let Ok((active, _)) = self.inner.hw.query_config(QDC_ONLY_ACTIVE_PATHS) else {
                return false;
            };
            if persistent_keys
                .iter()
                .all(|&k| active.iter().any(|p| same_logical_target(p, k)))
                && managed_sources_distinct(&active, &persistent_keys)
            {
                let mut st = self.inner.state.lock().unwrap();
                if !st.persistent_replug_attempted.is_empty() {
                    st.persistent_replug_attempted.clear();
                }
                return false;
            }
        }
        let Ok(_op) = self.inner.op_lock.try_lock() else {
            return false;
        };
        let next = self.inner.state.lock().unwrap().desired.clone();
        if next.virtuals.is_empty() && !next.physical_privacy {
            return false;
        }
        if let Err(e) = self.apply_locked(next.clone()) {
            log!("vdisplay: keepalive reconcile persistent failed: {e:#}");
            if next.physical_privacy || e.is::<RollbackFailed>() {
                return false;
            }
            let Ok((active, _)) = self.inner.hw.query_config(QDC_ONLY_ACTIVE_PATHS) else {
                return false;
            };
            let to_replug: Vec<(String, GUID)> = {
                let mut st = self.inner.state.lock().unwrap();
                let mut out = Vec::new();
                for spec in &next.virtuals {
                    if spec.kind != DisplayKind::Persistent
                        || st.persistent_replug_attempted.contains(&spec.id)
                    {
                        continue;
                    }
                    let is_active = st.live.get(&spec.id).is_some_and(|l| {
                        let k = TargetKey::from_parts(l.adapter_luid, l.target_id);
                        active.iter().any(|p| same_logical_target(p, k))
                    });
                    if !is_active {
                        st.persistent_replug_attempted.insert(spec.id.clone());
                        st.live.remove(&spec.id);
                        out.push((spec.id.clone(), spec.guid));
                    }
                }
                out
            };
            if to_replug.is_empty() {
                return false;
            }
            for (_, guid) in to_replug {
                let _ = self.inner.hw.sudo_remove(guid);
            }
            if let Err(e2) = self.apply_locked(next) {
                log!("vdisplay: keepalive replug persistent failed: {e2:#}");
                return false;
            }
        }
        true
    }

    pub(super) fn try_calibrate_drifted_virtuals(&self) -> bool {
        let Ok(_op) = self.inner.op_lock.try_lock() else {
            return false;
        };
        let (mut desired, mut working_live) = {
            let st = self.inner.state.lock().unwrap();
            if st.desired.virtuals.is_empty() || st.live.is_empty() {
                return false;
            }
            (st.desired.clone(), st.live.clone())
        };
        let hw = &*self.inner.hw;
        let Ok((active, _)) = hw
            .query_config(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)
            .or_else(|_| hw.query_config(QDC_ONLY_ACTIVE_PATHS))
        else {
            return false;
        };
        let mut drifted = false;
        for spec in &desired.virtuals {
            let Some(entry) = working_live.get(&spec.id) else {
                continue;
            };
            let key = TargetKey::from_parts(entry.adapter_luid, entry.target_id);
            let Some(path) = independent_path(&active, key) else {
                continue;
            };
            if let Some(name) = hw.source_device_name(path).filter(|n| !n.is_empty())
                && let Some(cur) = hw.query_mode(&name)
                && (cur.width != u32::from(spec.mode.width)
                    || cur.height != u32::from(spec.mode.height)
                    || !refresh_matches(cur.hz, u32::from(spec.mode.hz)))
            {
                drifted = true;
                break;
            }
            let percent = desired.effective_dpi(spec);
            if percent > 0 {
                let want = snap_dpi(percent);
                if hw.query_dpi(path.sourceInfo.adapterId, path.sourceInfo.id) != Some(want) {
                    drifted = true;
                    break;
                }
            }
        }
        if !drifted {
            return false;
        }
        // Recheck only the current desktop. A later user-initiated disconnect is intentional.
        let keys: Vec<_> = working_live.values()
            .map(|v| TargetKey::from_parts(v.adapter_luid, v.target_id))
            .filter(|&k| independent_path(&active, k).is_some())
            .collect();
        let physical = if desired.physical_privacy { None } else { self.capture_physical_snapshot(&keys) };
        if let Err(e) = self.calibrate_layout(&mut desired, &mut working_live, &keys, &[], physical.as_ref()) {
            log!("vdisplay: recalibrating the active desktop failed: {e:#}");
            self.resync_from_hw_locked();
            return false;
        }
        {
            let mut st = self.inner.state.lock().unwrap();
            st.live = working_live;
            st.desired.privacy_dpi = desired.privacy_dpi;
        }
        drop(_op);
        self.notify();
        true
    }

    pub(super) fn cleanup_expired_locked(&self) -> usize {
        let now = Instant::now();
        let (expired_ids, next) = {
            let st = self.inner.state.lock().unwrap();
            let mut next = st.desired.clone();
            let mut expired = Vec::new();
            for v in &st.desired.virtuals {
                if v.expires_at.is_some_and(|t| t <= now) {
                    // Never remove the last remaining display while physical privacy is active.
                    let remaining = next.virtuals.len();
                    if next.physical_privacy && remaining <= 1 {
                        continue;
                    }
                    next.virtuals.retain(|x| x.id != v.id);
                    expired.push(v.id.clone());
                }
            }
            (expired, next)
        };
        if expired_ids.is_empty() {
            return 0;
        }
        if self.apply_locked(next).is_ok() {
            expired_ids.len()
        } else {
            0
        }
    }

    pub fn retire_auto_if_physical(&self) -> Result<Vec<String>> {
        let _op = self.inner.op_lock.lock().unwrap();
        if crate::desktop::active_rdp_session() {
            return Ok(Vec::new());
        }
        let (managed, next_opt) = {
            let st = self.inner.state.lock().unwrap();
            if st.desired.physical_privacy
                || !st
                    .desired
                    .virtuals
                    .iter()
                    .any(|d| d.kind == DisplayKind::Auto && d.slot != 0)
            {
                return Ok(Vec::new());
            }
            let mut next = st.desired.clone();
            let retired: Vec<String> = next
                .virtuals
                .iter()
                .filter(|d| d.kind == DisplayKind::Auto && d.slot != 0)
                .map(|d| d.id.clone())
                .collect();
            next.virtuals.retain(|d| !(d.kind == DisplayKind::Auto && d.slot != 0));
            (st.list_infos(), (next, retired))
        };
        let (paths, modes) = self.inner.hw.query_config(QDC_ONLY_ACTIVE_PATHS)?;
        if !physical_output_ready(&paths, &modes, &managed) {
            return Ok(Vec::new());
        }
        let (next, retired) = next_opt;
        self.apply_locked(next)?;
        Ok(retired)
    }

    pub fn restore_persistent(&self) {
        self.inner.restore_cancelled.store(false, Ordering::Release);
        let has_saved = !self.inner.state.lock().unwrap().config.displays.is_empty();
        if !has_saved || self.inner.hw.driver_probe() != DriverState::Installed {
            return;
        }
        let mgr = self.clone();
        if let Err(e) = thread::Builder::new()
            .name("vdisplay-restore-persistent".into())
            .spawn(move || {
                mgr.restore_persistent_sync();
            })
        {
            log!("vdisplay: failed to spawn restore thread: {e:#}");
        }
    }

    pub(super) fn restore_persistent_sync(&self) {
        let _op = self.inner.op_lock.lock().unwrap();
        if self.inner.restore_cancelled.load(Ordering::Acquire) {
            return;
        }
        if self.inner.hw.driver_probe() != DriverState::Installed {
            return;
        }
        // Re-read config.displays inside op_lock so a display deleted before this thread ran is never resurrected.
        let mut next = {
            let st = self.inner.state.lock().unwrap();
            let mut next = st.desired.clone();
            for d in &st.config.displays {
                if next.virtuals.iter().any(|v| v.slot == d.slot) {
                    continue;
                }
                let guid = derive_persistent_guid(&self.inner.host_id, d.slot);
                next.virtuals.push(VirtualSpec {
                    slot: d.slot,
                    id: guid_to_string(&guid),
                    guid,
                    mode: d.desired_spec(),
                    kind: DisplayKind::Persistent,
                    source: DisplaySource::Local,
                    peer_slot: 0,
                    expires_at: None,
                });
            }
            next
        };
        next.virtuals.sort_by_key(|v| v.slot);
        let prev_len = self.inner.state.lock().unwrap().desired.virtuals.len();
        if next.virtuals.len() == prev_len {
            return;
        }
        if let Err(e) = self.apply_locked(next) {
            log!("vdisplay: failed to restore persistent displays: {e:#}");
        }
    }

    pub(crate) fn cancel_persistent_restore(&self) {
        self.inner.restore_cancelled.store(true, Ordering::Release);
    }

    pub fn install_driver(&self) -> Result<()> {
        let _drv = self.inner.driver_op_lock.lock().unwrap();
        if self.inner.hw.driver_probe() == DriverState::Installed {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = None;
            st.driver_probe_cache = Some((Instant::now(), DriverState::Installed));
            drop(st);
            self.notify();
            return Ok(());
        }
        self.inner.state.lock().unwrap().driver_override = Some(DriverState::Installing);
        self.notify();
        self.inner.hw.before_driver_write();
        let res = vdisplay_driver::install_driver();
        {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = res.as_ref().err().map(|e| DriverState::Failed(format!("{e:#}")));
            st.driver_probe_cache = Some((
                Instant::now(),
                if res.is_ok() {
                    DriverState::Installed
                } else {
                    self.inner.hw.driver_probe()
                },
            ));
        }
        self.notify();
        res
    }

    pub fn uninstall_driver(&self) -> Result<()> {
        let _drv = self.inner.driver_op_lock.lock().unwrap();
        let _op = self.inner.op_lock.lock().unwrap();
        // Check administrator elevation BEFORE tearing down any virtual displays (R01-07).
        if !self.inner.hw.is_elevated() {
            bail!("卸载虚拟屏驱动需要管理员权限（请用管理员身份运行，或通过后台服务卸载）");
        }
        let live_guids: Vec<GUID> = {
            let mut st = self.inner.state.lock().unwrap();
            st.desired.physical_privacy = false;
            st.desired.physical_snapshot = None;
            st.desired.privacy_dpi = None;
            st.live.clear();
            std::mem::take(&mut st.desired.virtuals)
                .into_iter()
                .map(|d| d.guid)
                .collect()
        };
        for guid in live_guids {
            let _ = self.inner.hw.sudo_remove(guid);
        }
        self.inner.hw.before_driver_write();
        let uninstall_res = vdisplay_driver::uninstall_driver();
        let save_res = if uninstall_res.is_ok() {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = None;
            st.driver_probe_cache = Some((Instant::now(), DriverState::NotInstalled));
            let mut next = st.config.clone();
            next.displays.clear();
            next.save(&self.inner.config_path)
                .map(|()| {
                    st.config = next;
                })
                .context("虚拟屏驱动已卸载，但清理常驻配置失败")
        } else {
            let probed = self.inner.hw.driver_probe();
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = None;
            st.driver_probe_cache = Some((Instant::now(), probed));
            Ok(())
        };
        self.notify();
        uninstall_res?;
        save_res
    }

    pub fn shutdown(&self, keep_persistent: bool) {
        self.inner.restore_cancelled.store(true, Ordering::Release);
        self.inner.stop.store(true, Ordering::SeqCst);
        drop(self.inner.state.lock().unwrap());
        self.inner.wake.notify_all();
        if let Some(h) = self.inner.keepalive.lock().unwrap().take() {
            let _ = h.join();
        }
        let _op = self.inner.op_lock.lock().unwrap();
        let gone: Vec<GUID> = {
            let mut st = self.inner.state.lock().unwrap();
            st.desired.physical_privacy = false;
            st.desired.physical_snapshot = None;
            st.desired.privacy_dpi = None;
            if keep_persistent {
                let (rm, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut st.desired.virtuals)
                    .into_iter()
                    .partition(|d| d.kind != DisplayKind::Persistent);
                st.desired.virtuals = kept;
                for d in &rm {
                    st.live.remove(&d.id);
                }
                rm.into_iter().map(|d| d.guid).collect()
            } else {
                st.live.clear();
                std::mem::take(&mut st.desired.virtuals)
                    .into_iter()
                    .map(|d| d.guid)
                    .collect()
            }
        };
        for guid in gone {
            let _ = self.inner.hw.sudo_remove(guid);
        }
    }
}

impl TargetKey {
    fn luid(self) -> LUID {
        LUID { LowPart: self.luid_low, HighPart: self.luid_high }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct RestorePlan {
    pub(super) existing: Vec<crate::proto::VdisplayMemoryEntry>,
    pub(super) to_create: Vec<(u8, crate::proto::VdisplaySpec)>,
    pub(super) skipped_due_to_limit: usize,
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

#[cfg(test)]
pub(super) fn plan_remote_restore(
    displays: &[VirtualDisplayInfo],
    peer_id: &str,
    requested: &[crate::proto::VdisplaySpec],
    max_total: usize,
) -> RestorePlan {
    plan_remote_restore_with_desired(displays, &HashMap::new(), peer_id, requested, max_total)
}

pub(super) fn plan_remote_restore_with_desired(
    displays: &[VirtualDisplayInfo],
    desired_specs: &HashMap<String, DesiredSpec>,
    peer_id: &str,
    requested: &[crate::proto::VdisplaySpec],
    max_total: usize,
) -> RestorePlan {
    let mut sorted: Vec<&VirtualDisplayInfo> = displays.iter().filter(|d| d.slot != 0).collect();
    sorted.sort_by_key(|d| d.slot);
    let mut existing: Vec<_> = sorted
        .iter()
        .filter(|d| {
            d.kind == DisplayKind::Temporary
                && matches!(&d.source, DisplaySource::Remote { peer_id: o, .. } if o == peer_id)
        })
        .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
        .map(|d| (memory_entry_from_info(d), desired_specs.get(&d.id).copied()))
        .collect();
    let req = &requested[..requested.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
    let mut matched = vec![false; req.len()];
    for (i, want) in req.iter().enumerate() {
        if let Some((e, _)) = existing.iter_mut().find(|(e, desired)| {
            e.saved_index.is_none()
                && (e.spec == *want
                    || desired.is_some_and(|ds| {
                        ds.width == want.width
                            && ds.height == want.height
                            && ds.hz == want.hz
                            && ds.dpi_percent == want.dpi_percent
                    }))
        }) {
            e.saved_index = Some(i as u8);
            matched[i] = true;
        }
    }
    for (i, want) in req.iter().enumerate() {
        if !matched[i]
            && let Some((e, _)) = existing.iter_mut().find(|(e, desired)| {
                e.saved_index.is_none()
                    && ((e.spec.width == want.width
                        && e.spec.height == want.height
                        && e.spec.hz == want.hz)
                        || desired.is_some_and(|ds| {
                            ds.width == want.width
                                && ds.height == want.height
                                && ds.hz == want.hz
                        }))
            })
        {
            e.saved_index = Some(i as u8);
            matched[i] = true;
        }
    }
    let free_slots = max_total.saturating_sub(displays.iter().filter(|d| d.slot != 0).count());
    let (mut to_create, mut skipped_due_to_limit) = (Vec::new(), 0);
    for (i, want) in req.iter().enumerate() {
        if !matched[i] {
            if to_create.len() < free_slots {
                to_create.push((i as u8, *want));
            } else {
                skipped_due_to_limit += 1;
            }
        }
    }
    RestorePlan {
        existing: existing.into_iter().map(|(e, _)| e).collect(),
        to_create,
        skipped_due_to_limit,
    }
}

fn next_free_persistent_slot(
    displays: &[VirtualSpec],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    (1..=MAX_VIRTUAL_DISPLAYS as u8)
        .find(|s| !displays.iter().any(|d| d.slot == *s) && !saved.iter().any(|d| d.slot == *s))
}

fn next_free_remote_slot(
    displays: &[VirtualSpec],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    next_free_persistent_slot(displays, saved)
        .or_else(|| (1..=MAX_VIRTUAL_DISPLAYS as u8).find(|s| !displays.iter().any(|d| d.slot == *s)))
}

fn next_free_peer_slot(displays: &[VirtualSpec], peer_id: &str) -> u8 {
    (0..MAX_VIRTUAL_DISPLAYS as u8)
        .find(|&idx| {
            !displays.iter().any(|d| {
                d.slot != 0
                    && d.peer_slot == idx
                    && matches!(&d.source, DisplaySource::Remote { peer_id: o, .. } if o == peer_id)
            })
        })
        .unwrap_or(0)
}
