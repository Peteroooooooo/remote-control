// Timing and scoring constants of the path simulator (DESIGN.md 4.4, facts N9-N16, R13).
//
// Every product value cites the upstream file it comes from (tag v0.5.7; re-checked against
// v0.5.6 on 2026-12-01: only the select.rs additions below are new). Values marked
// "site model" are choices of this simulator, not product numbers, and copy must never
// quote them as facts.

// --- crates/rc-proto/src/select.rs ---------------------------------------------------

/** Each 1 % of packets lost counts as 10 % more round trip. select.rs `LOSS_WEIGHT`. */
export const LOSS_WEIGHT = 10;
/** Loss is measured over this much recent time. select.rs `WINDOW` (4 s). */
export const WINDOW_MS = 4000;
/** Fewer packets than this in the window say nothing about fresh loss. select.rs `WINDOW_SAMPLE`. */
export const WINDOW_SAMPLE = 20;
/**
 * With fewer than `WINDOW_SAMPLE` packets in the window, the last measured loss is kept and
 * halves every this many seconds. select.rs `LOSS_DECAY_HALF_LIFE_SECS` (15 s, new in v0.5.7).
 */
export const LOSS_DECAY_HALF_LIFE_S = 15;
/** A decayed loss below this counts as 0. select.rs `LOSS_FLOOR` (new in v0.5.7). */
export const LOSS_FLOOR = 0.001;
/** With sparse packets, at least this many sent with some lost still count. select.rs `Track::record` (`d_sent >= 4`). */
export const SPARSE_MIN_SENT = 4;
/** A session path that received nothing for this long is stale. select.rs `STALE_AFTER_SESSION`. */
export const STALE_AFTER_SESSION_MS = 1500;
/** The same outside sessions (not used by the lab: every lab path belongs to a session). select.rs `STALE_AFTER`. */
export const STALE_AFTER_MS = 8000;
/** Clearly better: lower by this share of the other score... select.rs `SWITCH_SHARE`. */
export const SWITCH_SHARE = 0.1;
/** ...and by at least this much (seconds). select.rs `SWITCH_MIN` (5 ms). */
export const SWITCH_MIN_S = 0.005;
/**
 * Leaving a direct path that carries the data for a relay takes more: lower by this share...
 * select.rs `DIRECT_TO_RELAY_SHARE` (new in v0.5.7).
 */
export const DIRECT_TO_RELAY_SHARE = 0.35;
/** ...and by at least this much (seconds). select.rs `DIRECT_TO_RELAY_MIN` (30 ms, new in v0.5.7). */
export const DIRECT_TO_RELAY_MIN_S = 0.03;
/** The primary relay counts as failed with this much window loss. select.rs `PRIMARY_BAD_LOSS`. */
export const PRIMARY_BAD_LOSS = 0.2;
/** The primary takes the data back after working this long again. select.rs `PRIMARY_BACK_AFTER`. */
export const PRIMARY_BACK_AFTER_MS = 30_000;
/** Path history and "primary seen" entries are dropped after this long. select.rs `FORGET_AFTER`. */
export const FORGET_AFTER_MS = 60_000;

// --- vendor/iroh (PATCHES.md; values in src/socket/remote_map/remote_state.rs) --------------

/** Every path of a session is pinged this often. PATCHES.md, remote_state.rs `PATH_PING_INTERVAL`. */
export const PATH_PING_INTERVAL_MS = 500;
/** A session path that heard nothing this long is closed while another path hears. PATCHES.md, remote_state.rs `DEAD_PATH_AFTER`. */
export const DEAD_PATH_AFTER_MS = 2000;
/** Idle timeout of direct (IP) session paths. PATCHES.md, remote_state.rs `DIRECT_PATH_MAX_IDLE_TIMEOUT`. */
export const DIRECT_PATH_IDLE_MS = 2000;
/** The selector is asked again this often during a session. PATCHES.md, remote_state.rs `RESELECT_INTERVAL`. */
export const RESELECT_INTERVAL_MS = 1000;
/** Every this many reselects, lost relay paths are reopened (10 s). PATCHES.md, remote_state.rs `RELAY_REOPEN_TICKS`. */
export const RELAY_REOPEN_TICKS = 10;
/** Hole punching is not retried more often than this. PATCHES.md, remote_state.rs `HOLEPUNCH_ATTEMPTS_INTERVAL`. */
export const HOLEPUNCH_RETRY_MS = 5000;

// --- vendor/iroh (PATCHES.md; values in src/socket/transports/relay/actor.rs `UdpFastPath`) --

/** READY cadence on an active relay UDP fast path. PATCHES.md, actor.rs `KEEPALIVE`. */
export const UDP_READY_EVERY_MS = 1000;
/** No UDP reply for this long: data moves to TCP. PATCHES.md, actor.rs `DEAD_AFTER`. */
export const UDP_DEAD_AFTER_MS = 2500;
/** First gap between UDP re-probes while on TCP. PATCHES.md, actor.rs `PROBE_MIN`. */
export const UDP_REPROBE_MIN_MS = 100;
/** The re-probe gap doubles up to this. PATCHES.md, actor.rs `PROBE_MAX`. */
export const UDP_REPROBE_MAX_MS = 5000;

// --- apps/remote-control/src/host.rs ------------------------------------------------------

/** Longest public-relay-only pause before the session ends. host.rs `PAUSE_LIMIT`. */
export const PAUSE_LIMIT_MS = 10_000;
/** `watch_path` checks the selected path this often. host.rs `watch_path` interval (100 ms). */
export const PAUSE_CHECK_MS = 100;

// --- site model ----------------------------------------------------------------------------

/** Fixed simulation step. Site model. */
export const SIM_STEP_MS = 10;
/** Packets per second on the carrying path. Site model, not a product number. */
export const VIDEO_PPS = 600;
/**
 * The session is simulated this long before t = 0, so the loss window is full and the
 * reselect / reopen / hole-punch timers have a history when the visitor starts. Site model.
 */
export const WARMUP_MS = 5000;
