//! The path a connection's data takes, shared by the Windows app and Android.
//!
//! iroh asks [`Prefer`] when a path opens or closes, when a connection starts,
//! and every second while connections exist (`vendor/iroh` patch). Paths are
//! scored by round trip with the loss of the last few seconds counted in;
//! direct paths win when about as good; public relays never carry data while
//! anything else is open. A primary relay ([`set_primary`]), if set, carries
//! the data whenever a relay does, while it works; when it fails the best
//! other relay takes over, and the primary comes back after working again for
//! [`PRIMARY_BACK_AFTER`].

use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, RwLock},
    time::{Duration, Instant},
};

use iroh::{
    EndpointId,
    RelayUrl,
    endpoint::transports::{Addr, PathSelection, PathSelectionContext, PathSelector},
};

/// Each 1 % of packets lost on a path counts as 10 % more round trip.
const LOSS_WEIGHT: f64 = 10.0;
/// Loss is measured over this much recent time.
const WINDOW: Duration = Duration::from_secs(4);
/// Fewer packets than this in the window say nothing about fresh loss yet.
const WINDOW_SAMPLE: u64 = 20;
/// Half-life for decaying a path's last measured loss once traffic moves away
/// and only sparse keepalive pings remain (`d_sent < WINDOW_SAMPLE`). Prevents
/// 5-second ping-pong oscillation back onto a lossy path.
const LOSS_DECAY_HALF_LIFE_SECS: f64 = 15.0;
const LOSS_FLOOR: f64 = 0.001;
/// A path that received nothing for this long is dead in all likelihood (each
/// path is pinged every few seconds): it is only taken when nothing else is open.
const STALE_AFTER: Duration = Duration::from_secs(8);
/// The same for the paths of a session: both ends ping each of its paths
/// (relay ones too) every 500 ms (`vendor/iroh` patch), so a relay that went
/// dark is left within about 2.5 s, before the viewer gives the host up.
const STALE_AFTER_SESSION: Duration = Duration::from_millis(1500);
/// A path counts as clearly better only with a score lower by this share of
/// the other's, and by at least `SWITCH_MIN`, so the choice does not flap.
const SWITCH_SHARE: f64 = 0.10;
const SWITCH_MIN: Duration = Duration::from_millis(5);
/// Leaving a direct path that carries the data for a relay takes more: the
/// loaded path's round trip includes our own video queue, an idle relay's
/// does not. A LAN relay at 2 ms took a Wi-Fi direct path at 10-22 ms, and
/// each switch restarted the rate from 8 Mbps (ROG, 2026-12-01).
const DIRECT_TO_RELAY_SHARE: f64 = 0.35;
const DIRECT_TO_RELAY_MIN: Duration = Duration::from_millis(30);
/// The primary relay counts as failed with this much loss in the window.
const PRIMARY_BAD_LOSS: f64 = 0.2;
/// The primary relay takes the data back after working this long again.
pub const PRIMARY_BACK_AFTER: Duration = Duration::from_secs(30);
/// History of a path not seen for this long is dropped.
const FORGET_AFTER: Duration = Duration::from_secs(60);

static PRIMARY: RwLock<Vec<RelayUrl>> = RwLock::new(Vec::new());

/// The primary relay (its addresses), or empty for none: then every
/// connection takes the best relay.
pub fn set_primary(relay: Vec<RelayUrl>) {
    *PRIMARY.write().unwrap_or_else(|e| e.into_inner()) = relay;
}

pub fn primary() -> Vec<RelayUrl> {
    PRIMARY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether two relay URLs name the same relay (host and port; the
/// certificate pin in the query aside).
pub fn same_relay(a: &RelayUrl, b: &RelayUrl) -> bool {
    a.host_str().map(|h| h.trim_end_matches('.')) == b.host_str().map(|h| h.trim_end_matches('.'))
        && a.port_or_known_default() == b.port_or_known_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Direct,
    OwnRelay,
    PublicRelay,
}

/// One open path as the choice sees it.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub way: Way,
    /// Round trip with loss counted in, in seconds: lower is better.
    pub score: f64,
    pub current: bool,
    /// Received nothing for `STALE_AFTER` (`STALE_AFTER_SESSION` in a session).
    pub stale: bool,
    /// Through the primary relay.
    pub primary: bool,
    /// Not stale and loss below `PRIMARY_BAD_LOSS`.
    pub healthy: bool,
    /// For the primary: no failure of it seen for `PRIMARY_BACK_AFTER`.
    pub settled: bool,
}

impl Candidate {
    pub fn new(way: Way, score: f64, current: bool) -> Self {
        Candidate { way, score, current, stale: false, primary: false, healthy: true, settled: true }
    }
}

/// Whether `a` is clearly better than `b`.
fn clearly_better(a: f64, b: f64) -> bool {
    a + (b * SWITCH_SHARE).max(SWITCH_MIN.as_secs_f64()) < b
}

/// Whether relay score `a` is good enough to leave the current direct path `b`.
fn relay_beats_direct(a: f64, b: f64) -> bool {
    a + (b * DIRECT_TO_RELAY_SHARE).max(DIRECT_TO_RELAY_MIN.as_secs_f64()) < b
}

/// The path to carry the data: see the module docs.
pub fn choose(c: &[Candidate]) -> Option<usize> {
    let pick_from = |keep: &dyn Fn(&Candidate) -> bool| -> Vec<usize> { (0..c.len()).filter(|&i| keep(&c[i])).collect() };
    // Live, not public, and not a primary that failed (or did so lately and
    // carries nothing now); else less picky.
    let mut pool = pick_from(&|x| {
        x.way != Way::PublicRelay && !x.stale && !(x.primary && (!x.healthy || (!x.settled && !x.current)))
    });
    if pool.is_empty() {
        pool = pick_from(&|x| x.way != Way::PublicRelay && !x.stale);
    }
    if pool.is_empty() {
        pool = pick_from(&|x| x.way != Way::PublicRelay);
    }
    if pool.is_empty() {
        pool = (0..c.len()).collect();
    }
    let lowest = |ix: &mut dyn Iterator<Item = usize>| ix.min_by(|&a, &b| c[a].score.total_cmp(&c[b].score));
    let mut pick = lowest(&mut pool.iter().copied())?;
    if c[pick].way != Way::Direct
        && let Some(d) = lowest(&mut pool.iter().copied().filter(|&i| c[i].way == Way::Direct))
        && !clearly_better(c[pick].score, c[d].score)
    {
        pick = d;
    }
    if let Some(cur) = pool.iter().copied().find(|&i| c[i].current) {
        let to_direct = c[pick].way == Way::Direct && c[cur].way != Way::Direct && !clearly_better(c[cur].score, c[pick].score);
        let better = if c[cur].way == Way::Direct && c[pick].way != Way::Direct {
            relay_beats_direct(c[pick].score, c[cur].score)
        } else {
            clearly_better(c[pick].score, c[cur].score)
        };
        if !better && !to_direct {
            pick = cur;
        }
    }
    // A relay carries the data: the primary one while it works.
    if c[pick].way == Way::OwnRelay
        && let Some(p) = pool.iter().copied().find(|&i| c[i].primary && c[i].healthy && (c[i].current || c[i].settled))
    {
        pick = p;
    }
    Some(pick)
}

#[derive(Debug)]
struct Track {
    /// (time, packets sent, packets lost) over the last `WINDOW`.
    samples: VecDeque<(Instant, u64, u64)>,
    /// Last loss rate measured with at least `WINDOW_SAMPLE` packets, decayed
    /// while the path carries only sparse pings so we do not flap back every 5 s.
    last_loss: f64,
    last_loss_at: Option<Instant>,
    rx: u64,
    rx_at: Instant,
    seen: Instant,
}

impl Track {
    fn new(now: Instant, rx: u64) -> Self {
        Self {
            samples: VecDeque::new(),
            last_loss: 0.0,
            last_loss_at: None,
            rx,
            rx_at: now,
            seen: now,
        }
    }

    /// Updates packet counters and returns `(effective_loss, d_sent)`.
    fn record(&mut self, now: Instant, sent: u64, lost: u64, rx: u64) -> (f64, u64) {
        self.seen = now;
        if rx != self.rx {
            self.rx = rx;
            self.rx_at = now;
        }
        self.samples.push_back((now, sent, lost));
        while self.samples.len() > 2 && self.samples.front().is_some_and(|f| now.duration_since(f.0) > WINDOW) {
            self.samples.pop_front();
        }
        let (_, sent0, lost0) = *self.samples.front().expect("just pushed");
        let d_sent = sent.saturating_sub(sent0);
        let d_lost = lost.saturating_sub(lost0);
        let loss = if d_sent >= WINDOW_SAMPLE {
            let measured = d_lost as f64 / d_sent as f64;
            self.last_loss = measured;
            self.last_loss_at = Some(now);
            measured
        } else {
            let decayed = match self.last_loss_at {
                Some(at) if self.last_loss > 0.0 => {
                    let age = now.saturating_duration_since(at).as_secs_f64();
                    let v = self.last_loss * 0.5f64.powf(age / LOSS_DECAY_HALF_LIFE_SECS);
                    if v < LOSS_FLOOR { 0.0 } else { v }
                }
                _ => 0.0,
            };
            if d_sent >= 4 && d_lost > 0 {
                decayed.max(d_lost as f64 / d_sent as f64)
            } else {
                decayed
            }
        };
        (loss, d_sent)
    }
}

/// Merges two candidates that refer to the exact same physical `FourTuple`
/// (e.g. Android Auto mode sharing one Endpoint between idle `rc/meet/1` and
/// active `rc/desktop/3`). Prefers the fast-failover session's metrics and
/// never lets an idle duplicate mask real loss or staleness.
fn merge_duplicate(
    a: Candidate,
    a_fast: bool,
    a_sent: u64,
    b: Candidate,
    b_fast: bool,
    b_sent: u64,
) -> (Candidate, bool, u64) {
    let pick_b = match (a_fast, b_fast) {
        (false, true) => true,
        (true, false) => false,
        _ => b_sent > a_sent || (b_sent == a_sent && b.score > a.score),
    };
    let (mut win, other, fast, sent) = if pick_b {
        (b, a, b_fast, b_sent)
    } else {
        (a, b, a_fast, a_sent)
    };
    win.current = win.current || other.current;
    win.primary = win.primary || other.primary;
    if a_fast == b_fast {
        win.healthy = win.healthy && other.healthy;
        win.score = win.score.max(other.score);
    }
    (win, fast, sent)
}

/// The path selector set on every endpoint; see the module docs.
#[derive(Debug)]
pub struct Prefer {
    is_public: fn(&RelayUrl) -> bool,
    tracks: Mutex<HashMap<u64, Track>>,
    /// When the primary relay was last seen failing.
    primary_bad_at: Mutex<Option<Instant>>,
    /// When each remote was last seen with a path through the primary relay:
    /// one that had it and lost it counts as the primary failing (the dead path
    /// is closed, see `vendor/iroh` `close_dead_paths`).
    primary_seen: Mutex<HashMap<EndpointId, Instant>>,
}

impl Prefer {
    /// `is_public`: whether a relay is one of the public ones.
    pub fn new(is_public: fn(&RelayUrl) -> bool) -> Self {
        Prefer { is_public, tracks: Mutex::new(HashMap::new()), primary_bad_at: Mutex::new(None), primary_seen: Mutex::new(HashMap::new()) }
    }
}

impl PathSelector for Prefer {
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        let now = Instant::now();
        let current = ctx.current();
        let primary = primary();
        let mut tracks = self.tracks.lock().unwrap_or_else(|e| e.into_inner());
        let mut paths = Vec::new();
        let mut cands: Vec<Candidate> = Vec::new();
        let mut meta: Vec<(bool, u64)> = Vec::new();
        // From the context, not from a relay path: once the primary's dead
        // path is closed, only direct or public paths may be left.
        let remote = ctx.remote_endpoint_id();
        for psd in ctx.paths() {
            let Some(s) = psd.stats() else { continue };
            // A path noq already dropped (all zero).
            if s.cwnd == 0 && s.rtt.is_zero() {
                continue;
            }
            let (way, is_primary) = match psd.network_path().remote() {
                Addr::Relay(url, _) if (self.is_public)(&url) => (Way::PublicRelay, false),
                Addr::Relay(url, _) => (Way::OwnRelay, primary.iter().any(|p| same_relay(p, &url))),
                _ => (Way::Direct, false),
            };
            let sent = s.sent_packets.saturating_sub(s.sent_plpmtud_probes);
            let lost = s.lost_packets.saturating_sub(s.lost_plpmtud_probes);
            let rx = s.udp_rx.datagrams;
            let t = tracks.entry(psd.path_key()).or_insert_with(|| Track::new(now, rx));
            let (loss, d_sent) = t.record(now, sent, lost, rx);
            let fast = psd.fast_failover();
            let stale_after = if fast { STALE_AFTER_SESSION } else { STALE_AFTER };
            let stale = now.duration_since(t.rx_at) >= stale_after;
            let healthy = !stale && loss < PRIMARY_BAD_LOSS;
            let cand = Candidate {
                way,
                score: s.rtt.as_secs_f64() * (1.0 + LOSS_WEIGHT * loss),
                current: Some(psd.network_path()) == current,
                stale,
                primary: is_primary,
                healthy,
                settled: true,
            };
            if let Some(pos) = paths.iter().position(|p: &iroh::endpoint::transports::PathSelectionData<'_>| {
                p.network_path() == psd.network_path()
            }) {
                let (a_fast, a_sent) = meta[pos];
                let (merged, m_fast, m_sent) = merge_duplicate(cands[pos], a_fast, a_sent, cand, fast, d_sent);
                cands[pos] = merged;
                meta[pos] = (m_fast, m_sent);
                if fast && !a_fast {
                    paths[pos] = psd;
                }
            } else {
                cands.push(cand);
                paths.push(psd);
                meta.push((fast, d_sent));
            }
        }
        tracks.retain(|_, t| now.duration_since(t.seen) < FORGET_AFTER);
        drop(tracks);
        // The primary failing anywhere (on any connection) holds it back for a while.
        let mut bad_at = self.primary_bad_at.lock().unwrap_or_else(|e| e.into_inner());
        let mut seen = self.primary_seen.lock().unwrap_or_else(|e| e.into_inner());
        let lost_primary = match remote {
            Some(r) if cands.iter().any(|c| c.primary) => {
                seen.insert(r, now);
                false
            }
            Some(r) => !primary.is_empty() && seen.get(&r).is_some_and(|t| now.duration_since(*t) < FORGET_AFTER),
            None => false,
        };
        seen.retain(|_, t| now.duration_since(*t) < FORGET_AFTER);
        drop(seen);
        if lost_primary || cands.iter().any(|c| c.primary && !c.healthy) {
            *bad_at = Some(now);
        }
        let settled = bad_at.is_none_or(|t| now.duration_since(t) >= PRIMARY_BACK_AFTER);
        drop(bad_at);
        for c in cands.iter_mut().filter(|c| c.primary) {
            c.settled = settled;
        }
        let mut selection = PathSelection::none();
        if let Some(i) = choose(&cands)
            && !cands[i].current
        {
            selection.set(&paths[i]);
        }
        selection
    }
}

#[cfg(test)]
mod tests {
    use super::{Candidate, Way, choose};

    fn c(way: Way, ms: f64, current: bool) -> Candidate {
        Candidate::new(way, ms / 1000.0, current)
    }

    fn p(ms: f64, current: bool, healthy: bool, settled: bool) -> Candidate {
        Candidate { primary: true, healthy, settled, ..c(Way::OwnRelay, ms, current) }
    }

    #[test]
    fn the_better_path_wins_whatever_its_kind() {
        let slow_direct = [c(Way::OwnRelay, 200.0, true), c(Way::Direct, 2980.0, false)];
        assert_eq!(choose(&slow_direct), Some(0), "a 3 s direct path does not beat a 200 ms relay");
        let fast_direct = [c(Way::OwnRelay, 200.0, true), c(Way::Direct, 60.0, false)];
        assert_eq!(choose(&fast_direct), Some(1));
        let from_slow_direct = [c(Way::Direct, 2980.0, true), c(Way::OwnRelay, 200.0, false)];
        assert_eq!(choose(&from_slow_direct), Some(1), "leaves a direct path that turned slow");
    }

    #[test]
    fn about_as_good_goes_direct_and_otherwise_stays() {
        let close = [c(Way::OwnRelay, 200.0, true), c(Way::Direct, 210.0, false)];
        assert_eq!(choose(&close), Some(1), "about as good: direct, which costs the relay nothing");
        let stay = [c(Way::Direct, 200.0, true), c(Way::OwnRelay, 190.0, false)];
        assert_eq!(choose(&stay), Some(0), "10 ms less is not clearly better");
        let two_direct = [c(Way::Direct, 100.0, true), c(Way::Direct, 96.0, false)];
        assert_eq!(choose(&two_direct), Some(0), "no flapping between direct paths");
        let first = [c(Way::OwnRelay, 200.0, false), c(Way::Direct, 205.0, false)];
        assert_eq!(choose(&first), Some(1));
    }

    #[test]
    fn a_loaded_direct_path_is_not_left_for_a_slightly_faster_relay() {
        let wifi = [c(Way::Direct, 18.0, true), c(Way::OwnRelay, 2.0, false)];
        assert_eq!(choose(&wifi), Some(0), "Wi-Fi jitter on the direct path is not a reason to leave it");
        let bad = [c(Way::Direct, 80.0, true), c(Way::OwnRelay, 2.0, false)];
        assert_eq!(choose(&bad), Some(1), "a direct path that really turned slow is left");
        let back = [c(Way::OwnRelay, 20.0, true), c(Way::Direct, 18.0, false)];
        assert_eq!(choose(&back), Some(1), "about as good: back to direct");
    }

    #[test]
    fn a_public_relay_only_while_nothing_else_is_open() {
        let only = [c(Way::PublicRelay, 300.0, true)];
        assert_eq!(choose(&only), Some(0));
        let slower_own = [c(Way::PublicRelay, 150.0, true), c(Way::OwnRelay, 400.0, false)];
        assert_eq!(choose(&slower_own), Some(1));
        assert_eq!(choose(&[]), None);
    }

    #[test]
    fn without_a_primary_the_best_relay_wins() {
        let v = [c(Way::OwnRelay, 200.0, true), c(Way::OwnRelay, 60.0, false)];
        assert_eq!(choose(&v), Some(1), "a clearly faster relay takes over mid-session");
        let v = [c(Way::OwnRelay, 100.0, true), c(Way::OwnRelay, 95.0, false)];
        assert_eq!(choose(&v), Some(0), "no flapping between about equal relays");
    }

    #[test]
    fn a_dead_path_loses_to_a_live_one() {
        let dead = Candidate { stale: true, ..c(Way::Direct, 3.0, true) };
        assert_eq!(choose(&[dead, c(Way::OwnRelay, 120.0, false)]), Some(1));
        assert_eq!(choose(&[dead]), Some(0), "still taken when nothing else is open");
    }

    #[test]
    fn the_primary_relay_carries_the_data_while_it_works() {
        let v = [c(Way::OwnRelay, 40.0, true), p(200.0, false, true, true)];
        assert_eq!(choose(&v), Some(1), "the primary even though slower");
        let v = [p(200.0, true, true, false), c(Way::OwnRelay, 40.0, false)];
        assert_eq!(choose(&v), Some(0), "stays on the primary");
        let v = [p(200.0, true, false, false), c(Way::OwnRelay, 400.0, false)];
        assert_eq!(choose(&v), Some(1), "a failed primary rolls to another relay");
        let v = [c(Way::OwnRelay, 400.0, true), p(200.0, false, true, false)];
        assert_eq!(choose(&v), Some(0), "back only after working for a while");
        let v = [c(Way::OwnRelay, 400.0, true), p(200.0, false, true, true)];
        assert_eq!(choose(&v), Some(1), "then back");
        let v = [p(200.0, true, true, true), c(Way::Direct, 5.0, false)];
        assert_eq!(choose(&v), Some(1), "a direct path still wins");
        let v = [p(200.0, true, false, false)];
        assert_eq!(choose(&v), Some(0), "a failed primary that is all there is");
    }

    #[test]
    fn sparse_pings_decay_loss_instead_of_ping_ponging_at_5s() {
        use std::time::{Duration, Instant};

        let t0 = Instant::now();
        let mut tr = super::Track::new(t0, 0);
        // Active traffic observes 25% loss over 100 packets.
        tr.record(t0, 0, 0, 0);
        let (loss, _) = tr.record(t0 + Duration::from_secs(1), 100, 25, 75);
        assert!((loss - 0.25).abs() < 1e-6);

        // Traffic switches away; path only sends 2 pings/s (< 20 packets in 4 s).
        let mut sent = 100;
        let mut rx = 75;
        for sec in 2..=6 {
            sent += 2;
            rx += 2;
            let (l, _) = tr.record(t0 + Duration::from_secs(sec), sent, 25, rx);
            if sec == 6 {
                // 5 s after leaving the lossy path, remembered loss must still be substantial
                // (~0.25 * 0.5^(5/15) ≈ 0.198), NOT snapped to 0.0.
                assert!(l > 0.15, "loss decayed too fast after 5 s: {l}");
            }
        }
        // After 45 s of clean pings (3 half-lives), loss has decayed below 4%.
        let (later, _) = tr.record(t0 + Duration::from_secs(46), sent + 2, 25, rx + 2);
        assert!(later < 0.04, "loss should eventually decay to let recovered path retry: {later}");
    }

    #[test]
    fn duplicate_four_tuple_prefers_active_session_over_idle_lobby() {
        let idle_lobby = Candidate { way: Way::Direct, score: 0.040, current: false, stale: false, primary: false, healthy: true, settled: true };
        let lossy_session = Candidate { way: Way::Direct, score: 0.160, current: true, stale: false, primary: false, healthy: false, settled: true };
        let (merged, fast, sent) = super::merge_duplicate(idle_lobby, false, 2, lossy_session, true, 500);
        assert!(fast);
        assert_eq!(sent, 500);
        assert!((merged.score - 0.160).abs() < 1e-6);
        assert!(!merged.healthy);
        assert!(merged.current);
    }
}
