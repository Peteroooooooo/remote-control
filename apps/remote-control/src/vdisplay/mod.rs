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

mod config;
mod driver;
mod manager;
mod reconcile;
mod topology;
#[cfg(test)]
mod tests;

pub use config::{
    DEFAULT_HEIGHT, DEFAULT_HZ, DEFAULT_WIDTH, DisplayKind, DisplaySource, DriverState,
    MAX_HZ, MAX_LONG_SIDE, MAX_SHORT_SIDE, MAX_VIRTUAL_DISPLAYS, MIN_HZ, MIN_LONG_SIDE,
    MIN_SHORT_SIDE, PersistentConfig, SavedPersistentDisplay, VirtualDisplayInfo, config_path,
    validate_spec,
};
pub use manager::VirtualDisplayManager;
pub use reconcile::RestoreOutcome;

#[cfg(test)]
pub(crate) use topology::{
    DisplayModeInfo, TargetKey, build_restore_dropped_paths, find_dropped_before_targets,
    plan_display_layout, turn_off_woken_flags,
};
pub(crate) use topology::{
    ActivePath, activate_inactive_target, active_mode_matches, list_active_paths, list_active_paths_result,
};
