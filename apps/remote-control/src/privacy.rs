//! Privacy screen (Option A): runs the desktop exclusively on a SudoVDA virtual
//! display while disabling all physical display paths via Windows CCD
//! (`SetDisplayConfig`) and blocking local physical mouse/keyboard input.
//!
//! Security & recovery guarantees:
//! - While enabled, `SetDisplayConfig` is called WITHOUT `SDC_SAVE_TO_DATABASE`
//!   so an unexpected power loss or reboot automatically restores the original
//!   physical topology from Windows' CCD database.
//! - A recovery marker (`privacy-restore.json`) is persisted next to `device.key`
//!   before disabling physical displays; on startup after a crash, physical
//!   displays are restored immediately.
//! - Active turn-off by the controller restores physical displays directly (no lock).
//! - Unexpected disconnect / drop waits `RECONNECT_GRACE` (12 s); if the same
//!   controller does not reconnect in time, Windows is locked (`LockWorkStation`)
//!   FIRST — and confirmed on the lock desktop — BEFORE physical displays are
//!   re-enabled, so bystanders never see the unlocked desktop.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED,
        DISPLAYCONFIG_RATIONAL, DISPLAYCONFIG_VIDEO_SIGNAL_INFO,
        DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
        GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SDC_ALLOW_CHANGES,
        SDC_APPLY, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_INTERNAL, SDC_USE_DATABASE_CURRENT,
        SDC_USE_SUPPLIED_DISPLAY_CONFIG, SetDisplayConfig,
    },
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LPARAM, LRESULT, LUID, POINTL, WPARAM},
    Graphics::Gdi::{DEVMODEW, DISPLAYCONFIG_PATH_ACTIVE, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW},
    System::{
        LibraryLoader::GetModuleHandleW,
        Shutdown::LockWorkStation,
        Threading::GetCurrentThreadId,
    },
    UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
        LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_QUIT,
    },
};
use windows::core::HSTRING;

use crate::{
    desktop_icons,
    i18n::tr,
    log,
    proto::{VdisplayHello, VdisplaySpec},
    vdisplay::{self, DisplayKind, DriverState, VirtualDisplayInfo, VirtualDisplayManager},
};

#[derive(Clone, Copy)]
pub(crate) enum PrivacyRequest { Manual, Automatic }

// Switching to privacy revokes ordinary capture leases before touching Windows.
// A manual request may instead leave a proven virtual-only desktop unchanged.
pub(crate) fn begin_privacy_switch(request: PrivacyRequest, only_virtual: impl FnOnce() -> Result<bool>,
    close_children: impl FnOnce()) -> Result<bool> {
    if matches!(request, PrivacyRequest::Manual) && only_virtual()? { return Ok(false); }
    close_children();
    Ok(true)
}

/// Grace period after an unexpected disconnect before locking & restoring physical displays.
pub const RECONNECT_GRACE: Duration = Duration::from_secs(12);
/// Shorter grace period when QUIC already waited `IDLE_TIMEOUT` (10 s) to detect silence.
pub const TIMEOUT_RECONNECT_GRACE: Duration = Duration::from_secs(4);

/// Recovery file stored next to `device.key`.
pub fn recovery_path(key_path: &Path) -> PathBuf {
    key_path.with_file_name("privacy-restore.json")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct RecoveryMarker {
    version: u32,
    had_physical: bool,
    created_vdisp_id: Option<String>,
    /// Raw little-endian bytes of `DISPLAYCONFIG_PATH_INFO` slice captured before privacy mode.
    paths_hex: String,
    /// Raw little-endian bytes of `DISPLAYCONFIG_MODE_INFO` slice captured before privacy mode.
    modes_hex: String,
    /// Desktop icon layout captured before privacy mode so crash recovery also restores icons.
    #[serde(default)]
    icon_snap: Option<desktop_icons::Snapshot>,
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return None;
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 2);
    for chunk in b.chunks_exact(2) {
        out.push((val(chunk[0])? << 4) | val(chunk[1])?);
    }
    Some(out)
}

fn structs_to_hex<T: Copy>(items: &[T]) -> String {
    let bytes = unsafe {
        std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items))
    };
    encode_hex(bytes)
}

fn structs_from_hex<T: Copy + Default>(hex: &str) -> Option<Vec<T>> {
    let bytes = decode_hex(hex)?;
    let elem = size_of::<T>();
    if elem == 0 || !bytes.len().is_multiple_of(elem) {
        return None;
    }
    let count = bytes.len() / elem;
    let mut out = vec![T::default(); count];
    if count > 0 {
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.as_mut_ptr() as *mut u8, bytes.len());
        }
    }
    Some(out)
}

fn same_luid(a: LUID, b: LUID) -> bool {
    a.LowPart == b.LowPart && a.HighPart == b.HighPart
}

/// Clamps a physical primary display's `(width, height, hz)` into SudoVDA's
/// accepted bounds (even dimensions, long side 1280..=3840, short side 720..=2160,
/// hz 60..=240).
pub(crate) fn choose_virtual_spec(w: u32, h: u32, hz: u32) -> (u16, u16, u16) {
    if w == 0 || h == 0 {
        return (vdisplay::DEFAULT_WIDTH, vdisplay::DEFAULT_HEIGHT, vdisplay::DEFAULT_HZ);
    }
    let portrait = h > w;
    let long = w.max(h).clamp(1280, 3840) & !1;
    let short = h.min(w).clamp(720, 2160) & !1;
    let (cw, ch) = if portrait { (short as u16, long as u16) } else { (long as u16, short as u16) };
    let chz = (hz.clamp(60, 240)) as u16;
    vdisplay::validate_spec(cw, ch, chz).unwrap_or((vdisplay::DEFAULT_WIDTH, vdisplay::DEFAULT_HEIGHT, vdisplay::DEFAULT_HZ))
}

/// A saved custom size without permission to auto-create a headless display.
/// Older hosts ignore this mode (like 0); the Hello wire layout is unchanged.
pub(crate) const PRIVACY_CUSTOM_ONLY: u8 = 3;

pub(crate) fn preferred_spec(hello: &VdisplayHello) -> Option<VdisplaySpec> {
    match hello.auto_mode {
        1 => Some(hello.auto_spec),
        2 | PRIVACY_CUSTOM_ONLY => Some(hello.saved_spec),
        _ => None,
    }
}

/// Pure policy helper: decides whether an active privacy screen owned by
/// `owner_peer` should cancel its disconnect timer when `peer_id` connects.
pub(crate) fn should_cancel_grace(owner_peer: &str, connected_peer: &str) -> bool {
    !owner_peer.is_empty() && owner_peer == connected_peer
}

/// A trusted pop-out may wait briefly for Windows to finish changing layout.
/// Distinct from authentication rejection and from a missing parent session.
#[derive(Debug)]
pub(crate) struct LayoutNotReady;
impl std::fmt::Display for LayoutNotReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("尚未确认主、副虚拟屏均独立且物理屏已关闭，未发送画面",
            "Private displays are not ready or a physical output is active; no picture was sent"))
    }
}
impl std::error::Error for LayoutNotReady {}

#[derive(Debug)]
pub(crate) struct PrivatePopoutNeedsGrant;

impl std::fmt::Display for PrivatePopoutNeedsGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("此副窗未获得隐私屏授权。请用支持隐私副窗的新版主控重新连接，再点「新窗口」",
            "This window has no private display authorization. Reconnect with an updated controller that supports private pop-outs, then open a new window"))
    }
}

impl std::error::Error for PrivatePopoutNeedsGrant {}

pub(crate) fn private_sibling_allowed(healthy: bool, owner: &str, peer: &str, primary: &str, id: &str,
    expected: &str, grant: &str, parent_live: bool) -> bool {
    healthy && parent_live && owner == peer && !owner.is_empty() && !id.is_empty()
        && !primary.eq_ignore_ascii_case(id) && !grant.is_empty() && expected == grant
}

struct ActivePrivacy {
    /// Only this live primary connection can sponsor private secondary windows.
    popout_parent: Option<(iroh::endpoint::Connection, String)>,
    owner_peer_id: String,
    had_physical: bool,
    target_vdisp_id: String,
    // Prior source stays protected until the new exact capture opens (or the old session ends).
    handoff: Option<(String, Weak<AtomicBool>)>,
    created_vdisp_id: Option<String>,
    saved_paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    saved_modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    icon_snap: Option<desktop_icons::Snapshot>,
    auto_guard_pause: Option<desktop_icons::AutoGuardPause>,
    input_blocker: Option<InputBlocker>,
    lock_failed: bool,
}

pub(crate) const RESTORE_INCOMPLETE: &[u8] = b"privacy display restore incomplete";

pub(crate) fn restore_incomplete() -> &'static str {
    tr("屏幕布局尚未恢复，远程画面已停止；请重新连接以重试",
       "Display restore incomplete. Remote video stopped; reconnect to retry")
}

#[derive(Clone)]
struct PendingRestore {
    owner: Option<String>, // None only for recovery after a process restart.
    target: Option<String>,
    lock_first: bool,
    keep_extra: Option<Vec<(String, bool)>>, // active user-created displays, remembered across in-process retries
}

impl ActivePrivacy {
    fn retiring_target(&self) -> Option<&str> { pending_source(self.handoff.as_ref()) }
}

fn pending_source(handoff: Option<&(String, Weak<AtomicBool>)>) -> Option<&str> {
    let (id, receipt) = handoff?;
    receipt.upgrade().filter(|r| !r.load(Ordering::Acquire)).map(|_| id.as_str())
}

struct Inner {
    recovery_file: PathBuf,
    service: bool,
    vdisplay: Option<VirtualDisplayManager>,
    op_lock: Mutex<()>,
    state: Mutex<Option<ActivePrivacy>>,
    recovery: Mutex<Option<PendingRestore>>,
    pending_lock_peer: Mutex<Option<String>>,
    grace_gen: AtomicU64,
}

#[derive(Clone)]
pub struct PrivacyController {
    inner: Arc<Inner>,
}

impl PrivacyController {
    pub fn new(key_path: PathBuf, service: bool, vdisplay: Option<VirtualDisplayManager>) -> Self {
        let recovery_file = recovery_path(&key_path);
        let ctrl = Self {
            inner: Arc::new(Inner {
                recovery_file,
                service,
                vdisplay,
                op_lock: Mutex::new(()),
                state: Mutex::new(None),
                recovery: Mutex::new(None),
                pending_lock_peer: Mutex::new(None),
                grace_gen: AtomicU64::new(0),
            }),
        };
        if !cfg!(test) && let Err(e) = ctrl.recover_if_needed(false) {
            ctrl.mark_restore_pending(None, None, true);
            log!("privacy: retained recovery file: {e:#}");
        }
        if !cfg!(test) { ctrl.restore_dpi_if_idle(); }
        ctrl
    }

    pub(crate) fn set_display_dpi(&self, m: &crate::proto::MonitorDesc, percent: u16,
        peer: &str, session_id: usize) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        let vd = self.inner.vdisplay.as_ref().context("Display manager unavailable")?;
        let _topology = vd.lock_for_dpi();
        if self.is_recovering() { bail!("{}", restore_incomplete()); }
        if let Some(a) = self.inner.state.lock().unwrap().as_ref() {
            if !m.is_virtual || a.lock_failed || a.owner_peer_id != peer {
                return Err(crate::monitors::DisplayUnavailable.into());
            }
            let name = if a.target_vdisp_id == m.id { confirmed_private_source(vd, &m.id)? }
                else { confirmed_private_sibling(vd, &a.target_vdisp_id, &m.id, peer)? };
            if name != m.name { return Err(crate::monitors::DisplayUnavailable.into()); }
        }
        let _ = crate::desktop::follow();
        crate::host::with_dpi_session(Some(session_id), || crate::monitors::change_dpi(
            m, percent, &self.inner.recovery_file.with_file_name("dpi-restore.json"), vd))
    }

    pub(crate) fn restore_dpi_if_idle(&self) {
        let _op = self.inner.op_lock.lock().unwrap();
        self.restore_idle_dpi_locked();
    }

    fn restore_idle_dpi_locked(&self) {
        if self.is_active() { return; }
        let file = self.inner.recovery_file.with_file_name("dpi-restore.json");
        let _topology = self.inner.vdisplay.as_ref().map(|vd| vd.lock_for_dpi());
        if let Err(e) = crate::host::with_dpi_session(None, || {
            if file.try_exists()? {
                let _ = crate::desktop::follow();
                crate::monitors::restore_all_physical_dpi(&file)?;
            }
            Ok(())
        }) { log!("dpi: restore pending: {e:#}"); }
    }

    pub fn is_active(&self) -> bool {
        self.inner.state.lock().unwrap().is_some() || self.is_recovering()
    }

    pub(crate) fn is_recovering(&self) -> bool {
        self.inner.recovery.lock().unwrap().is_some()
    }

    fn mark_restore_pending(&self, owner: Option<String>, target: Option<String>, lock_first: bool) {
        *self.inner.recovery.lock().unwrap() = Some(PendingRestore { owner, target, lock_first, keep_extra: None });
        crate::host::stop_desktops_for_recovery();
    }

    /// A new authenticated primary may retry its own interrupted restore. No
    /// desktop producer starts until restoration has been positively verified.
    pub(crate) fn prepare_primary(&self, peer: &str, trusted: bool) -> Result<bool> {
        let _op = self.inner.op_lock.lock().unwrap();
        let pending = self.inner.recovery.lock().unwrap().clone();
        if let Some(p) = pending {
            if !trusted || p.owner.as_deref().is_some_and(|id| id != peer) {
                bail!("{}", restore_incomplete());
            }
            self.recover_from_marker(p.lock_first, true)
                .map_err(|e| anyhow!("{}: {e:#}", restore_incomplete()))?;
        }
        if self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id != peer) {
            bail!("{}", tr("另一台设备正在使用隐私屏", "Privacy screen belongs to a different controller"));
        }
        if !self.on_peer_connected(peer) {
            return Ok(false);
        }
        let Some(vd) = self.inner.vdisplay.clone() else {
            return Ok(true);
        };
        let (target_id, had_physical, old_created_id, saved_paths, saved_modes, icon_snap) = {
            let state = self.inner.state.lock().unwrap();
            let Some(a) = state.as_ref() else {
                return Ok(false);
            };
            (
                a.target_vdisp_id.clone(),
                a.had_physical,
                a.created_vdisp_id.clone(),
                a.saved_paths.clone(),
                a.saved_modes.clone(),
                a.icon_snap.clone(),
            )
        };
        if confirmed_private_source(&vd, &target_id).is_ok() {
            return Ok(true);
        }
        log!("privacy: active virtual display {target_id} missing on reconnect; reconciling");
        let _ = vd.reconcile_displays_now(false);
        if confirmed_private_source(&vd, &target_id).is_ok() {
            return Ok(true);
        }
        if vd.driver_state(true) == DriverState::Installed
            && self.try_self_heal_active_privacy(
                &vd,
                peer,
                &target_id,
                had_physical,
                old_created_id.as_deref(),
                &saved_paths,
                &saved_modes,
                &icon_snap,
            )
        {
            return Ok(true);
        }
        log!("privacy: could not recover virtual display {target_id} on reconnect; disabling privacy screen");
        self.disable_locked(true)?;
        bail!(
            "{}",
            tr(
                "隐私虚拟屏已异常断开，已恢复原显示器并锁屏，请重新连接",
                "Private virtual display disconnected unexpectedly; original displays restored and workstation locked. Please reconnect."
            )
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn try_self_heal_active_privacy(
        &self,
        vd: &VirtualDisplayManager,
        peer_id: &str,
        old_target_id: &str,
        had_physical: bool,
        old_created_id: Option<&str>,
        saved_paths: &[DISPLAYCONFIG_PATH_INFO],
        saved_modes: &[DISPLAYCONFIG_MODE_INFO],
        icon_snap: &Option<desktop_icons::Snapshot>,
    ) -> bool {
        let _ = crate::desktop::follow();
        let Ok((live_paths, _)) = query_active_config() else {
            return false;
        };
        let existing_vdisps = vd.list();
        let active_targets = collect_active_targets(&live_paths);
        let (new_target_vd, new_created_id) =
            if let Some(existing) = pick_privacy_virtual_display(&existing_vdisps, &active_targets, peer_id, |_| true).cloned() {
                let kept_created = old_created_id
                    .filter(|id| id.eq_ignore_ascii_case(&existing.id))
                    .map(str::to_owned);
                (existing, kept_created)
            } else {
                let phys_paths: Vec<&DISPLAYCONFIG_PATH_INFO> = saved_paths
                    .iter()
                    .filter(|p| !path_is_virtual(p, &existing_vdisps) && !is_headless_placeholder_path(p))
                    .collect();
                let primary_spec = primary_physical_spec(&phys_paths, saved_modes);
                let (width, height, hz) = choose_virtual_spec(primary_spec.0, primary_spec.1, primary_spec.2);
                let Ok(info) = vd.add_remote_with_options(peer_id, "", DisplayKind::Temporary, width, height, hz, primary_spec.3, false) else {
                    return false;
                };
                let id = info.id.clone();
                (info, Some(id))
            };
        if let Err(e) = ensure_private_output(vd, &new_target_vd.id, had_physical) {
            log!("privacy: self-heal could not confirm target isolation: {e:#}");
            if let Some(cid) = &new_created_id {
                let _ = vd.close_privacy_temporary_if_present(cid);
            }
            return false;
        }
        let marker = RecoveryMarker {
            version: 1,
            had_physical,
            created_vdisp_id: new_created_id.clone(),
            paths_hex: structs_to_hex(saved_paths),
            modes_hex: structs_to_hex(saved_modes),
            icon_snap: icon_snap.clone(),
        };
        if let Err(e) = serde_json::to_vec(&marker)
            .map_err(anyhow::Error::from)
            .and_then(|json| crate::store::write_atomic(&self.inner.recovery_file, &json))
        {
            log!("privacy: self-heal failed to update recovery marker: {e:#}");
            if let Some(cid) = &new_created_id {
                let _ = vd.close_privacy_temporary_if_present(cid);
            }
            return false;
        }
        if let Some(a) = self.inner.state.lock().unwrap().as_mut() {
            a.target_vdisp_id = new_target_vd.id.clone();
            a.created_vdisp_id = new_created_id;
            a.handoff = None;
            a.popout_parent = None;
        }
        log!("privacy: self-healed active virtual display {old_target_id} -> {}", new_target_vd.id);
        true
    }

    fn retry_recovery(&self, lock_first: bool) -> Result<()> {
        self.recover_if_needed(lock_first).map_err(|e| anyhow!("{}: {e:#}", restore_incomplete()))
    }

    /// The background reconciler must not change topology during a privacy operation.
    pub fn permits_detached_display(&self) -> bool {
        self.inner.op_lock.try_lock().is_ok_and(|_op| !self.is_active())
    }

    pub fn popout_grant(&self, peer: &str, conn: &iroh::endpoint::Connection) -> Option<crate::proto::Msg> {
        // A concurrent layout operation must not lose the only invitation. The
        // state lock binds it to this privacy generation; admission separately
        // acquires both transaction locks before it enables any output.
        let mut state = self.inner.state.lock().unwrap();
        let a = state.as_mut()?;
        // This is an invitation to request an exact output, not permission to transmit frames.
        if a.lock_failed || a.owner_peer_id != peer || conn.close_reason().is_some()
            || !crate::host::unique_primary(peer, conn.stable_id())
        { return None; }
        if let Some((prior, _)) = &a.popout_parent && prior.stable_id() != conn.stable_id() {
            if prior.close_reason().is_none() { return None; }
            crate::host::close_private_popouts();
            a.popout_parent = None;
        }
        let (_, grant) = a.popout_parent.get_or_insert_with(||
            (conn.clone(), iroh::SecretKey::generate().public().to_string()));
        Some(crate::proto::Msg::PrivatePopout { grant: grant.clone(), primary: a.target_vdisp_id.clone() })
    }

    pub fn end_popout_parent(&self, sid: usize) {
        if !self.inner.state.lock().unwrap().as_ref().and_then(|a| a.popout_parent.as_ref())
            .is_some_and(|(c, _)| c.stable_id() == sid) { return; }
        let _op = self.inner.op_lock.lock().unwrap();
        let mut state = self.inner.state.lock().unwrap();
        if let Some(a) = state.as_mut()
            && a.popout_parent.as_ref().is_some_and(|(c, _)| c.stable_id() == sid) {
            a.popout_parent = None;
            crate::host::close_private_popouts();
        }
    }

    /// Keep the admission check and lease insertion in the same topology transaction.
    /// A marked private request is never reinterpreted as an ordinary detached request.
    pub fn admit_detached(&self, peer: &str, id: &str, grant: Option<&str>,
        register: impl FnOnce(Option<(&str, bool)>)) -> Result<()> {
        if grant.is_none() {
            return self.admit_with_topology(peer, id, grant, |_| unreachable!(), register);
        }
        let vd = self.inner.vdisplay.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
        // Hold the same lock as local settings, remote controls, and the expiry worker
        // through the CCD query and actual lease insertion. A host mutation closes
        // affected transports before touching the driver.
        vd.with_stable_topology(|| self.admit_with_topology(peer, id, grant, |primary|
            confirmed_private_sibling(vd, primary, id, peer).map(|_| ()).map_err(|_| LayoutNotReady.into()), register))
    }

    fn admit_with_topology(&self, peer: &str, id: &str, grant: Option<&str>,
        verify_target: impl FnOnce(&str) -> Result<()>, register: impl FnOnce(Option<(&str, bool)>)) -> Result<()> {
        let _op = self.inner.op_lock.try_lock().map_err(|_| LayoutNotReady)?;
        let state = self.inner.state.lock().unwrap();
        match (state.as_ref(), grant) {
            (None, None) if self.inner.recovery.lock().unwrap().is_none() => register(None),
            (Some(a), None) if !peer.is_empty() && a.owner_peer_id == peer =>
                return Err(PrivatePopoutNeedsGrant.into()),
            (Some(a), Some(token)) => {
                let (parent, expected) = a.popout_parent.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
                if !private_sibling_allowed(!a.lock_failed, &a.owner_peer_id, peer,
                    &a.target_vdisp_id, id, expected, token, parent.close_reason().is_none()
                    && crate::host::unique_primary(peer, parent.stable_id())) {
                    return Err(crate::monitors::DisplayUnavailable.into());
                }
                let (primary, guard_mutations) = (a.target_vdisp_id.clone(), a.had_physical);
                let parent = parent.clone();
                drop(state); // op_lock still protects the generation; never hold state across a driver call.
                verify_target(&primary)?;
                if parent.close_reason().is_some() || !crate::host::unique_primary(peer, parent.stable_id()) {
                    return Err(crate::monitors::DisplayUnavailable.into());
                }
                register(Some((&primary, guard_mutations)));
            }
            _ => return Err(crate::monitors::DisplayUnavailable.into()),
        }
        Ok(())
    }

    /// Background virtual-display reconciliation must not touch Windows display
    /// topology while privacy screen is active or mid-transition.
    pub fn allows_background_vdisplay_reconcile(&self) -> bool {
        self.permits_detached_display()
    }

    /// Restores physical displays if a previous run exited uncleanly with privacy mode active.
    fn recover_if_needed(&self, lock_first: bool) -> Result<()> {
        self.recover_from_marker(lock_first, false)
    }

    fn recover_from_marker(&self, lock_first: bool, reconnect: bool) -> Result<()> {
        let path = &self.inner.recovery_file;
        if !path.try_exists()? {
            if self.inner.recovery.lock().unwrap().is_some() {
                bail!("隐私屏的原布局记录丢失 / Original display recovery record is missing");
            }
            return Ok(());
        }
        log!("privacy: found stale recovery file {}; restoring physical displays", path.display());
        let marker = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<RecoveryMarker>(&s).ok());
        let _ = crate::desktop::follow();
        let pause = desktop_icons::pause_auto_guard();
        let managed = self.inner.vdisplay.as_ref().map(|vd| vd.list()).unwrap_or_default();
        let pending = self.inner.recovery.lock().unwrap().clone();
        let owned_teardown = !reconnect && pending.as_ref().is_some_and(|p| p.owner.is_some());
        // Only a stale record or new connection needs a passive preflight. Active teardown
        // must still be able to lock and restore when the current desktop cannot be queried.
        let (before, before_modes) = if owned_teardown { Default::default() } else { query_active_config()? };
        let physical_visible = before.iter().any(|p|
            !is_headless_placeholder_path(p) && !path_is_virtual(p, &managed));
        let Some(m) = marker else {
            if !physical_visible {
                self.lock_for_recovery(lock_first)?;
                restore_display_config(None, None);
            }
            bail!("隐私屏恢复记录无法读取 / Could not read the saved display layout");
        };
        let recovered_icons = m.icon_snap;
        let raw_paths = structs_from_hex::<DISPLAYCONFIG_PATH_INFO>(&m.paths_hex).unwrap_or_default();
        let raw_modes = structs_from_hex::<DISPLAYCONFIG_MODE_INFO>(&m.modes_hex).unwrap_or_default();
        let (paths, modes) = if m.had_physical {
            physical_recovery_snapshot(&raw_paths, &raw_modes, &managed)
        } else {
            (raw_paths, raw_modes)
        };
        let temporary = m.created_vdisp_id.as_deref();
        if m.had_physical && physical_visible {
            let temp = temporary.and_then(|id| managed.iter().find(|d| d.id.eq_ignore_ascii_case(id)));
            if temporary.is_some() && self.inner.vdisplay.is_none() {
                bail!("无法核实临时隐私屏 / Cannot verify the temporary privacy display");
            }
            let baseline: Vec<_> = before.iter().copied().filter(|p|
                !temp.is_some_and(|d| same_luid(p.targetInfo.adapterId, d.adapter_luid) && p.targetInfo.id == d.target_id)
            ).collect();
            let complete = |ps: &[DISPLAYCONFIG_PATH_INFO], ms: &[DISPLAYCONFIG_MODE_INFO]|
                !ps.is_empty() && ps.iter().all(|p| source_rect(p, ms).is_some()
                    && (path_is_virtual(p, &managed) || target_signal(p, ms).is_some()));
            if !complete(&baseline, &before_modes) || !complete(&paths, &modes) {
                bail!("无法核实物理屏实际信号；未改动显示配置 / Physical output timing unavailable; display settings left unchanged");
            }
            let matches = |p: &[DISPLAYCONFIG_PATH_INFO], q: &[DISPLAYCONFIG_MODE_INFO]|
                same_saved_layout_with_managed(&paths, &modes, p, q, &managed);
            let ready = matches(&before, &before_modes);
            let want = collect_active_targets(&paths);
            let live_phys: Vec<_> = baseline.iter().copied().filter(|p| !path_is_virtual(p, &managed)).collect();
            let live = collect_active_targets(&live_phys);
            // Reconnect may retire its own temporary display, never rewrite a mismatched visible desktop.
            // Startup recovery (!reconnect) may also restore partial physical wake-ups or crash-leftover temp displays
            // as long as no unknown output is active.
            let may_restore = !reconnect && !live.is_empty() && live.iter().all(|id| want.contains(id));
            let temp_slice = temp.map(std::slice::from_ref).unwrap_or_default();
            let baseline_managed: Vec<_> = managed.iter().filter(|d| temp.is_none_or(|t| d.id != t.id)).cloned().collect();
            if (ready && temp.is_some()) || (!ready && may_restore) {
                log_recovery_outputs("before", &before, &before_modes);
                self.lock_for_recovery(lock_first)?;
            }
            let mut requested_targets = &[][..];
            recover_visible_layout(ready, temp.is_some(), may_restore,
                |rollback| {
                    if rollback {
                        let (current, current_modes) = query_active_config()?;
                        log_recovery_outputs("before rollback", &current, &current_modes);
                        let original = collect_active_targets(&before);
                        if !rollback_covers_targets(&collect_active_targets(&current), &original, requested_targets) {
                            bail!("检测到新显示器；未覆盖当前布局 / New output attached; refusing to overwrite its layout");
                        }
                        apply_exact_layout("rollback", &baseline, &before_modes)
                    } else {
                        if let (Some(d), Some(vd)) = (temp, &self.inner.vdisplay) {
                            vd.close_privacy_temporary_if_present(&d.id)?;
                        }
                        if !ready {
                            requested_targets = &want;
                            apply_exact_layout("restore", &paths, &modes)?;
                        }
                        Ok(())
                    }
                },
                |rollback| query_active_config().ok().map(|(p, q)| {
                    if rollback { same_saved_layout_with_managed(&baseline, &before_modes, &p, &q, temp_slice) }
                    else { matches(&p, &q) && (!ready || same_saved_layout_with_managed(&baseline, &before_modes, &p, &q, &baseline_managed)) }
                }),
                || thread::sleep(Duration::from_millis(250)))?;
        } else {
            self.lock_for_recovery(lock_first)?;
            self.restore_after_privacy(m.had_physical, &paths, &modes, temporary)?;
        }
        drop(pause);
        self.clear_recovery_file();
        *self.inner.recovery.lock().unwrap() = None;
        if let Some(vd) = &self.inner.vdisplay { vd.resume_idle_expiry(); }
        self.restore_idle_dpi_locked();
        desktop_icons::schedule_restore_when_unlocked(recovered_icons, true);
        Ok(())
    }

    fn lock_for_recovery(&self, lock_first: bool) -> Result<()> {
        if lock_first && !lock_workstation_and_wait(self.inner.service) {
            bail!("未确认 Windows 已锁定，未执行显示恢复 / Windows lock not confirmed");
        }
        let _ = crate::desktop::follow();
        Ok(())
    }

    fn clear_recovery_file(&self) {
        if let Err(e) = std::fs::remove_file(&self.inner.recovery_file)
            && e.kind() != std::io::ErrorKind::NotFound {
            log!("privacy: layout restored, but recovery-file cleanup failed: {e}");
        }
    }

    fn restore_after_privacy(&self, had_physical: bool, paths: &[DISPLAYCONFIG_PATH_INFO],
        modes: &[DISPLAYCONFIG_MODE_INFO], temporary: Option<&str>) -> Result<()> {
        // An exact application of the entry snapshot turns off screens added since entry.
        // Save only live, managed, non-privacy-owned extras. A failed retry must not
        // silently forget them after Windows has already dropped them from its live set.
        let mut keep = Vec::new();
        if had_physical {
            let managed = self.inner.vdisplay.as_ref().map(|vd| vd.list()).unwrap_or_default();
            let saved = collect_active_targets(paths);
            let candidates: Vec<_> = managed.iter().filter(|d| !target_is_active(d, &saved)
                && !temporary.is_some_and(|t| d.id.eq_ignore_ascii_case(t))).collect();
            let previous = self.inner.recovery.lock().unwrap().as_ref().and_then(|p| p.keep_extra.clone());
            let ids = match previous {
                Some(ids) => ids,
                None => {
                    let ids = if candidates.is_empty() { Vec::new() } else {
                        let (live, live_modes) = query_active_config()?;
                        candidates.iter().filter(|d| extra_is_restored(d, false, &live, &live_modes)).map(|d|
                            (d.id.clone(), extra_is_restored(d, true, &live, &live_modes))).collect()
                    };
                    if let Some(p) = self.inner.recovery.lock().unwrap().as_mut() { p.keep_extra = Some(ids.clone()); }
                    ids
                }
            };
            for (id, independent) in ids {
                if let Some(d) = candidates.iter().copied().find(|d| d.id == id) {
                    keep.push((d.clone(), independent));
                } else {
                    log!("privacy: additional virtual display {id} is no longer available");
                }
            }
            // Do not reapply the snapshot when the physical desktop is already correct.
            if !query_active_config().is_ok_and(|(p, m)|
                same_saved_layout_with_managed(paths, modes, &p, &m, &managed)) {
                restore_display_config(Some(paths), Some(modes));
            }
        }
        if let (Some(id), Some(vd)) = (temporary, &self.inner.vdisplay) {
            let managed = vd.list();
            if had_physical && managed.iter().any(|d| d.id.eq_ignore_ascii_case(id)) {
                // A locked/unavailable desktop can reject the first restore. Do not
                // unplug the only visible target just because SetDisplayConfig returned.
                let deadline = Instant::now() + Duration::from_millis(1200);
                loop {
                    if query_active_config().is_ok_and(|(live, _)| original_physical_visible(paths, &live, &managed)) { break; }
                    if Instant::now() >= deadline {
                        bail!("原物理屏还未激活；保留临时屏和恢复记录 / No original physical output is active; keeping the temporary display");
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
            vd.close_privacy_temporary_if_present(id)?;
        }
        if had_physical {
            let managed = self.inner.vdisplay.as_ref().map(|vd| vd.list()).unwrap_or_default();
            let restore_extras = || {
                for (d, _) in &keep { vdisplay::activate_inactive_target(d.adapter_luid, d.target_id); }
            };
            restore_extras();
            match settle_display_restore(
                || query_active_config().ok().map(|(p, m)| (
                    same_saved_layout_with_managed(paths, modes, &p, &m, &managed),
                    keep.iter().all(|(d, independent)| extra_is_restored(d, *independent, &p, &m)),
                )),
                || { log!("privacy: display layout drifted after teardown; reapplying saved layout");
                    let _ = apply_exact_layout("drift retry", paths, modes);
                    restore_extras(); },
                || thread::sleep(Duration::from_millis(250)),
            ) {
                Some(true) => {}
                Some(false) => log!("privacy: original layout restored; not all additional virtual displays returned"),
                None => bail!("原显示器布局未稳定恢复，已保留恢复记录 / Original display layout did not stabilize; recovery data retained"),
            }
        }
        Ok(())
    }

    /// Turns privacy screen ON: ensures 1 SudoVDA virtual display exists, saves
    /// the physical display layout + desktop icons + recovery marker, disables
    /// all physical display paths via `SetDisplayConfig`, and blocks local input.
    /// Returns the protected target, or None if a manual request found only virtual outputs.
    pub fn enable(&self, peer_id: &str, peer_name: &str, preferred: Option<VdisplaySpec>, request: PrivacyRequest, close_detached: impl FnOnce()) -> Result<Option<String>> {
        let _op = self.inner.op_lock.lock().unwrap();
        if self.inner.recovery.lock().unwrap().is_some() { bail!("{}", restore_incomplete()); }
        let existing_active = {
            let st = self.inner.state.lock().unwrap();
            match st.as_ref() {
                Some(active) if active.owner_peer_id == peer_id => Some((
                    active.target_vdisp_id.clone(),
                    active.had_physical,
                    active.created_vdisp_id.clone(),
                    active.saved_paths.clone(),
                    active.saved_modes.clone(),
                    active.icon_snap.clone(),
                )),
                Some(_) => bail!(
                    "{}",
                    tr("另一台设备正在使用隐私屏", "Privacy screen is already active for another controller")
                ),
                None => None,
            }
        };
        if let Some((target_id, had_physical, old_created_id, saved_paths, saved_modes, icon_snap)) = existing_active {
            // Cancel any pending grace timer if re-enabled.
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
            if let Some(vd) = &self.inner.vdisplay
                && confirmed_private_source(vd, &target_id).is_err()
            {
                log!("privacy: active virtual display {target_id} missing on enable; reconciling");
                let _ = vd.reconcile_displays_now(false);
                if confirmed_private_source(vd, &target_id).is_ok() {
                    return Ok(Some(target_id));
                }
                if vd.driver_state(true) == DriverState::Installed
                    && self.try_self_heal_active_privacy(
                        vd,
                        peer_id,
                        &target_id,
                        had_physical,
                        old_created_id.as_deref(),
                        &saved_paths,
                        &saved_modes,
                        &icon_snap,
                    )
                {
                    let healed_id = self.inner.state.lock().unwrap()
                        .as_ref()
                        .map(|a| a.target_vdisp_id.clone())
                        .unwrap_or(target_id);
                    return Ok(Some(healed_id));
                }
                log!("privacy: could not recover virtual display {target_id} on enable; disabling privacy screen");
                self.disable_locked(true)?;
                bail!(
                    "{}",
                    tr(
                        "隐私虚拟屏已异常断开，已恢复原显示器并锁屏，请重新连接",
                        "Private virtual display disconnected unexpectedly; original displays restored and workstation locked. Please reconnect."
                    )
                );
            }
            return Ok(Some(target_id));
        }

        // A previous failed restore owns its snapshot until it succeeds. Never
        // replace it with a photograph of the partially restored desktop.
        if let Err(e) = self.recover_if_needed(false) {
            self.mark_restore_pending(None, None, true);
            return Err(anyhow!("{}: {e:#}", restore_incomplete()));
        }
        let Some(vd) = &self.inner.vdisplay else {
            bail!(
                "{}",
                tr("当前模式不支持虚拟屏与隐私屏", "Virtual display manager is unavailable in this mode")
            );
        };
        if vd.driver_state(true) != DriverState::Installed {
            bail!(
                "{}",
                tr(
                    "需要先安装虚拟屏驱动（SudoVDA）才能开启隐私屏",
                    "Install the virtual display driver (SudoVDA) first to enable privacy screen",
                )
            );
        }

        // Query the current input desktop, before closing any existing windows.
        let desktop = crate::desktop::follow();
        if !begin_privacy_switch(request, || {
            desktop?;
            vd.with_stable_topology(|| {
                let (paths, _) = query_active_config()?;
                Ok(only_managed_virtual_outputs(&paths, &vd.list()))
            })
        }, close_detached)? { return Ok(None); }

        // 1. Capture current desktop icons BEFORE changing anything, then pause
        //    vdisplay's automatic icon guard so privacy owns the full icon lifecycle.
        let icon_snap = desktop_icons::capture_now();
        let auto_guard_pause = desktop_icons::pause_auto_guard();

        // Reconcile virtual displays under `vd.op_lock` BEFORE querying topology:
        // - Serializes behind any in-flight `vdisplay-restore` or attach operation.
        // - No-ops in <0.2 ms when all displays already match Windows CCD.
        // - Restores missing/CCD-inactive persistent displays and prunes dead ghosts.
        match vd.reconcile_displays_now(true) {
            Ok(rep) if rep.changed() => {
                log!("privacy: reconciled virtual displays before enable: {rep:?}");
            }
            Ok(_) => {}
            Err(e) => {
                log!("privacy: reconcile before enable failed: {e:#}");
            }
        }

        let (saved_paths, saved_modes) = query_active_config()?;
        let existing_vdisps = vd.list();
        let active_targets = collect_active_targets(&saved_paths);

        let phys_paths: Vec<&DISPLAYCONFIG_PATH_INFO> = saved_paths
            .iter()
            .filter(|p| !path_is_virtual(p, &existing_vdisps) && !is_headless_placeholder_path(p))
            .collect();
        let had_physical = !phys_paths.is_empty();
        let primary_spec = primary_physical_spec(&phys_paths, &saved_modes);

        // Reuse an existing usable virtual display (preferring one that matches
        // `preferred`, falling back to any active owned/local virtual display) so
        // privacy mode never creates an extra temporary screen when one exists.
        let (target_vd, created_vdisp_id) =
            if let Some(existing) = pick_privacy_virtual_display(&existing_vdisps, &active_targets, peer_id, |v| {
                preferred.is_none_or(|spec| saved_paths.iter().find(|p| {
                    same_luid(p.targetInfo.adapterId, v.adapter_luid) && p.targetInfo.id == v.target_id
                }).is_some_and(|p| {
                    source_device_name(p).is_some_and(|name| vdisplay::active_mode_matches(&name, spec))
                        && (spec.dpi_percent == 0 || vdisplay::query_monitor_dpi(
                            p.sourceInfo.adapterId, p.sourceInfo.id) == Some(spec.dpi_percent))
                }))
            }).cloned() {
                (existing, None)
            } else {
                let spec = preferred.unwrap_or_else(|| {
                    let (width, height, hz) = choose_virtual_spec(primary_spec.0, primary_spec.1, primary_spec.2);
                    VdisplaySpec { width, height, hz, dpi_percent: primary_spec.3 }
                });
                let info = vd.add_remote(peer_id, peer_name, DisplayKind::Temporary,
                    spec.width, spec.height, spec.hz, spec.dpi_percent)?;
                let id = info.id.clone();
                (info, Some(id))
            };

        // 3. Persist recovery marker BEFORE disabling physical monitors.
        let (saved_paths, saved_modes) = physical_recovery_snapshot(&saved_paths, &saved_modes, &existing_vdisps);
        let marker = RecoveryMarker {
            version: 1,
            had_physical,
            created_vdisp_id: created_vdisp_id.clone(),
            paths_hex: structs_to_hex(&saved_paths),
            modes_hex: structs_to_hex(&saved_modes),
            icon_snap: icon_snap.clone(),
        };
        if let Err(e) = serde_json::to_vec(&marker).map_err(anyhow::Error::from)
            .and_then(|json| crate::store::write_atomic(&self.inner.recovery_file, &json))
        {
            if let Some(cid) = &created_vdisp_id { let _ = vd.close_by_id(cid); }
            return Err(e.context("无法保存隐私屏布局恢复记录 / Could not save display recovery data"));
        }

        // 4. Disable physical displays via CCD (without SDC_SAVE_TO_DATABASE).
        // Windows can assign a different source (and scale) when promoting this
        // target to primary. Preserve the user's live virtual scale, not its
        // creation-time cache or the physical panel's DPI.
        let reused = created_vdisp_id.is_none();
        let wanted_dpi = if !had_physical {
            None
        } else if reused {
            vd.with_stable_topology(|| {
                let (paths, _) = query_active_config()?;
                let p = &paths[privacy_path_index(&paths, &target_vd)?];
                if !independent_source(&paths, p) { return Ok(None); }
                Ok(vdisplay::query_monitor_dpi(p.sourceInfo.adapterId, p.sourceInfo.id))
            }).ok().flatten()
        } else {
            Some(preferred.map_or(primary_spec.3, |s| s.dpi_percent)).filter(|dpi| *dpi != 0)
        };
        {
            let _ = crate::desktop::follow();
            if let Err(e) = ensure_private_output(vd, &target_vd.id, had_physical) {
                // Even a failed topology change can leave Windows part-way through it.
                // Verify before discarding the only copy of the pre-privacy layout.
                if let Err(restore_err) = self.restore_after_privacy(had_physical, &saved_paths, &saved_modes, created_vdisp_id.as_deref()) {
                    self.mark_restore_pending(Some(peer_id.to_owned()), Some(target_vd.id.clone()), false);
                    bail!("{}: {e:#}; {restore_err:#}", restore_incomplete());
                }
                self.clear_recovery_file();
                drop(auto_guard_pause);
                desktop_icons::schedule_restore_when_unlocked(icon_snap, true);
                return Err(e);
            }
        }
        if had_physical && private_virtual_metrics(vd, &target_vd, wanted_dpi, reused)
            == Some((primary_spec.0, primary_spec.1, primary_spec.3))
        {
            // Keep icons in their original grid cells only if their scale and geometry still match.
            desktop_icons::schedule_restore_when_unlocked(icon_snap.clone(), false);
        }

        // 5. Block physical local mouse & keyboard while allowing injected remote input.
        let blocker = InputBlocker::start();
        self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
        let target_id = target_vd.id.clone();
        *self.inner.state.lock().unwrap() = Some(ActivePrivacy {
            popout_parent: None,
            owner_peer_id: peer_id.to_string(),
            had_physical,
            target_vdisp_id: target_id.clone(),
            handoff: None,
            created_vdisp_id,
            saved_paths,
            saved_modes,
            icon_snap,
            auto_guard_pause: Some(auto_guard_pause),
            input_blocker: blocker,
            lock_failed: false,
        });
        log!(
            "privacy: enabled (virtual={} {}, primary={}x{}@{}Hz dpi={}%, had_physical={had_physical})",
            target_vd.device_name,
            target_vd.id,
            primary_spec.0,
            primary_spec.1,
            primary_spec.2,
            primary_spec.3
        );
        Ok(Some(target_id))
    }

    /// Turns privacy screen OFF.
    /// - `lock_first = false`: active turn-off by controller (restores directly).
    /// - `lock_first = true`: disconnect grace expired / forced stop — locks Windows
    ///   FIRST so the unlocked desktop is never exposed on the physical monitor.
    pub fn disable(&self, lock_first: bool) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        self.disable_locked(lock_first)
    }

    pub fn disable_from_peer(&self, peer: &str) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        if self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id != peer)
            || self.inner.recovery.lock().unwrap().as_ref().is_some_and(|p| p.owner.as_deref() != Some(peer)) {
            bail!("仅原主控可关闭隐私屏 / Only the owning controller may disable privacy screen");
        }
        self.disable_locked(false)
    }

    fn disable_locked(&self, lock_first: bool) -> Result<()> {
        self.restore_locked(lock_first, false)
    }

    fn restore_locked(&self, lock_first: bool, isolation_unknown: bool) -> Result<()> {
        if !lock_first && !isolation_unknown { crate::host::rebind_private_popouts(); }
        else { crate::host::close_private_popouts(); }
        let required_lock = self.inner.recovery.lock().unwrap().as_mut().map(|p| {
            p.lock_first |= lock_first;
            p.lock_first
        });
        if let Some(required) = required_lock { return self.retry_recovery(required); }
        let epoch = self.inner.grace_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let mut state = self.inner.state.lock().unwrap();
        let active = state.take();
        if let Some(a) = &active {
            // Publish the restriction before unlocking state: readers must not see OFF mid-restore.
            *self.inner.recovery.lock().unwrap() = Some(PendingRestore {
                owner: Some(a.owner_peer_id.clone()), target: Some(a.target_vdisp_id.clone()), lock_first, keep_extra: None,
            });
        }
        drop(state);
        let Some(mut active) = active else {
            return self.recover_if_needed(lock_first);
        };
        log!("privacy: disabling (lock_first={lock_first}, had_physical={})", active.had_physical);

        if lock_first {
            let locked = lock_workstation_and_wait(self.inner.service);
            if !locked && (active.had_physical || isolation_unknown) {
                log!("privacy: could not confirm workstation lock; not restoring the saved layout");
                active.lock_failed = true;
                *self.inner.state.lock().unwrap() = Some(active);
                *self.inner.recovery.lock().unwrap() = None; // lock failed before touching the layout
                bail!(
                    "{}",
                    tr(
                        "未确认 Windows 已锁定，未恢复原显示布局",
                        "Could not confirm the Windows lock; original layout was not restored",
                    )
                );
            }
            // In service mode (SYSTEM), attach this thread to the active input desktop
            // (Winlogon) so SetDisplayConfig succeeds directly on the lock screen.
            let _ = crate::desktop::follow();
        } else {
            // Even on manual turn-off / shutdown, follow the active input desktop in case
            // a UAC prompt or lock screen is currently shown in service mode.
            let _ = crate::desktop::follow();
        }

        // Stop local physical input blocking before restoring displays.
        drop(active.input_blocker.take());

        let res = self.restore_after_privacy(active.had_physical, &active.saved_paths,
            &active.saved_modes, active.created_vdisp_id.as_deref());
        drop(active.auto_guard_pause.take());
        if let Err(e) = res {
            log!("privacy: {e:#}; retaining original layout for retry");
            if lock_first {
                crate::host::stop_desktops_for_recovery();
            }
            if should_spawn_unlock_restore(false, active.had_physical, lock_first) {
                // Never let an old unlock watcher alter a newer privacy session.
                let ctrl = self.clone();
                let _ = thread::Builder::new().name("privacy-unlock-restore".into()).spawn(move || {
                    let deadline = Instant::now() + Duration::from_secs(300);
                    while Instant::now() < deadline && ctrl.inner.grace_gen.load(Ordering::SeqCst) == epoch {
                        if crate::desktop::user_desktop_shown() {
                            let _op = ctrl.inner.op_lock.lock().unwrap();
                            if ctrl.inner.grace_gen.load(Ordering::SeqCst) == epoch && ctrl.is_recovering()
                                && let Err(e) = ctrl.recover_if_needed(false) {
                                log!("privacy: recover on unlock failed: {e:#}");
                            }
                            return;
                        }
                        thread::sleep(Duration::from_millis(500));
                    }
                });
            }
            return Err(anyhow!("{}: {e:#}", restore_incomplete()));
        }

        self.clear_recovery_file();
        *self.inner.recovery.lock().unwrap() = None;
        if let Some(vd) = &self.inner.vdisplay { vd.resume_idle_expiry(); }
        self.restore_idle_dpi_locked();
        desktop_icons::schedule_restore_when_unlocked(active.icon_snap.take(), true);

        log!("privacy: disabled and displays restored");
        Ok(())
    }

    /// The owner may select another verified private desktop without altering Windows'
    /// topology or the original recovery snapshot. Registration and close use this same lock.
    pub(crate) fn move_primary(&self, peer: &str, sid: usize, old: &str, target: &crate::proto::MonitorDesc, bound: &Arc<AtomicBool>) -> Result<bool> {
        let _op = self.inner.op_lock.try_lock().map_err(|_| crate::monitors::DisplayUnavailable)?;
        {
            let state = self.inner.state.lock().unwrap();
            let a = state.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
            if a.retiring_target().is_some_and(|id| id != target.id) {
                bail!("正在切换屏幕，请稍后重试 / Display switch is still in progress");
            }
            if a.lock_failed || a.owner_peer_id != peer || a.target_vdisp_id != old
                || !crate::host::unique_primary(peer, sid) || crate::host::private_popout_uses(&target.id) {
                return Err(crate::monitors::DisplayUnavailable.into());
            }
        }
        let vd = self.inner.vdisplay.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
        vd.with_stable_topology(|| {
            if !vd.list().iter().any(|d| d.id == target.id && d.expires_at.is_none()
                && !matches!(&d.source, vdisplay::DisplaySource::Remote { peer_id, .. } if peer_id != peer))
                || !confirmed_private_sibling(vd, old, &target.id, peer)?.eq_ignore_ascii_case(&target.name)
                || !crate::host::unique_primary(peer, sid) {
                return Err(crate::monitors::DisplayUnavailable.into());
            }
            let mut state = self.inner.state.lock().unwrap();
            let a = state.as_mut().ok_or(crate::monitors::DisplayUnavailable)?;
            a.handoff = Some((old.to_owned(), Arc::downgrade(bound)));
            a.target_vdisp_id.clone_from(&target.id);
            crate::host::update_private_witness(peer, old, &target.id);
            Ok(a.had_physical)
        })
    }

    pub fn protected_display(&self) -> Option<String> {
        self.inner.state.lock().unwrap().as_ref().map(|a| a.target_vdisp_id.clone())
            .or_else(|| self.inner.recovery.lock().unwrap().as_ref().and_then(|p| p.target.clone()))
    }

    /// Keep the capture target AND displays the restore transaction still owns.
    /// A removed temporary ID can be reissued to a new, unrelated display in that slot.
    pub(crate) fn restore_targets(&self, vd: &VirtualDisplayManager) -> Vec<String> {
        let state = self.inner.state.lock().unwrap();
        let Some(a) = state.as_ref() else {
            return if self.is_recovering() { vd.list().into_iter().map(|d| d.id).collect() } else { Vec::new() };
        };
        let mut ids = vec![a.target_vdisp_id.clone()];
        ids.extend(a.created_vdisp_id.iter().cloned());
        ids.extend(a.retiring_target().map(str::to_owned));
        ids
    }

    fn check_display_close(&self, vd: &VirtualDisplayManager, id: &str) -> Result<()> {
        if self.is_recovering() { bail!("{}", restore_incomplete()); }
        if self.is_active()
            && (self.restore_targets(vd).iter().any(|p| p.eq_ignore_ascii_case(id)) || vd.active_display_count() <= 1)
        {
            bail!("{}", tr("这块屏正在显示、切换或用于恢复原布局。请先切到另一块虚拟屏；若仍不能关闭，须先关闭隐私模式。",
                "This display is in use or needed to restore the original layout. Switch screens first; if it is still protected, turn privacy off before closing it."));
        }
        Ok(())
    }

    pub fn close_display(&self, vd: &VirtualDisplayManager, id: &str, before: impl FnOnce()) -> Result<VirtualDisplayInfo> {
        self.close_display_if_present(vd, id, before)?
            .ok_or_else(|| anyhow!("虚拟屏不存在: {id}"))
    }

    pub fn close_display_if_present(
        &self,
        vd: &VirtualDisplayManager,
        id: &str,
        before: impl FnOnce(),
    ) -> Result<Option<VirtualDisplayInfo>> {
        let _op = self.inner.op_lock.lock().unwrap();
        self.check_display_close(vd, id)?;
        if vd.list().iter().any(|d| d.id.eq_ignore_ascii_case(id)) {
            before();
        }
        let removed = vd.close_by_id_if_present(id, self.is_active());
        if !matches!(removed, Ok(None)) {
            self.verify_after_display_change(vd)?;
        }
        removed
    }

    pub fn close_display_by_slot(&self, vd: &VirtualDisplayManager, slot: u8) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        let removed = vd.close_by_slot(slot, self.is_active(), |id| {
            self.check_display_close(vd, id)?;
            crate::host::close_detached_for_display(id);
            Ok(())
        });
        self.verify_after_display_change(vd)?;
        removed
    }

    pub(crate) fn restore_remembered_displays(
        &self, vd: &VirtualDisplayManager, peer: &str, name: &str, req: &[crate::proto::VdisplaySpec],
        cancelled: impl Fn() -> bool,
    ) -> vdisplay::RestoreOutcome {
        let _op = self.inner.op_lock.lock().unwrap();
        if self.is_active() {
            return vdisplay::RestoreOutcome {
                snapshot: vd.owned_temporary_snapshot_matched(peer, req),
                error: (!req.is_empty()).then(|| tr("隐私屏正在使用或恢复，未恢复已记住的虚拟屏",
                    "Privacy mode is active or recovering; remembered displays were not restored").into()),
            };
        }
        vd.restore_remote_displays(peer, name, req, cancelled)
    }

    /// Creates a remote virtual display serialized under `privacy.op_lock`.
    /// Rejects creation during `PendingRestore` recovery and rejects `Auto`
    /// displays when physical monitors exist (including suppressed physical
    /// monitors during active privacy mode). While privacy is active, topology
    /// persistence is disabled and woken physical monitors are re-suppressed.
    #[allow(clippy::too_many_arguments)]
    pub fn create_display(
        &self,
        vd: &VirtualDisplayManager,
        peer_id: &str,
        peer_name: &str,
        kind: DisplayKind,
        width: u16,
        height: u16,
        hz: u16,
        dpi_percent: u16,
        live_has_physical: bool,
    ) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        let is_recovering = self.is_recovering();
        let (privacy_active, privacy_had_physical) = {
            let st = self.inner.state.lock().unwrap();
            match st.as_ref() {
                Some(a) => (true, a.had_physical),
                None => (false, false),
            }
        };
        let decision = evaluate_create_display_policy(
            is_recovering,
            privacy_active,
            privacy_had_physical,
            live_has_physical,
            kind,
        )?;
        let info = vd.add_remote_with_options(
            peer_id,
            peer_name,
            kind,
            width,
            height,
            hz,
            dpi_percent,
            decision.persist_topology,
        );
        if privacy_active {
            self.verify_after_display_change(vd)?;
        }
        info
    }

    // Called under op_lock, even after a driver operation returned an error: Windows may
    // already have changed the topology. Don't report a private session we cannot verify.
    fn verify_after_display_change(&self, vd: &VirtualDisplayManager) -> Result<()> {
        let target = self.inner.state.lock().unwrap().as_ref().map(|a| (a.target_vdisp_id.clone(), a.had_physical));
        let Some((id, had_physical)) = target else { return Ok(()); };
        let Err(e) = ensure_private_output(vd, &id, had_physical) else { return Ok(()); };

        crate::host::stop_desktops_for_recovery();
        // Keep the existing input guard until Windows confirms a lock; a stale
        // headless snapshot is not proof that no physical display is visible now.
        if let Err(recovery) = self.restore_locked(true, true) {
            bail!("{}: {e:#}; {recovery:#}", restore_incomplete());
        }
        Err(e.context("无法保持隐私，已停止远程画面 / Could not keep the desktop private; streaming stopped"))
    }

    pub fn lock_error(&self) -> String {
        if self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.lock_failed) {
            tr("未能确认锁屏，未恢复原显示布局", "Windows lock was not confirmed. Original display layout was not restored.").into()
        } else { String::new() }
    }

    /// Called when `peer_id` connects: cancels any pending disconnect grace timer
    /// (privacy screen or standalone lock-on-disconnect) if owned by `peer_id`.
    /// Returns `true` if privacy screen is currently active for `peer_id`.
    pub fn on_peer_connected(&self, peer_id: &str) -> bool {
        {
            let mut pending = self.inner.pending_lock_peer.lock().unwrap();
            if pending.as_deref().is_some_and(|p| should_cancel_grace(p, peer_id)) {
                *pending = None;
                self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
                log!("privacy: owner peer reconnected within grace period; cancelled pending disconnect lock");
            }
        }
        let active_for_peer = self
            .inner
            .state
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|a| should_cancel_grace(&a.owner_peer_id, peer_id));
        if active_for_peer {
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
            log!("privacy: owner peer reconnected within grace period; keeping privacy screen active");
        }
        active_for_peer
    }

    /// Locks the host workstation when `peer_id` disconnects with "lock on disconnect"
    /// enabled (without privacy screen active). Cancels if `peer_id` reconnects within `grace`.
    pub fn lock_on_disconnect(&self, peer_id: &str, grace: Duration) {
        if self.is_active() || crate::host::peer_has_desktop(peer_id) {
            return;
        }
        *self.inner.pending_lock_peer.lock().unwrap() = Some(peer_id.to_string());
        let epoch = self.inner.grace_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let ctrl = self.clone();
        let peer = peer_id.to_string();
        if grace.is_zero() {
            log!("privacy: lock-on-disconnect enabled and session closed cleanly; locking workstation");
            let _ = thread::Builder::new().name("disconnect-lock".into()).spawn(move || {
                if ctrl.inner.grace_gen.load(Ordering::SeqCst) != epoch || crate::host::peer_has_desktop(&peer) {
                    return;
                }
                *ctrl.inner.pending_lock_peer.lock().unwrap() = None;
                let _ = lock_workstation_and_wait(ctrl.inner.service);
            });
            return;
        }
        log!(
            "privacy: lock-on-disconnect enabled; waiting {} s for reconnect before locking workstation",
            grace.as_secs()
        );
        let _ = thread::Builder::new().name("disconnect-lock-grace".into()).spawn(move || {
            let deadline = Instant::now() + grace;
            while Instant::now() < deadline {
                if ctrl.inner.grace_gen.load(Ordering::SeqCst) != epoch || crate::host::peer_has_desktop(&peer) {
                    return;
                }
                thread::sleep(Duration::from_millis(200));
            }
            if ctrl.inner.grace_gen.load(Ordering::SeqCst) != epoch || crate::host::peer_has_desktop(&peer) {
                return;
            }
            *ctrl.inner.pending_lock_peer.lock().unwrap() = None;
            log!("privacy: disconnect-lock grace elapsed; locking workstation");
            let _ = lock_workstation_and_wait(ctrl.inner.service);
        });
    }

    /// Called when `peer_id` has no remaining active desktop sessions:
    /// - `grace.is_zero()`: viewer intentionally closed the session, so lock
    ///   Windows and restore physical displays immediately without waiting.
    /// - `grace > 0`: wait `grace` for reconnect before locking and restoring
    ///   physical displays (`TIMEOUT_RECONNECT_GRACE` after QUIC idle timeout,
    ///   `RECONNECT_GRACE` for other unexpected drops / route switches).
    pub fn on_peer_disconnected(&self, peer_id: &str, grace: Duration) {
        let owns_privacy = self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id == peer_id);
        if !owns_privacy || crate::host::peer_has_primary(peer_id) { return; }

        let epoch = self.inner.grace_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let ctrl = self.clone();
        let owner = peer_id.to_owned();
        let _ = thread::Builder::new().name("privacy-disconnect".into()).spawn(move || {
            let deadline = Instant::now() + grace;
            while Instant::now() < deadline {
                if ctrl.inner.grace_gen.load(Ordering::SeqCst) != epoch { return; }
                thread::sleep(Duration::from_millis(200));
            }
            ctrl.finish_disconnect(epoch, &owner);
        });
    }

    // Returning the guard makes it impossible for the caller to wait on a new
    // transaction after checking an old timer.
    fn current_disconnect(&self, epoch: u64, owner: &str) -> Option<std::sync::MutexGuard<'_, ()>> {
        let op = self.inner.op_lock.lock().unwrap();
        (self.inner.grace_gen.load(Ordering::SeqCst) == epoch
            && self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id == owner)
            && !crate::host::peer_has_primary(owner)).then_some(op)
    }

    fn finish_disconnect(&self, epoch: u64, owner: &str) {
        let Some(_op) = self.current_disconnect(epoch, owner) else { return; };
        if let Err(e) = self.disable_locked(true) {
            log!("privacy: disconnect restore failed: {e:#}");
        }
    }

    /// Called when the host explicitly disconnects or revokes the active controller.
    pub fn on_host_disconnect(&self) {
        if self.is_active() {
            let _ = self.disable(true);
        }
    }

    /// Called when the node/service stops. On OS shutdown/reboot (`os_shutdown`),
    /// restores displays and removes the recovery marker without locking.
    pub fn shutdown(&self, os_shutdown: bool) {
        let _op = self.inner.op_lock.lock().unwrap();
        if os_shutdown && self.is_recovering() {
            let _ = self.recover_if_needed(false); // Windows itself is shutting down; no session can resume.
        } else if self.is_active() {
            let _ = self.disable_locked(!os_shutdown);
        }
    }
}

fn query_active_config() -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    unsafe {
        let flags = QDC_ONLY_ACTIVE_PATHS;
        for _ in 0..4 {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            let rc = GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count);
            if rc != ERROR_SUCCESS {
                bail!("GetDisplayConfigBufferSizes failed: {rc:?}");
            }
            if path_count == 0 {
                return Ok((Vec::new(), Vec::new()));
            }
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
                bail!("QueryDisplayConfig failed: {rc:?}");
            }
        }
        bail!("QueryDisplayConfig failed: ERROR_INSUFFICIENT_BUFFER after retries")
    }
}

fn source_device_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    unsafe {
        let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut src_name.header) != ERROR_SUCCESS.0 as i32 {
            return None;
        }
        let len = src_name
            .viewGdiDeviceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(src_name.viewGdiDeviceName.len());
        Some(String::from_utf16_lossy(&src_name.viewGdiDeviceName[..len]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveTargetKey {
    pub luid_low: u32,
    pub luid_high: i32,
    pub target_id: u32,
}

fn collect_active_targets(paths: &[DISPLAYCONFIG_PATH_INFO]) -> Vec<ActiveTargetKey> {
    paths
        .iter()
        .map(|p| ActiveTargetKey {
            luid_low: p.targetInfo.adapterId.LowPart,
            luid_high: p.targetInfo.adapterId.HighPart,
            target_id: p.targetInfo.id,
        })
        .collect()
}

fn target_is_active(v: &VirtualDisplayInfo, active_targets: &[ActiveTargetKey]) -> bool {
    active_targets.iter().any(|t| {
        t.luid_low == v.adapter_luid.LowPart
            && t.luid_high == v.adapter_luid.HighPart
            && t.target_id == v.target_id
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CreateDisplayPolicy {
    pub persist_topology: bool,
}

/// Evaluates whether a remote peer may create a virtual display and whether
/// Windows CCD / registry topology changes should be persisted.
pub(crate) fn evaluate_create_display_policy(
    is_recovering: bool,
    privacy_active: bool,
    privacy_had_physical: bool,
    live_has_physical: bool,
    kind: DisplayKind,
) -> Result<CreateDisplayPolicy> {
    if is_recovering {
        bail!("正在恢复隐私屏前的显示布局，请稍后再新建虚拟屏");
    }
    if kind == DisplayKind::Auto && ((privacy_active && privacy_had_physical) || live_has_physical) {
        bail!("当前主机存在物理显示器，不能新建自动虚拟屏");
    }
    Ok(CreateDisplayPolicy {
        persist_topology: !privacy_active,
    })
}

/// Pure selection helper: picks the first virtual display whose `(adapter_luid, target_id)`
/// is genuinely present in Windows' active CCD paths. Never falls back to GDI device names
/// (which Windows can recycle across physical monitors).
pub(crate) fn select_active_virtual_display<'a>(
    vdisps: &'a [VirtualDisplayInfo],
    active_targets: &[ActiveTargetKey],
    eligible: impl Fn(&VirtualDisplayInfo) -> bool,
) -> Option<&'a VirtualDisplayInfo> {
    vdisps.iter().find(|v| target_is_active(v, active_targets) && eligible(v))
}

/// Picks an active owned/local virtual display for privacy mode: prefers one
/// matching `matches_preferred`, and falls back to the first active owned/local
/// virtual display so pre-existing virtual screens are reused instead of spawning
/// an extra temporary display (never hijacking another peer's Remote display).
pub(crate) fn pick_privacy_virtual_display<'a>(
    vdisps: &'a [VirtualDisplayInfo],
    active_targets: &[ActiveTargetKey],
    peer_id: &str,
    matches_preferred: impl Fn(&VirtualDisplayInfo) -> bool,
) -> Option<&'a VirtualDisplayInfo> {
    let is_owned = |v: &VirtualDisplayInfo| {
        !matches!(&v.source, vdisplay::DisplaySource::Remote { peer_id: owner, .. } if owner != peer_id)
    };
    select_active_virtual_display(vdisps, active_targets, |v| is_owned(v) && matches_preferred(v))
        .or_else(|| select_active_virtual_display(vdisps, active_targets, is_owned))
}

fn path_is_virtual(path: &DISPLAYCONFIG_PATH_INFO, vdisps: &[VirtualDisplayInfo]) -> bool {
    vdisps
        .iter()
        .any(|v| same_luid(v.adapter_luid, path.targetInfo.adapterId) && v.target_id == path.targetInfo.id)
}

pub(crate) fn only_managed_virtual_outputs(paths: &[DISPLAYCONFIG_PATH_INFO], managed: &[VirtualDisplayInfo]) -> bool {
    !paths.is_empty() && paths.iter().all(|p| {
        !is_headless_placeholder_path(p) && managed.iter().filter(|v|
            same_luid(v.adapter_luid, p.targetInfo.adapterId) && v.target_id == p.targetInfo.id).count() == 1
    })
}

pub(crate) fn needs_privacy_reapply_after_sibling_close(
    privacy_active: bool,
    live_paths: &[DISPLAYCONFIG_PATH_INFO],
    all_vdisps: &[VirtualDisplayInfo],
) -> bool {
    privacy_active && live_paths.iter().any(|p| !path_is_virtual(p, all_vdisps))
}

fn primary_physical_spec(
    phys_paths: &[&DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> (u32, u32, u32, u16) {
    let mut fallback = (0u32, 0u32, 60u32, 0u16);
    for p in phys_paths {
        let idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
        let (w, h, pos) = if idx < modes.len() && modes[idx].infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
            let sm = unsafe { modes[idx].Anonymous.sourceMode };
            (sm.width, sm.height, sm.position)
        } else {
            (0, 0, POINTL { x: 1, y: 1 })
        };
        let hz = source_device_name(p)
            .and_then(|name| {
                let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                unsafe { EnumDisplaySettingsW(&HSTRING::from(name), ENUM_CURRENT_SETTINGS, &mut dm) }
                    .as_bool()
                    .then_some(crate::monitors::normalize_refresh_hz(dm.dmDisplayFrequency) as u32)
            })
            .unwrap_or(60);
        let dpi = vdisplay::query_monitor_dpi(p.sourceInfo.adapterId, p.sourceInfo.id).unwrap_or(0);
        if pos.x == 0 && pos.y == 0 && w > 0 && h > 0 {
            return (w, h, hz, dpi);
        }
        if fallback.0 == 0 && w > 0 && h > 0 {
            fallback = (w, h, hz, dpi);
        }
    }
    fallback
}

fn private_virtual_metrics(vd: &VirtualDisplayManager, target: &VirtualDisplayInfo,
    wanted: Option<u16>, reused: bool) -> Option<(u32, u32, u16)> {
    let metrics = vd.with_stable_topology(|| {
        let (paths, modes) = query_active_config()?;
        let managed = vd.list();
        let p = confirmed_private_path(&paths, &managed, &target.id)?;
        if !same_luid(p.targetInfo.adapterId, target.adapter_luid) || p.targetInfo.id != target.target_id
            || !independent_source(&paths, p) {
            return Err(LayoutNotReady.into());
        }
        let src = p.sourceInfo;
        let observed = vdisplay::query_monitor_dpi(src.adapterId, src.id);
        let effective = if let (Some(want), Some(now)) = (wanted, observed) && want != now {
            vdisplay::set_monitor_dpi(src.adapterId, src.id, want, reused.then_some(now));
            vdisplay::query_monitor_dpi(src.adapterId, src.id)
        } else { observed };
        let size = source_rect(p, &modes).map(|(_, _, w, h)| (w, h));
        log!("privacy: virtual {} size={size:?} dpi wanted={wanted:?} observed={observed:?} effective={effective:?} reused={reused}", target.id);
        Ok(size.zip(effective).map(|((w, h), dpi)| (w, h, dpi)))
    });
    match metrics {
        Ok(value) => value,
        Err(e) => { log!("privacy: virtual {} scale unavailable: {e:#}", target.id); None }
    }
}

fn privacy_path_index(paths: &[DISPLAYCONFIG_PATH_INFO], target: &VirtualDisplayInfo) -> Result<usize> {
    paths.iter().position(|p| {
        same_luid(p.targetInfo.adapterId, target.adapter_luid) && p.targetInfo.id == target.target_id
    }).ok_or_else(|| anyhow!("{}", tr("目标虚拟屏已断开，已取消开启隐私屏",
        "The selected virtual display is no longer active; privacy screen was cancelled")))
}

/// A capture boundary must not trust cached GDI names or infer that DXGI's single
/// output means a physical clone is off. Inspect every active CCD target together.
pub(crate) fn confirmed_private_source(vd: &VirtualDisplayManager, id: &str) -> Result<String> {
    let displays = vd.list();
    let (paths, _) = query_active_config()?;
    let selected = confirmed_private_path(&paths, &displays, id)?;
    source_device_name(selected).filter(|name| !name.is_empty())
        .ok_or_else(|| anyhow!("无法确认隐私屏采集源 / Privacy capture source unavailable"))
}

/// After the old display is retired it need not still exist; the new source
/// must remain isolated and independently addressable on every subsequent reopen.
pub(crate) fn confirmed_handoff_source(vd: &VirtualDisplayManager, id: &str) -> Result<String> {
    let displays = vd.list();
    let (paths, modes) = query_active_config()?;
    let p = confirmed_private_path(&paths, &displays, id)?;
    if !independent_source(&paths, p) || (paths.len() > 1 && !distinct_desktops(&paths, &modes)) {
        return Err(crate::monitors::DisplayUnavailable.into());
    }
    source_device_name(p).filter(|s| !s.is_empty()).ok_or_else(|| crate::monitors::DisplayUnavailable.into())
}

/// A sibling must be independently addressable: two virtual targets cloned
/// from one CCD source do not represent two different capturable desktops.
pub(crate) fn confirmed_private_sibling(vd: &VirtualDisplayManager, primary: &str, id: &str, owner: &str) -> Result<String> {
    let displays = vd.list();
    let (paths, modes) = query_active_config()?;
    if !distinct_desktops(&paths, &modes) { return Err(crate::monitors::DisplayUnavailable.into()); }
    let selected = private_sibling_path(&paths, &displays, primary, id, owner)?;
    source_device_name(selected).filter(|s| !s.is_empty()).ok_or_else(|| crate::monitors::DisplayUnavailable.into())
}

// Different adapters may assign different source IDs to the same mirrored
// desktop. Use the active source modes in this same CCD result, not the
// persisted Windows topology. Reject incomplete, overlapping or empty sources.
fn distinct_desktops(paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) -> bool {
    paths.len() >= 2 && disjoint_desktops(paths, modes, None)
}

fn extra_is_restored(d: &VirtualDisplayInfo, independent: bool, paths: &[DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO]) -> bool {
    let Some(i) = paths.iter().position(|p| same_luid(p.targetInfo.adapterId, d.adapter_luid)
        && p.targetInfo.id == d.target_id) else { return false; };
    !independent || (independent_source(paths, &paths[i]) && disjoint_desktops(paths, modes, Some(i)))
}

// When checking a single restored display, keep unrelated existing mirrors legal.
fn disjoint_desktops(paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO], only: Option<usize>) -> bool {
    let mut rects = Vec::with_capacity(paths.len());
    for (i, p) in paths.iter().enumerate() {
        let Some(mode) = modes.get(unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize) else { return false; };
        if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE ||
            !same_luid(mode.adapterId, p.sourceInfo.adapterId) || mode.id != p.sourceInfo.id { return false; }
        let s = unsafe { mode.Anonymous.sourceMode };
        if s.width == 0 || s.height == 0 { return false; }
        let (x, y) = (i64::from(s.position.x), i64::from(s.position.y));
        let (right, bottom) = (x + i64::from(s.width), y + i64::from(s.height));
        if rects.iter().enumerate().any(|(j, &(l, t, r, b))| only.is_none_or(|n| n == i || n == j)
            && x < r && l < right && y < b && t < bottom) { return false; }
        rects.push((x, y, right, bottom));
    }
    !rects.is_empty()
}

fn private_sibling_path<'a>(paths: &'a [DISPLAYCONFIG_PATH_INFO], displays: &[VirtualDisplayInfo],
    primary: &str, id: &str, owner: &str) -> Result<&'a DISPLAYCONFIG_PATH_INFO> {
    let owned = |key: &str| displays.iter().filter(|d| d.id == key).count() == 1
        && displays.iter().any(|d| d.id == key &&
            !matches!(&d.source, vdisplay::DisplaySource::Remote { peer_id, .. } if peer_id != owner));
    if id.eq_ignore_ascii_case(primary) || !owned(primary) || !owned(id)
        || paths.iter().any(|p| !independent_source(paths, p)) {
        return Err(crate::monitors::DisplayUnavailable.into());
    }
    let main = confirmed_private_path(paths, displays, primary)?;
    let child = confirmed_private_path(paths, displays, id)?;
    if same_luid(main.targetInfo.adapterId, child.targetInfo.adapterId)
        && main.targetInfo.id == child.targetInfo.id {
        return Err(crate::monitors::DisplayUnavailable.into());
    }
    Ok(child)
}

fn independent_source(paths: &[DISPLAYCONFIG_PATH_INFO], selected: &DISPLAYCONFIG_PATH_INFO) -> bool {
    paths.iter().filter(|p| same_luid(p.sourceInfo.adapterId, selected.sourceInfo.adapterId)
        && p.sourceInfo.id == selected.sourceInfo.id).count() == 1
}

fn confirmed_private_path<'a>(paths: &'a [DISPLAYCONFIG_PATH_INFO], displays: &[VirtualDisplayInfo], id: &str)
    -> Result<&'a DISPLAYCONFIG_PATH_INFO>
{
    let target = displays.iter().find(|v| v.id.eq_ignore_ascii_case(id))
        .ok_or_else(|| anyhow!("未找到目标虚拟屏 / Privacy target not found"))?;
    if paths.iter().any(|p| !path_is_virtual(p, displays)) {
        bail!("存在未受保护的活动输出 / An unprotected display output is active");
    }
    Ok(&paths[privacy_path_index(paths, target)?])
}

/// Never classify an unknown/forced target as safe to stream. If any non-managed
/// output is active, suppress it temporarily and verify a fresh CCD snapshot.
fn ensure_private_output(vd: &VirtualDisplayManager, id: &str, can_restore_outputs: bool) -> Result<()> {
    confirm_or_suppress(can_restore_outputs, || {
        let displays = vd.list();
        let (paths, _) = query_active_config()?;
        if needs_privacy_reapply_after_sibling_close(true, &paths, &displays) { return Ok(false); }
        let selected = confirmed_private_path(&paths, &displays, id)?;
        source_device_name(selected).filter(|name| !name.is_empty())
            .ok_or_else(|| anyhow!("无法确认隐私屏采集源 / Privacy capture source unavailable"))?;
        Ok(true)
    }, || {
        let displays = vd.list();
        let target = displays.iter().find(|v| v.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| anyhow!("未找到目标虚拟屏 / Privacy target not found"))?;
        disable_physical_keep_virtual(target, &displays)
    })
}

fn confirm_or_suppress(can_restore: bool, mut confirmed: impl FnMut() -> Result<bool>,
    suppress: impl FnOnce() -> Result<()>) -> Result<()> {
    if confirmed()? { return Ok(()); }
    // A forced/unknown output may be a real connector. Do not send its pixels
    // or disable it without a restorable layout.
    if !can_restore { bail!("仍有无法识别的活动输出 / An unidentified display is active"); }
    suppress()?;
    if !confirmed()? { bail!("无法确认所有物理屏已关闭 / A display is still active after re-suppression"); }
    Ok(())
}

/// Applies a CCD display topology containing ONLY virtual display path(s), with
/// `target_vd` positioned at `(0, 0)` as the primary desktop, WITHOUT saving to
/// Windows' persistent display database.
fn disable_physical_keep_virtual(
    target_vd: &VirtualDisplayInfo,
    all_vdisps: &[VirtualDisplayInfo],
) -> Result<()> {
    let (paths, mut modes) = query_active_config()?;
    let mut virt_paths: Vec<DISPLAYCONFIG_PATH_INFO> = paths
        .into_iter()
        .filter(|p| path_is_virtual(p, all_vdisps))
        .collect();
    // Place the target virtual display at (0, 0) so Windows designates it as primary,
    // and shift any other active virtual displays cleanly to its right.
    let primary_idx = privacy_path_index(&virt_paths, target_vd)?;
    let mut primary_sidx: Option<usize> = None;
    let mut next_x = 0i32;
    for (i, p) in virt_paths.iter_mut().enumerate() {
        p.flags |= DISPLAYCONFIG_PATH_ACTIVE;
        let sidx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
        if sidx < modes.len() && modes[sidx].infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
            if i == primary_idx {
                modes[sidx].Anonymous.sourceMode.position = POINTL { x: 0, y: 0 };
                let w = unsafe { modes[sidx].Anonymous.sourceMode.width } as i32;
                next_x = next_x.max(w);
                primary_sidx = Some(sidx);
            }
        }
    }
    for (i, p) in virt_paths.iter().enumerate() {
        if i == primary_idx {
            continue;
        }
        let sidx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
        if Some(sidx) == primary_sidx {
            continue;
        }
        if sidx < modes.len() && modes[sidx].infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
            modes[sidx].Anonymous.sourceMode.position = POINTL { x: next_x, y: 0 };
            let w = unsafe { modes[sidx].Anonymous.sourceMode.width } as i32;
            next_x += w;
        }
    }

    // IMPORTANT: omit SDC_SAVE_TO_DATABASE so a power loss or reboot restores physical monitors automatically.
    let rc = unsafe {
        SetDisplayConfig(
            Some(&virt_paths),
            Some(&modes),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
        )
    };
    if rc != ERROR_SUCCESS.0 as i32 {
        bail!(
            "{} (SetDisplayConfig={rc})",
            tr("无法关闭物理显示器", "Failed to disable physical displays")
        );
    }
    Ok(())
}

// Windows CCD marks headless placeholder / forced-availability outputs with
// targetAvailable == FALSE or DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_{BOOT,PATH,SYSTEM}.
const DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_MASK: u32 = 0x0000_0004 | 0x0000_0008 | 0x0000_0010;

pub(crate) fn is_headless_placeholder_path(p: &DISPLAYCONFIG_PATH_INFO) -> bool {
    !p.targetInfo.targetAvailable.as_bool()
        || (p.targetInfo.statusFlags & DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_MASK) != 0
}

pub(crate) fn original_physical_visible(saved: &[DISPLAYCONFIG_PATH_INFO], live: &[DISPLAYCONFIG_PATH_INFO],
    managed: &[VirtualDisplayInfo]) -> bool {
    saved.iter().filter(|p| !path_is_virtual(p, managed) && !is_headless_placeholder_path(p)).any(|p| live.iter().any(|q|
        same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId) && p.targetInfo.id == q.targetInfo.id))
}

fn source_rect(p: &DISPLAYCONFIG_PATH_INFO, modes: &[DISPLAYCONFIG_MODE_INFO]) -> Option<(i32, i32, u32, u32)> {
    let idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
    let m = modes.get(idx)?;
    if m.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE { return None; }
    let src = unsafe { m.Anonymous.sourceMode };
    Some((src.position.x, src.position.y, src.width, src.height))
}

fn same_refresh(want: DISPLAYCONFIG_RATIONAL, got: DISPLAYCONFIG_RATIONAL) -> bool {
    if want.Numerator == 0 || want.Denominator == 0 { return true; }
    if got.Numerator == 0 || got.Denominator == 0 { return false; }
    let a = f64::from(want.Numerator) / f64::from(want.Denominator);
    let b = f64::from(got.Numerator) / f64::from(got.Denominator);
    (a - b).abs() <= a * 0.002 // e.g. 59.94 and 60, never 30 and 60
}

fn target_signal(p: &DISPLAYCONFIG_PATH_INFO, modes: &[DISPLAYCONFIG_MODE_INFO]) -> Option<DISPLAYCONFIG_VIDEO_SIGNAL_INFO> {
    let idx = unsafe { p.targetInfo.Anonymous.modeInfoIdx } as usize;
    let m = modes.get(idx)?;
    if m.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_TARGET || m.id != p.targetInfo.id
        || !same_luid(m.adapterId, p.targetInfo.adapterId) { return None; }
    let s = unsafe { m.Anonymous.targetMode.targetVideoSignalInfo };
    (s.activeSize.cx != 0 && s.activeSize.cy != 0 && s.vSyncFreq.Numerator != 0
        && s.vSyncFreq.Denominator != 0).then_some(s)
}

fn path_is_saved_virtual(path: &DISPLAYCONFIG_PATH_INFO, vdisps: &[VirtualDisplayInfo]) -> bool {
    path_is_virtual(path, vdisps)
        || matches!(
            path.targetInfo.outputTechnology,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL
        )
}

fn rects_touch_edge(a: (i32, i32, u32, u32), b: (i32, i32, u32, u32)) -> bool {
    let (ax1, ay1, ax2, ay2) = (a.0 as i64, a.1 as i64, a.0 as i64 + a.2 as i64, a.1 as i64 + a.3 as i64);
    let (bx1, by1, bx2, by2) = (b.0 as i64, b.1 as i64, b.0 as i64 + b.2 as i64, b.1 as i64 + b.3 as i64);
    let x_overlap = ax1.max(bx1) < ax2.min(bx2);
    let y_overlap = ay1.max(by1) < ay2.min(by2);
    let x_touch = ax1.max(bx1) <= ax2.min(bx2);
    let y_touch = ay1.max(by1) <= ay2.min(by2);
    (x_touch && y_overlap) || (y_touch && x_overlap)
}

fn compact_disconnected_sources(phys: &[DISPLAYCONFIG_PATH_INFO], modes: &mut [DISPLAYCONFIG_MODE_INFO]) {
    let mut idxs: Vec<usize> = Vec::new();
    for p in phys {
        let idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
        if !idxs.contains(&idx) && source_rect(p, modes).is_some() {
            idxs.push(idx);
        }
    }
    if idxs.len() <= 1 {
        return;
    }
    let rect_of = |modes: &[DISPLAYCONFIG_MODE_INFO], idx: usize| -> (i32, i32, u32, u32) {
        let s = unsafe { modes[idx].Anonymous.sourceMode };
        (s.position.x, s.position.y, s.width, s.height)
    };
    for _ in 0..idxs.len() {
        let mut comp = vec![false; idxs.len()];
        let mut stack = vec![0usize];
        comp[0] = true;
        while let Some(u) = stack.pop() {
            let ru = rect_of(modes, idxs[u]);
            for v in 0..idxs.len() {
                if !comp[v] && rects_touch_edge(ru, rect_of(modes, idxs[v])) {
                    comp[v] = true;
                    stack.push(v);
                }
            }
        }
        if comp.iter().all(|&c| c) {
            break;
        }
        // Find the closest disconnected source to the primary component and translate its component to touch.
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
                // Ensure the translated rectangle shares a positive-length edge, never just a corner.
                let shifted = ((b.0 as i64 + dx) as i32, (b.1 as i64 + dy) as i32, b.2, b.3);
                if !rects_touch_edge(a, shifted) {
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
                if !comp[v] && !move_set[v] && rects_touch_edge(ru, rect_of(modes, idxs[v])) {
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

/// Strip managed or indirect virtual displays from the physical recovery snapshot so
/// closing or changing an optional virtual screen can never block restoring the physical
/// desktop. Compacts any gap left by a removed middle virtual display and anchors `(0, 0)`
/// when a virtual display was previously primary.
pub(crate) fn physical_recovery_snapshot(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO],
    managed: &[VirtualDisplayInfo],
) -> (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>) {
    let phys: Vec<DISPLAYCONFIG_PATH_INFO> = paths
        .iter()
        .copied()
        .filter(|p| !path_is_saved_virtual(p, managed) && !is_headless_placeholder_path(p))
        .collect();
    if phys.is_empty() {
        return (paths.to_vec(), modes.to_vec());
    }
    let mut out_modes = modes.to_vec();
    compact_disconnected_sources(&phys, &mut out_modes);
    let has_origin = phys.iter().any(|p| source_rect(p, &out_modes).is_some_and(|(x, y, _, _)| x == 0 && y == 0));
    if !has_origin
        && let Some((dx, dy, _, _)) = phys.iter().find_map(|p| source_rect(p, &out_modes))
    {
        let mut shifted = std::collections::HashSet::new();
        for p in &phys {
            let idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
            if shifted.insert(idx)
                && let Some(m) = out_modes.get_mut(idx)
                && m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            {
                unsafe {
                    m.Anonymous.sourceMode.position.x -= dx;
                    m.Anonymous.sourceMode.position.y -= dy;
                }
            }
        }
    }
    (phys, out_modes)
}

/// GDI numbering and CCD array order can change when the temporary VDA disappears.
/// Verify original target identity and desktop geometry, not path count/API success.
/// Extra live paths are permitted ONLY when they are managed SudoVDA virtual displays.
/// Managed/indirect virtual outputs in legacy snapshots are optional when physical outputs exist.
pub(crate) fn same_saved_layout_with_managed(
    saved: &[DISPLAYCONFIG_PATH_INFO],
    saved_modes: &[DISPLAYCONFIG_MODE_INFO],
    now: &[DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO],
    managed: &[VirtualDisplayInfo],
) -> bool {
    let required: Vec<&DISPLAYCONFIG_PATH_INFO> = saved
        .iter()
        .filter(|p| !path_is_saved_virtual(p, managed))
        .collect();
    let expected: Vec<&DISPLAYCONFIG_PATH_INFO> = if required.is_empty() {
        saved.iter().collect()
    } else {
        required
    };
    if expected.is_empty() || now.len() < expected.len() {
        return false;
    }
    let virtual_at_origin = now.iter().any(|q| {
        path_is_virtual(q, managed) && source_rect(q, modes).is_some_and(|(x, y, _, _)| x == 0 && y == 0)
    });
    let saved_has_origin = expected.iter().any(|p| {
        source_rect(p, saved_modes).is_some_and(|(x, y, _, _)| x == 0 && y == 0)
    });
    let live_expected_has_origin = expected.iter().any(|p| {
        now.iter().any(|q| {
            same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId)
                && p.targetInfo.id == q.targetInfo.id
                && source_rect(q, modes).is_some_and(|(x, y, _, _)| x == 0 && y == 0)
        })
    });
    let (dx, dy) = if virtual_at_origin || (!saved_has_origin && live_expected_has_origin) {
        expected.first().and_then(|p| {
            let (sx, sy, _, _) = source_rect(p, saved_modes)?;
            let q = now.iter().find(|q| {
                same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId) && p.targetInfo.id == q.targetInfo.id
            })?;
            let (lx, ly, _, _) = source_rect(q, modes)?;
            Some((lx - sx, ly - sy))
        }).unwrap_or((0, 0))
    } else {
        (0, 0)
    };
    let all_saved_match = expected.iter().all(|p| {
        source_rect(p, saved_modes).is_some_and(|(sx, sy, sw, sh)| {
            let want_rect = (sx + dx, sy + dy, sw, sh);
            now.iter().any(|q|
                same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId) && p.targetInfo.id == q.targetInfo.id
                && p.targetInfo.rotation == q.targetInfo.rotation
                && same_refresh(p.targetInfo.refreshRate, q.targetInfo.refreshRate)
                && source_rect(q, modes) == Some(want_rect)
                && (path_is_virtual(p, managed) || target_signal(p, saved_modes).is_none_or(|want| target_signal(q, modes).is_some_and(|got|
                    want.activeSize == got.activeSize && want.scanLineOrdering == got.scanLineOrdering
                        && same_refresh(want.vSyncFreq, got.vSyncFreq)))))
        })
    });
    if !all_saved_match {
        return false;
    }
    now.iter().all(|q| {
        expected.iter().any(|p| same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId) && p.targetInfo.id == q.targetInfo.id)
            || path_is_virtual(q, managed)
    })
}

#[allow(dead_code)]
fn same_saved_layout(saved: &[DISPLAYCONFIG_PATH_INFO], saved_modes: &[DISPLAYCONFIG_MODE_INFO],
    now: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) -> bool {
    same_saved_layout_with_managed(saved, saved_modes, now, modes, &[])
}

/// Seven consecutive observations at 250ms spacing include a full 1.5s after
/// the last mismatch. One exact retry after two mismatches; never loop forever.
pub(crate) fn settle_saved_layout(mut observe: impl FnMut() -> Option<bool>, repair: impl FnMut(), wait: impl FnMut()) -> bool {
    settle_display_restore(|| observe().map(|matches| (matches, true)), repair, wait).is_some()
}

// Additional virtual displays are best effort; only the original layout can clear recovery.
fn settle_display_restore(mut observe: impl FnMut() -> Option<(bool, bool)>, mut repair: impl FnMut(), mut wait: impl FnMut()) -> Option<bool> {
    let (mut original, mut complete, mut missing, mut retried) = (0, 0, 0, false);
    for i in 0..20 {
        match observe() {
            Some((true, extras)) => {
                original += 1;
                complete = if extras { complete + 1 } else { 0 };
                missing = 0;
                if complete >= 7 { return Some(true); }
            }
            Some((false, _)) => {
                original = 0; complete = 0; missing += 1;
                if missing >= 2 && !retried { retried = true; repair(); }
            }
            None => { original = 0; complete = 0; missing = 0; }
        }
        if i < 19 { wait(); }
    }
    (original >= 7).then_some(false)
}

// A strict restore can itself wake an originally inactive target before its mode is verified.
fn rollback_covers_targets(live: &[ActiveTargetKey], before: &[ActiveTargetKey], requested: &[ActiveTargetKey]) -> bool {
    live.iter().all(|t| before.contains(t) || requested.contains(t))
}

fn recover_visible_layout(
    matches: bool, retire_temporary: bool, may_restore: bool, mut apply: impl FnMut(bool) -> Result<()>,
    mut observe: impl FnMut(bool) -> Option<bool>, mut wait: impl FnMut(),
) -> Result<()> {
    if matches && !retire_temporary {
        if settle_saved_layout(|| observe(false), || {}, &mut wait) { return Ok(()); }
        bail!("原显示器布局未稳定；未改动当前显示配置 / Original layout unstable; current settings left unchanged");
    }
    if !matches && !may_restore {
        bail!("原显示器布局不匹配；请在被控机恢复原显示模式后重连 / Restore the original display mode locally, then reconnect");
    }
    let attempt = apply(false).and_then(|()| {
        if !settle_saved_layout(|| observe(false), || {}, &mut wait) {
            bail!("原显示器布局未稳定恢复 / Original display layout did not stabilize");
        }
        Ok(())
    });
    if let Err(e) = attempt {
        if observe(true) != Some(true) || !settle_saved_layout(|| observe(true), || {}, &mut wait) {
            apply(true).map_err(|rollback| anyhow!("{e:#}; display rollback failed: {rollback:#}"))?;
            if !settle_saved_layout(|| observe(true), || {}, &mut wait) {
                bail!("{e:#}; display rollback did not stabilize");
            }
        }
        return Err(e);
    }
    Ok(())
}

fn log_recovery_outputs(stage: &str, paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) {
    for p in paths {
        if let (Some((_, _, w, h)), Some(s)) = (source_rect(p, modes), target_signal(p, modes)) {
            log!("privacy: {stage} target={} desktop={w}x{h} signal={}x{} @ {}/{}",
                p.targetInfo.id, s.activeSize.cx, s.activeSize.cy, s.vSyncFreq.Numerator, s.vSyncFreq.Denominator);
        }
    }
}

fn apply_exact_layout(operation: &str, paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) -> Result<()> {
    let rc = unsafe { SetDisplayConfig(Some(paths), Some(modes), SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG) };
    log!("privacy: exact {operation} SetDisplayConfig={rc}");
    if rc != ERROR_SUCCESS.0 as i32 { bail!("SetDisplayConfig {operation} failed: {rc}"); }
    Ok(())
}

fn apply_saved_layout(paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) -> bool {
    if paths.is_empty() { return false; }
    let rc = unsafe { SetDisplayConfig(Some(paths), Some(modes), SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES) };
    log!("privacy: saved fallback SetDisplayConfig={rc}");
    rc == ERROR_SUCCESS.0 as i32
}

/// Restores the physical display layout from `saved_paths`/`saved_modes`, falling
/// back to Windows' CCD database (`SDC_USE_DATABASE_CURRENT`) and then built-in
/// extend/internal topologies so the host can never remain dark.
/// Returns `true` if `SetDisplayConfig` succeeded.
fn restore_display_config(
    saved_paths: Option<&[DISPLAYCONFIG_PATH_INFO]>,
    saved_modes: Option<&[DISPLAYCONFIG_MODE_INFO]>,
) -> bool {
    unsafe {
        if let (Some(paths), Some(modes)) = (saved_paths, saved_modes)
            && !paths.is_empty()
        {
            if apply_exact_layout("restore", paths, modes).is_ok() || apply_saved_layout(paths, modes) { return true; }
            log!("privacy: saved SetDisplayConfig restore failed; trying SDC_USE_DATABASE_CURRENT");
        }
        let rc = SetDisplayConfig(None, None, SDC_APPLY | SDC_USE_DATABASE_CURRENT);
        if rc == ERROR_SUCCESS.0 as i32 {
            return true;
        }
        log!("privacy: SDC_USE_DATABASE_CURRENT returned {rc}; trying SDC_TOPOLOGY_EXTEND / INTERNAL");
        // Note: SDC_TOPOLOGY_* flags must NOT be combined with SDC_ALLOW_CHANGES (returns ERROR_INVALID_PARAMETER 87).
        let rc_ext = SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND);
        if rc_ext == ERROR_SUCCESS.0 as i32 {
            return true;
        }
        let rc_int = SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_INTERNAL);
        if rc_int == ERROR_SUCCESS.0 as i32 {
            return true;
        }
        log!("privacy: fallback topology restore returned ext={rc_ext}, int={rc_int}");
        false
    }
}

/// Pure helper: whether `disable` should spawn the background unlock-restore
/// watcher after `SetDisplayConfig` failed on the Winlogon desktop.
pub(crate) fn should_spawn_unlock_restore(restored: bool, had_physical: bool, lock_first: bool) -> bool {
    !restored && had_physical && lock_first
}

/// A secure desktop can also be a UAC prompt. Only WTS can confirm the session lock.
fn session_locked(service: bool) -> bool {
    use windows::Win32::System::RemoteDesktop::{
        WTSFreeMemory, WTSGetActiveConsoleSessionId, WTSINFOEXW, WTSQuerySessionInformationW,
        WTSSessionInfoEx, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
    };
    let mut buf = windows::core::PWSTR::null();
    let mut len = 0;
    unsafe {
        let session_id = if service {
            let console = WTSGetActiveConsoleSessionId();
            if console != u32::MAX { console } else { WTS_CURRENT_SESSION }
        } else {
            WTS_CURRENT_SESSION
        };
        if WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), session_id,
            WTSSessionInfoEx, &mut buf, &mut len).is_err() || buf.is_null() { return false; }
        let locked = len as usize >= size_of::<WTSINFOEXW>() && {
            let info = &*buf.0.cast::<WTSINFOEXW>();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32
        };
        WTSFreeMemory(buf.0.cast());
        locked
    }
}

fn wait_for_session_lock(service: bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if session_locked(service) {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    session_locked(service)
}

fn lock_workstation_and_wait(service: bool) -> bool {
    if session_locked(service) {
        return true;
    }
    if service {
        // In service mode (SYSTEM), spawning rundll32 in the interactive user's
        // session is far more reliable than impersonated LockWorkStation.
        match spawn_lock_as_user() {
            Ok(()) => {
                if wait_for_session_lock(true, Duration::from_millis(2500)) {
                    log!("privacy: workstation locked via user helper before restoring physical displays");
                    return true;
                }
            }
            Err(e) => {
                log!("privacy: spawn_lock_as_user failed: {e:#}; trying impersonated LockWorkStation");
            }
        }
        match crate::term_proc::as_user(true, || unsafe { LockWorkStation() }) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log!("privacy: impersonated LockWorkStation failed: {e}"),
            Err(e) => log!("privacy: as_user(LockWorkStation) failed: {e:#}"),
        }
        if wait_for_session_lock(true, Duration::from_millis(1500)) {
            log!("privacy: workstation locked via impersonation fallback");
            return true;
        }
        return false;
    }

    if let Err(e) = unsafe { LockWorkStation() } {
        log!("privacy: LockWorkStation failed: {e}; waiting briefly for desktop transition");
    }
    if wait_for_session_lock(false, Duration::from_millis(4000)) {
        log!("privacy: workstation locked before restoring physical displays");
        return true;
    }
    false
}

fn spawn_lock_as_user() -> Result<()> {
    use windows::Win32::{
        Foundation::CloseHandle,
        Security::{DuplicateTokenEx, SecurityIdentification, TOKEN_ALL_ACCESS, TokenPrimary},
        System::{
            RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken},
            Threading::{CREATE_NO_WINDOW, CreateProcessAsUserW, PROCESS_INFORMATION, STARTUPINFOW},
        },
    };
    use windows::core::{PCWSTR, PWSTR};
    unsafe {
        let session = WTSGetActiveConsoleSessionId();
        if session == u32::MAX {
            bail!("no active console session");
        }
        let mut user_tok = windows::Win32::Foundation::HANDLE::default();
        WTSQueryUserToken(session, &mut user_tok).map_err(|e| anyhow!("WTSQueryUserToken: {e}"))?;
        let mut primary = windows::Win32::Foundation::HANDLE::default();
        let dup = DuplicateTokenEx(user_tok, TOKEN_ALL_ACCESS, None, SecurityIdentification, TokenPrimary, &mut primary);
        let _ = CloseHandle(user_tok);
        dup.map_err(|e| anyhow!("DuplicateTokenEx: {e}"))?;

        let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let cmd_str = format!("\"{sysroot}\\System32\\rundll32.exe\" user32.dll,LockWorkStation\0");
        let mut cmd: Vec<u16> = cmd_str.encode_utf16().collect();
        let mut desktop: Vec<u16> = "winsta0\\default\0".encode_utf16().collect();
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        let res = CreateProcessAsUserW(
            Some(primary),
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        );
        let _ = CloseHandle(primary);
        res.map_err(|e| anyhow!("CreateProcessAsUserW(LockWorkStation): {e}"))?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        Ok(())
    }
}

/// Blocks physical local keyboard and mouse input on the host while allowing
/// all `SendInput`-injected remote control events through. `Ctrl+Alt+Del`
/// bypasses `WH_KEYBOARD_LL` at the Windows kernel level.
struct InputBlocker {
    tid: u32,
    join: Option<JoinHandle<()>>,
}

impl InputBlocker {
    fn start() -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let handle = thread::Builder::new()
            .name("privacy-input-block".into())
            .spawn(move || unsafe {
                let _ = crate::desktop::follow();
                let tid = GetCurrentThreadId();
                let inst = GetModuleHandleW(None).ok();
                let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_block_proc), inst.map(Into::into), 0).ok();
                let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_block_proc), inst.map(Into::into), 0).ok();
                let _ = tx.send(tid);
                if kb.is_none() && ms.is_none() {
                    return;
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Some(h) = kb {
                    let _ = UnhookWindowsHookEx(h);
                }
                if let Some(h) = ms {
                    let _ = UnhookWindowsHookEx(h);
                }
            })
            .ok()?;
        let tid = rx.recv_timeout(Duration::from_secs(2)).ok()?;
        Some(Self { tid, join: Some(handle) })
    }
}

impl Drop for InputBlocker {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}

unsafe extern "system" fn kb_block_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if (kb.flags.0 & LLKHF_INJECTED.0) == 0 {
                return LRESULT(1);
            }
        }
        CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam)
    }
}

unsafe extern "system" fn mouse_block_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            if (ms.flags & LLMHF_INJECTED) == 0 {
                return LRESULT(1);
            }
        }
        CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam)
    }
}

#[cfg(test)]
#[path = "privacy_popout_tests.rs"]
mod privacy_popout_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_primary_previous_source_retires_after_exact_capture_binds_or_session_ends() {
        let bound = Arc::new(AtomicBool::new(false));
        let ticket = ("A".to_string(), Arc::downgrade(&bound));
        assert_eq!(pending_source(Some(&ticket)), Some("A"));
        bound.store(true, Ordering::Release);
        assert_eq!(pending_source(Some(&ticket)), None);
        let next = Arc::new(AtomicBool::new(false));
        let second = ("B".to_string(), Arc::downgrade(&next));
        assert_eq!(pending_source(Some(&second)), Some("B"));
        drop(next);
        assert_eq!(pending_source(Some(&second)), None);
    }

    #[test]
    fn detached_display_blocked_while_privacy_topology_is_changing() {
        let p = PrivacyController::new(PathBuf::from("detached-test.key"), false, None);
        assert!(p.permits_detached_display());
        let op = p.inner.op_lock.lock().unwrap();
        assert!(!p.permits_detached_display());
        drop(op);
        assert!(p.permits_detached_display());
    }

    #[test]
    fn issue34_private_grant_only_accepts_a_distinct_screen_for_its_live_owner() {
        let ok = private_sibling_allowed;
        assert!(ok(true, "owner", "owner", "screen-a", "screen-b", "grant", "grant", true));
        assert!(!ok(true, "owner", "visitor", "screen-a", "screen-b", "grant", "grant", true));
        assert!(!ok(false, "owner", "owner", "screen-a", "screen-b", "grant", "grant", true));
        assert!(!ok(true, "owner", "owner", "screen-a", "SCREEN-A", "grant", "grant", true));
        assert!(!ok(true, "owner", "owner", "screen-a", "screen-b", "grant", "old", true));
        assert!(!ok(true, "owner", "owner", "screen-a", "screen-b", "grant", "grant", false));
        let p = PrivacyController::new(PathBuf::from("private-popout-test.key"), false, None);
        assert!(p.admit_detached("owner", "screen-b", Some("stale"), |_| panic!("must not register")).is_err());
        let guard = p.inner.op_lock.lock().unwrap();
        assert!(p.admit_detached("owner", "screen-b", None, |_| panic!("transition")).is_err());
        drop(guard);
        p.admit_detached("owner", "screen-b", None, |private| assert!(private.is_none())).unwrap();
    }

    #[test]
    fn restore_recovery_preserves_owner_and_retries_verified_headless_marker() {
        let dir = std::env::temp_dir().join(format!("rc-restore-test-{}", iroh::SecretKey::generate().public()));
        std::fs::create_dir(&dir).unwrap();
        let p = PrivacyController::new(dir.join("device.key"), false, None);
        *p.inner.recovery.lock().unwrap() = Some(PendingRestore {
            owner: Some("owner".into()), target: Some("virtual-a".into()), lock_first: false, keep_extra: None,
        });
        assert!(p.is_active());
        assert_eq!(p.protected_display().as_deref(), Some("virtual-a"));
        assert!(p.prepare_primary("other", true).is_err());
        assert!(p.prepare_primary("owner", false).is_err());
        assert!(p.admit_with_topology("owner", "virtual-b", None, |_| Ok(()), |_| unreachable!()).is_err());
        assert!(p.prepare_primary("owner", true).is_err()); // missing marker is not a successful restore
        assert!(p.is_active());

        // Synthetic headless snapshot: no CCD call, driver, lock, input hooks or icon restore.
        let marker = RecoveryMarker { version: 1, had_physical: false, created_vdisp_id: None,
            paths_hex: String::new(), modes_hex: String::new(), icon_snap: None };
        std::fs::write(&p.inner.recovery_file, serde_json::to_vec(&marker).unwrap()).unwrap();
        assert!(!p.prepare_primary("owner", true).unwrap());
        assert!(!p.is_active());
        assert!(p.permits_detached_display());
        assert!(!p.inner.recovery_file.exists());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn choose_virtual_spec_clamps_physical_modes() {
        assert_eq!(choose_virtual_spec(2560, 1600, 120), (2560, 1600, 120));
        assert_eq!(choose_virtual_spec(1920, 1080, 60), (1920, 1080, 60));
        assert_eq!(choose_virtual_spec(0, 0, 60), (1920, 1080, 60));
        // Odd / ultra-high physical resolution clamped cleanly to SudoVDA bounds.
        assert_eq!(choose_virtual_spec(5120, 2880, 300), (3840, 2160, 240));
        // Portrait panel preserved cleanly.
        assert_eq!(choose_virtual_spec(1080, 1920, 60), (1080, 1920, 60));
        // Below minimum clamped cleanly.
        assert_eq!(choose_virtual_spec(800, 600, 30), (1280, 720, 60));
    }

    #[test]
    fn issue33_privacy_uses_only_explicit_specs() {
        let auto_spec = VdisplaySpec { width: 1920, height: 1080, hz: 60, dpi_percent: 100 };
        let saved_spec = VdisplaySpec { width: 2560, height: 1440, hz: 120, dpi_percent: 125 };
        let mut hello = VdisplayHello { auto_spec, saved_spec, ..Default::default() };
        for (mode, want) in [(0, None), (1, Some(auto_spec)), (2, Some(saved_spec)),
            (PRIVACY_CUSTOM_ONLY, Some(saved_spec)), (255, None)] {
            hello.auto_mode = mode;
            assert_eq!(preferred_spec(&hello), want);
        }
    }

    #[test]
    fn recovery_marker_structs_round_trip() {
        let mut p = DISPLAYCONFIG_PATH_INFO::default();
        p.flags = DISPLAYCONFIG_PATH_ACTIVE;
        p.sourceInfo.id = 3;
        p.targetInfo.id = 77;
        let mut m = DISPLAYCONFIG_MODE_INFO::default();
        m.infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
        m.id = 3;
        let marker = RecoveryMarker {
            version: 1,
            had_physical: true,
            created_vdisp_id: Some("uuid-1".into()),
            paths_hex: structs_to_hex(&[p]),
            modes_hex: structs_to_hex(&[m]),
            icon_snap: Some(vec![("Google Chrome.lnk".into(), 26, 180)]),
        };
        let json = serde_json::to_string(&marker).unwrap();
        let back: RecoveryMarker = serde_json::from_str(&json).unwrap();
        assert_eq!(back, marker);
        // Older recovery markers without `icon_snap` still deserialize cleanly.
        let legacy_json = format!(
            r#"{{"version":1,"had_physical":true,"created_vdisp_id":"uuid-1","paths_hex":"{}","modes_hex":"{}"}}"#,
            marker.paths_hex, marker.modes_hex
        );
        let legacy: RecoveryMarker = serde_json::from_str(&legacy_json).unwrap();
        assert_eq!(legacy.icon_snap, None);
        let paths: Vec<DISPLAYCONFIG_PATH_INFO> = structs_from_hex(&back.paths_hex).unwrap();
        let modes: Vec<DISPLAYCONFIG_MODE_INFO> = structs_from_hex(&back.modes_hex).unwrap();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].targetInfo.id, 77);
        assert_eq!(modes.len(), 1);
        assert_eq!(modes[0].id, 3);
    }

    #[test]
    fn waiting_disconnect_cannot_restore_across_owner_reconnect() {
        // No display, desktop or input API is called. Exercise the same transaction
        // guard used by the timer against a reconnect that holds the operation lock.
        let p = PrivacyController::new(PathBuf::from("stale-disconnect-test.key"), false, None);
        let owner = "stale-disconnect-test";
        *p.inner.state.lock().unwrap() = Some(ActivePrivacy {
            owner_peer_id: owner.into(), target_vdisp_id: "v1".into(), had_physical: true,
            popout_parent: None, handoff: None, created_vdisp_id: None,
            saved_paths: vec![], saved_modes: vec![], icon_snap: None, auto_guard_pause: None,
            input_blocker: None, lock_failed: false,
        });
        assert!(p.current_disconnect(0, owner).is_some());
        let held = p.inner.op_lock.lock().unwrap();
        let waiting = p.clone();
        let timer = thread::spawn(move || waiting.current_disconnect(0, owner).is_some());
        assert!(p.on_peer_connected(owner));
        drop(held);
        assert!(!timer.join().unwrap());
        assert!(p.current_disconnect(1, "different-peer").is_none());
    }

    #[test]
    fn grace_cancellation_matches_owner_only() {
        assert!(should_cancel_grace("peer-a", "peer-a"));
        assert!(!should_cancel_grace("peer-a", "peer-b"));
        assert!(!should_cancel_grace("", ""));
    }

    #[test]
    fn issue31_restore_requires_stability_after_vda_removal() {
        let mut samples = [true, true, true, false, false].into_iter();
        let mut attempts = 0;
        assert!(settle_saved_layout(|| Some(samples.next().unwrap_or(true)), || attempts += 1, || {}));
        assert_eq!(attempts, 1, "the initial briefly-correct layout was not accepted");
        let mut attempts = 0;
        assert!(!settle_saved_layout(|| Some(false), || attempts += 1, || {}));
        assert_eq!(attempts, 1, "no endless topology repairs");
        assert!(!settle_saved_layout(|| None, || panic!("query failure is not evidence of drift"), || {}));
    }

    #[test]
    fn issue45_missing_virtual_extra_does_not_hold_a_verified_original_layout() {
        assert_eq!(settle_display_restore(|| Some((true, false)),
            || panic!("do not rewrite the original layout for an optional screen"), || {}),
            Some(false));

        let mut samples = [Some((true, false)); 20];
        samples[14] = None;
        let mut samples = samples.into_iter();
        assert_eq!(settle_display_restore(|| samples.next().flatten(), || {}, || {}), None);

        let mut repairs = 0;
        assert_eq!(settle_display_restore(|| Some((false, true)), || repairs += 1, || {}), None);
        assert_eq!(repairs, 1);
    }

    #[test]
    fn issue31_restore_compares_original_target_and_geometry_not_count() {
        let mut p = DISPLAYCONFIG_PATH_INFO::default();
        p.targetInfo.id = 41;
        p.targetInfo.targetAvailable = true.into();
        p.sourceInfo.Anonymous.modeInfoIdx = 0;
        let mut m = DISPLAYCONFIG_MODE_INFO::default();
        m.infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
        m.Anonymous.sourceMode.width = 1920;
        m.Anonymous.sourceMode.height = 1080;
        let mut q = p; q.targetInfo.id = 42;
        assert!(!original_physical_visible(&[p], &[q], &[]));
        assert!(original_physical_visible(&[p], &[p], &[]));
        assert!(!same_saved_layout(&[p], &[m], &[q], &[m]));
        assert!(same_saved_layout(&[p, q], &[m], &[q, p], &[m]));
        let mut shifted = m; shifted.Anonymous.sourceMode.position = POINTL { x: 1920, y: 0 };
        assert!(!same_saved_layout(&[p], &[m], &[p], &[shifted]));
        p.targetInfo.refreshRate.Numerator = 60; p.targetInfo.refreshRate.Denominator = 1;
        q = p; q.targetInfo.refreshRate.Numerator = 30;
        assert!(!same_saved_layout(&[p], &[m], &[q], &[m]));
        q.targetInfo.refreshRate.Numerator = 60000; q.targetInfo.refreshRate.Denominator = 1001;
        assert!(same_saved_layout(&[p], &[m], &[q], &[m]));
    }

    #[test]
    fn issue43_visible_recovery_does_not_write_on_reconnect_and_rolls_back_a_failed_apply() {
        use std::cell::Cell;
        for (already_matches, temp, may_restore) in [(true, false, true), (false, false, false), (false, true, false)] {
            let result = recover_visible_layout(already_matches, temp, may_restore,
                |_| panic!("a verified layout or stale reconnect must not write display settings"),
                |_| Some(already_matches), || {});
            assert_eq!(result.is_ok(), already_matches);
        }

        let writes = Cell::new(0);
        assert!(recover_visible_layout(true, true, false, |rollback| {
            assert!(!rollback);
            writes.set(writes.get() + 1);
            Ok(())
        }, |_| Some(true), || {}).is_ok());
        assert_eq!(writes.replace(0), 1, "only retire the matching privacy temporary output");

        assert!(recover_visible_layout(false, false, true,
            |rollback| {
                assert_eq!(rollback, writes.get() == 1);
                writes.set(writes.get() + 1);
                Ok(())
            },
            |rollback| Some(rollback && writes.get() == 2), || {}).is_err());
        assert_eq!(writes.get(), 2, "one strict restore, then restore the pre-attempt mode");

        // Startup recovery with an orphaned temp display and woken/partial physical monitors.
        writes.set(0);
        assert!(recover_visible_layout(false, true, true, |rollback| {
            assert!(!rollback);
            writes.set(writes.get() + 1);
            Ok(())
        }, |_| Some(true), || {}).is_ok());
        assert_eq!(writes.get(), 1);
    }

    #[test]
    fn issue43_rollback_allows_requested_wake_but_not_hotplug() {
        let a = ActiveTargetKey { luid_low: 1, luid_high: 0, target_id: 1 };
        let b = ActiveTargetKey { target_id: 2, ..a };
        let c = ActiveTargetKey { luid_low: 2, ..b };
        assert!(!rollback_covers_targets(&[a, b], &[a], &[]));
        assert!(rollback_covers_targets(&[a, b], &[a], &[a, b]));
        assert!(!rollback_covers_targets(&[a, b, c], &[a], &[a, b]));
    }

    #[test]
    fn issue43_compares_the_active_signal_not_just_desktop_size_and_path_refresh() {
        let mut path = DISPLAYCONFIG_PATH_INFO::default();
        path.targetInfo.id = 41;
        path.sourceInfo.Anonymous.modeInfoIdx = 0;
        path.targetInfo.Anonymous.modeInfoIdx = 1;
        path.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL { Numerator: 60, Denominator: 1 };
        let mut source = DISPLAYCONFIG_MODE_INFO { infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, ..Default::default() };
        source.Anonymous.sourceMode.width = 1920;
        source.Anonymous.sourceMode.height = 1080;
        let mut target = DISPLAYCONFIG_MODE_INFO { infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, id: 41, ..Default::default() };
        target.Anonymous.targetMode.targetVideoSignalInfo.activeSize.cx = 1920;
        target.Anonymous.targetMode.targetVideoSignalInfo.activeSize.cy = 1080;
        target.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq = path.targetInfo.refreshRate;
        let saved = [source, target];
        assert!(same_saved_layout(&[path], &saved, &[path], &saved));
        target.Anonymous.targetMode.targetVideoSignalInfo.activeSize.cx = 3840;
        target.Anonymous.targetMode.targetVideoSignalInfo.activeSize.cy = 2160;
        assert!(!same_saved_layout(&[path], &saved, &[path], &[source, target]));
        target.Anonymous.targetMode.targetVideoSignalInfo.activeSize = target_signal(&path, &saved).unwrap().activeSize;
        target.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq.Numerator = 30;
        assert!(!same_saved_layout(&[path], &saved, &[path], &[source, target]));
    }

    #[test]
    fn unlock_restore_runs_whenever_winlogon_restore_failed() {
        assert!(should_spawn_unlock_restore(false, true, true));
        assert!(!should_spawn_unlock_restore(true, true, true));
        assert!(!should_spawn_unlock_restore(false, false, true));
        assert!(!should_spawn_unlock_restore(false, true, false));
    }

    #[test]
    fn select_active_virtual_display_skips_ghosts_and_ignores_recycled_names() {
        use crate::vdisplay::DisplaySource;
        let virt_luid = LUID { LowPart: 100, HighPart: 0 };
        let phys_luid = LUID { LowPart: 200, HighPart: 0 };
        let make = |slot: u8, id: &str, dev: &str, target_id: u32| VirtualDisplayInfo {
            slot,
            id: id.into(),
            guid: windows::core::GUID::from_u128(slot as u128),
            device_name: dev.into(),
            adapter_luid: virt_luid,
            target_id,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        };
        let v1 = make(1, "slot-1", r"\\.\DISPLAY1", 261);
        let v2 = make(2, "slot-2", r"\\.\DISPLAY2", 262);
        let vdisps = [v1.clone(), v2.clone()];

        // 1. Only physical targets active (even if a physical display shares a GDI name) -> None.
        let phys_only = [
            ActiveTargetKey { luid_low: phys_luid.LowPart, luid_high: 0, target_id: 10 },
            ActiveTargetKey { luid_low: phys_luid.LowPart, luid_high: 0, target_id: 11 },
        ];
        assert!(select_active_virtual_display(&vdisps, &phys_only, |_| true).is_none());

        // 2. Slot 1 inactive ghost + slot 2 active -> selects slot 2.
        let slot2_active = [
            ActiveTargetKey { luid_low: phys_luid.LowPart, luid_high: 0, target_id: 10 },
            ActiveTargetKey { luid_low: virt_luid.LowPart, luid_high: 0, target_id: 262 },
        ];
        let picked = select_active_virtual_display(&vdisps, &slot2_active, |_| true).expect("slot 2 active");
        assert_eq!(picked.id, "slot-2");

        // 3. `path_is_virtual` strictly checks `(adapter_luid, target_id)`, never physical paths.
        let mut phys_path = DISPLAYCONFIG_PATH_INFO::default();
        phys_path.targetInfo.adapterId = phys_luid;
        phys_path.targetInfo.id = 10;
        assert!(!path_is_virtual(&phys_path, &vdisps));

        let mut virt_path = DISPLAYCONFIG_PATH_INFO::default();
        virt_path.targetInfo.adapterId = virt_luid;
        virt_path.targetInfo.id = 262;
        assert!(path_is_virtual(&virt_path, &vdisps));
        assert!(confirmed_private_path(&[phys_path, virt_path], &vdisps, "slot-2").is_err(),
            "a shared GDI source can drive a physical clone; inspect its CCD target");
        assert!(confirmed_private_path(&[virt_path], &vdisps, "slot-1").is_err());
        assert!(confirmed_private_path(&[virt_path], &vdisps, "slot-2").is_ok());
        let mut first = virt_path;
        first.targetInfo.id = 261;
        first.sourceInfo.id = 1;
        virt_path.sourceInfo.id = 2;
        first.sourceInfo.Anonymous.modeInfoIdx = 0;
        virt_path.sourceInfo.Anonymous.modeInfoIdx = 1;
        let paths = [first, virt_path];
        let mut modes = [DISPLAYCONFIG_MODE_INFO::default(); 2];
        for (i, m) in modes.iter_mut().enumerate() {
            m.infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
            m.id = paths[i].sourceInfo.id;
            m.adapterId = paths[i].sourceInfo.adapterId;
            m.Anonymous.sourceMode = windows::Win32::Devices::Display::DISPLAYCONFIG_SOURCE_MODE {
                width: 1920, height: 1080, position: POINTL { x: (i * 1920) as i32, y: 0 },
                ..Default::default()
            };
        }
        assert!(distinct_desktops(&paths, &modes));
        let mut overlapping = unsafe { modes[1].Anonymous.sourceMode };
        overlapping.position.x = 0;
        modes[1].Anonymous.sourceMode = overlapping;
        assert!(!distinct_desktops(&paths, &modes));
        assert!(!distinct_desktops(&paths, &[]));
        let second = confirmed_private_path(&paths, &vdisps, "slot-2").unwrap();
        assert_eq!(second.targetInfo.id, 262);
        // The current topology, not whether panels were previously suspended,
        // must prove the original privacy output and the requested sibling together.
        assert!(private_sibling_path(&paths, &vdisps, "slot-1", "slot-2", "owner").is_ok());
        assert!(private_sibling_path(&paths, &vdisps, "slot-1", "slot-1", "owner").is_err());
        assert!(private_sibling_path(&[virt_path], &vdisps, "slot-1", "slot-2", "owner").is_err());
        assert!(private_sibling_path(&[phys_path, first, virt_path], &vdisps, "slot-1", "slot-2", "owner").is_err());
        let mut other = vdisps.clone();
        other[1].source = DisplaySource::Remote { peer_id: "other".into(), peer_name: "Other".into() };
        assert!(private_sibling_path(&paths, &other, "slot-1", "slot-2", "owner").is_err());
        assert!(independent_source(&paths, second));
        first.sourceInfo.id = 2;
        assert!(!independent_source(&[first, virt_path], &virt_path));
        assert!(private_sibling_path(&[first, virt_path], &vdisps, "slot-1", "slot-2", "owner").is_err());
        assert!(privacy_path_index(&[virt_path], &v1).is_err(), "never promote another virtual target");
        assert_eq!(privacy_path_index(&[phys_path, virt_path], &v2).unwrap(), 1);
        assert!(select_active_virtual_display(&vdisps, &slot2_active, |v| v.id == "slot-1").is_none());
    }

    #[test]
    fn background_vdisplay_reconcile_blocked_during_privacy_transition() {
        let p = PrivacyController::new(PathBuf::from("reconcile-guard-test.key"), false, None);
        assert!(p.allows_background_vdisplay_reconcile());
        let op = p.inner.op_lock.lock().unwrap();
        assert!(!p.allows_background_vdisplay_reconcile());
        drop(op);
        assert!(p.allows_background_vdisplay_reconcile());
    }

    #[test]
    fn headless_placeholder_detection_is_fail_closed() {
        let cases = [
            // (target_available, status_flags, expected_placeholder)
            (true, 0x0000_0000u32, false),
            (false, 0x0000_0000, true),
            (true, 0x0000_0004, true),  // FORCED_AVAILABILITY_BOOT
            (true, 0x0000_0008, true),  // FORCED_AVAILABILITY_PATH
            (true, 0x0000_0010, true),  // FORCED_AVAILABILITY_SYSTEM
            (true, 0x0000_0020, false), // unrelated flag stays fail-closed
        ];
        for (avail, flags, expected) in cases {
            let mut p = DISPLAYCONFIG_PATH_INFO::default();
            p.targetInfo.targetAvailable = avail.into();
            p.targetInfo.statusFlags = flags;
            assert_eq!(
                is_headless_placeholder_path(&p),
                expected,
                "avail={avail}, flags={flags:#x}"
            );
        }
    }

    #[test]
    fn same_saved_layout_allows_extra_managed_virtual_but_rejects_extra_physical() {
        let make_mode = |adapter: LUID, source_id: u32, x: i32, w: u32, h: u32| {
            let mut m = DISPLAYCONFIG_MODE_INFO::default();
            m.infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
            m.id = source_id;
            m.adapterId = adapter;
            m.Anonymous.sourceMode = windows::Win32::Devices::Display::DISPLAYCONFIG_SOURCE_MODE {
                width: w,
                height: h,
                position: POINTL { x, y: 0 },
                ..Default::default()
            };
            m
        };
        let make_path = |adapter: LUID, source_id: u32, target_id: u32, mode_idx: u32| {
            let mut p = DISPLAYCONFIG_PATH_INFO::default();
            p.sourceInfo.adapterId = adapter;
            p.sourceInfo.id = source_id;
            p.sourceInfo.Anonymous.modeInfoIdx = mode_idx;
            p.targetInfo.adapterId = adapter;
            p.targetInfo.id = target_id;
            p.targetInfo.targetAvailable = true.into();
            p
        };

        let gpu = LUID { LowPart: 1, HighPart: 0 };
        let vda = LUID { LowPart: 2, HighPart: 0 };
        let saved_paths = [make_path(gpu, 0, 10, 0)];
        let saved_modes = [make_mode(gpu, 0, 0, 1920, 1080)];

        let v_extra = VirtualDisplayInfo {
            slot: 2,
            id: "v-extra".into(),
            guid: windows::core::GUID::zeroed(),
            device_name: r"\\.\DISPLAY5".into(),
            adapter_luid: vda,
            target_id: 262,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
            kind: DisplayKind::Temporary,
            source: crate::vdisplay::DisplaySource::Remote { peer_id: "owner".into(), peer_name: "Owner".into() },
            peer_slot: 0,
            expires_at: None,
        };

        // 1. Original physical restored + extra managed virtual display -> allowed
        let live_with_vextra = [make_path(gpu, 0, 10, 0), make_path(vda, 1, 262, 1)];
        let live_modes = [make_mode(gpu, 0, 0, 1920, 1080), make_mode(vda, 1, 1920, 1920, 1080)];
        assert!(same_saved_layout_with_managed(
            &saved_paths, &saved_modes, &live_with_vextra, &live_modes, &[v_extra.clone()]
        ));

        // Restoring the entry snapshot alone loses v-extra; bringing it back as
        // a mirror is not a restoration of its previously independent desktop.
        assert!(!extra_is_restored(&v_extra, true, &saved_paths, &saved_modes));
        assert!(extra_is_restored(&v_extra, true, &live_with_vextra, &live_modes));
        let mirrored = [make_mode(gpu, 0, 0, 1920, 1080), make_mode(vda, 1, 0, 1920, 1080)];
        assert!(!extra_is_restored(&v_extra, true, &live_with_vextra, &mirrored));
        assert!(extra_is_restored(&v_extra, false, &live_with_vextra, &mirrored));

        // 2. Same extra path if NOT managed -> rejected
        assert!(!same_saved_layout_with_managed(
            &saved_paths, &saved_modes, &live_with_vextra, &live_modes, &[]
        ));

        // 3. Original physical geometry drifted -> rejected even if extra is managed
        let drifted_modes = [make_mode(gpu, 0, 100, 1920, 1080), make_mode(vda, 1, 2020, 1920, 1080)];
        assert!(!same_saved_layout_with_managed(
            &saved_paths, &saved_modes, &live_with_vextra, &drifted_modes, &[v_extra.clone()]
        ));

        // 4. Legacy snapshot containing a pre-existing managed virtual display still
        // verifies when that virtual display is closed or resized/moved.
        assert!(same_saved_layout_with_managed(
            &live_with_vextra, &live_modes, &saved_paths, &saved_modes, &[v_extra.clone()]
        ));
        let resized_vextra_modes = [make_mode(gpu, 0, 0, 1920, 1080), make_mode(vda, 1, 1920, 2560, 1440)];
        assert!(same_saved_layout_with_managed(
            &live_with_vextra, &live_modes, &live_with_vextra, &resized_vextra_modes, &[v_extra.clone()]
        ));

        // 5. physical_recovery_snapshot strips pre-existing virtual displays and
        // re-anchors physical outputs to (0, 0) when a virtual display was primary.
        let (stripped_paths, stripped_modes) = physical_recovery_snapshot(
            &live_with_vextra, &live_modes, &[v_extra.clone()]
        );
        assert_eq!(stripped_paths.len(), 1);
        assert_eq!(source_rect(&stripped_paths[0], &stripped_modes), Some((0, 0, 1920, 1080)));

        let vprimary_paths = [make_path(vda, 0, 262, 0), make_path(gpu, 1, 10, 1)];
        let vprimary_modes = [make_mode(vda, 0, 0, 1920, 1080), make_mode(gpu, 1, 1920, 2560, 1440)];
        let (reanchored_paths, reanchored_modes) = physical_recovery_snapshot(
            &vprimary_paths, &vprimary_modes, &[v_extra.clone()]
        );
        assert_eq!(reanchored_paths.len(), 1);
        assert_eq!(source_rect(&reanchored_paths[0], &reanchored_modes), Some((0, 0, 2560, 1440)));

        // When Windows restores [V@(0,0), P@(1920,0)], re-anchored saved P@(0,0) still matches.
        assert!(same_saved_layout_with_managed(
            &reanchored_paths, &reanchored_modes, &vprimary_paths, &vprimary_modes, &[v_extra.clone()]
        ));

        // Legacy snapshot with an indirect virtual display no longer in `managed` still strips cleanly.
        let mut stale_v = make_path(LUID { LowPart: 999, HighPart: 0 }, 0, 500, 0);
        stale_v.targetInfo.outputTechnology = DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL;
        let legacy_paths = [stale_v, make_path(gpu, 1, 10, 1)];
        let (legacy_clean, legacy_modes) = physical_recovery_snapshot(&legacy_paths, &vprimary_modes, &[]);
        assert_eq!(legacy_clean.len(), 1);
        assert_eq!(source_rect(&legacy_clean[0], &legacy_modes), Some((0, 0, 2560, 1440)));

        // Virtual display sitting between two physical monitors compacts the gap on strip.
        let sand_paths = [make_path(gpu, 0, 10, 0), make_path(vda, 1, 262, 1), make_path(gpu, 2, 11, 2)];
        let sand_modes = [
            make_mode(gpu, 0, 0, 1920, 1080),
            make_mode(vda, 1, 1920, 1920, 1080),
            make_mode(gpu, 2, 3840, 1920, 1080),
        ];
        let (compact_paths, compact_modes) = physical_recovery_snapshot(&sand_paths, &sand_modes, &[v_extra]);
        assert_eq!(compact_paths.len(), 2);
        assert_eq!(source_rect(&compact_paths[0], &compact_modes), Some((0, 0, 1920, 1080)));
        assert_eq!(source_rect(&compact_paths[1], &compact_modes), Some((1920, 0, 1920, 1080)));
    }

    #[test]
    fn issue38_pick_privacy_virtual_display_reuses_existing_even_when_preferred_mismatches() {
        use crate::vdisplay::DisplaySource;
        let virt_luid = LUID { LowPart: 100, HighPart: 0 };
        let make = |slot: u8, id: &str, target_id: u32, width: u16, height: u16, source: DisplaySource| VirtualDisplayInfo {
            slot,
            id: id.into(),
            guid: windows::core::GUID::from_u128(slot as u128),
            device_name: format!(r"\\.\DISPLAY{slot}"),
            adapter_luid: virt_luid,
            target_id,
            width,
            height,
            hz: 60,
            dpi_percent: 100,
            kind: DisplayKind::Persistent,
            source,
            peer_slot: 0,
            expires_at: None,
        };
        let v1 = make(1, "slot-1", 261, 1920, 1080, DisplaySource::Local);
        let v2 = make(2, "slot-2", 262, 2560, 1600, DisplaySource::Local);
        let other = make(
            3,
            "slot-3",
            263,
            2560,
            1600,
            DisplaySource::Remote { peer_id: "other-peer".into(), peer_name: "Other".into() },
        );
        let active = [
            ActiveTargetKey { luid_low: virt_luid.LowPart, luid_high: 0, target_id: 261 },
            ActiveTargetKey { luid_low: virt_luid.LowPart, luid_high: 0, target_id: 262 },
            ActiveTargetKey { luid_low: virt_luid.LowPart, luid_high: 0, target_id: 263 },
        ];

        // 1. Two local virtual displays, neither matches preferred -> still reuses first local virtual display.
        let vdisps = [v1.clone(), v2.clone()];
        let picked = pick_privacy_virtual_display(&vdisps, &active, "owner", |_| false)
            .expect("should reuse existing virtual display instead of creating a 3rd one");
        assert_eq!(picked.id, "slot-1");

        // 2. Second virtual display matches preferred -> prefers the matching one.
        let picked = pick_privacy_virtual_display(&vdisps, &active, "owner", |v| v.width == 2560)
            .expect("should prefer matching virtual display");
        assert_eq!(picked.id, "slot-2");

        // 3. Another peer's Remote virtual display is never hijacked even if it matches preferred.
        let other_only = [other];
        assert!(pick_privacy_virtual_display(&other_only, &active, "owner", |_| true).is_none());
    }

    #[test]
    fn mutation_requires_observed_isolation_not_a_successful_driver_call() {
        assert!(confirm_or_suppress(false, || Ok(true), || panic!("already private")).is_ok());
        assert!(confirm_or_suppress(false, || Ok(false), || panic!("no restorable layout")).is_err());
        assert!(confirm_or_suppress(true, || Err(anyhow!("CCD unavailable")), || panic!("unknown layout")).is_err());
        assert!(confirm_or_suppress(true, || Ok(false), || Err(anyhow!("driver rejected"))).is_err());
        assert!(confirm_or_suppress(true, || Ok(false), || Ok(())).is_err());
        let mut observations = [false, true].into_iter();
        assert!(confirm_or_suppress(true, || Ok(observations.next().unwrap()), || Ok(())).is_ok());
    }

    #[test]
    fn needs_privacy_reapply_after_sibling_close_detects_woken_physical() {
        let phys_luid = LUID { LowPart: 10, HighPart: 0 };
        let virt_luid = LUID { LowPart: 99, HighPart: 0 };
        let mk_path = |adapter: LUID, target_id: u32| {
            let mut p = DISPLAYCONFIG_PATH_INFO::default();
            p.targetInfo.adapterId = adapter;
            p.targetInfo.id = target_id;
            p.targetInfo.targetAvailable = true.into();
            p
        };
        let v1 = VirtualDisplayInfo {
            slot: 1,
            id: "v1".into(),
            guid: windows::core::GUID::from_u128(1),
            device_name: r"\\.\DISPLAY1".into(),
            adapter_luid: virt_luid,
            target_id: 261,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
            kind: DisplayKind::Temporary,
            source: crate::vdisplay::DisplaySource::Remote {
                peer_id: "owner".into(),
                peer_name: "Owner".into(),
            },
            peer_slot: 0,
            expires_at: None,
        };
        let p_phys = mk_path(phys_luid, 300);
        let p_v1 = mk_path(virt_luid, 261);

        // Privacy active + woken physical path -> must re-apply suppression.
        assert!(needs_privacy_reapply_after_sibling_close(true, &[p_phys, p_v1], &[v1.clone()]));
        // Privacy active + only virtual path active -> no re-apply needed.
        assert!(!needs_privacy_reapply_after_sibling_close(true, &[p_v1], &[v1.clone()]));
        // Privacy off + physical path active -> no re-apply needed.
        assert!(!needs_privacy_reapply_after_sibling_close(false, &[p_phys, p_v1], &[v1]));
    }

    #[test]
    fn evaluate_create_display_policy_guards_recovery_auto_and_persistence() {
        assert!(evaluate_create_display_policy(true, false, false, false, DisplayKind::Temporary).is_err());
        assert!(evaluate_create_display_policy(false, true, true, false, DisplayKind::Auto).is_err());
        assert!(evaluate_create_display_policy(false, false, false, true, DisplayKind::Auto).is_err());

        let temp_in_privacy = evaluate_create_display_policy(false, true, true, false, DisplayKind::Temporary).unwrap();
        assert!(!temp_in_privacy.persist_topology);

        let temp_normal = evaluate_create_display_policy(false, false, false, true, DisplayKind::Temporary).unwrap();
        assert!(temp_normal.persist_topology);
    }
}
