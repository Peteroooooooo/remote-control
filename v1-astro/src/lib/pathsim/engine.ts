// Deterministic fixed-step simulator of a session's paths (DESIGN.md 4.4).
//
// The selector (`select()` below) builds `Candidate`s exactly as `Prefer::select` in
// crates/rc-proto/src/select.rs does and calls the ported `choose()`. The timers around it
// follow vendor/iroh at v0.5.7 (PATCHES.md, remote_state.rs, relay/actor.rs) and the host's
// pause in apps/remote-control/src/host.rs. Packets, loss and RTTs are a site model.
//
// Model notes (where the real stack has more detail than the lab needs):
// - Packets are delivered in the step they are sent; flight time is drawn by the renderer only.
// - A path that cannot deliver (cut, or UDP blocked under it) neither counts packets as sent
//   nor as lost: QUIC's congestion window stops sending soon after a path goes dark, and lost
//   packets are only declared from later acknowledgements, which never come.
// - A restored relay works at once (the relay actor's TCP reconnect backoff is not modelled).
// - A hole punch that can succeed opens the direct path at the attempt.
// - Pure module: no DOM access, no dependencies.

import {
  DEAD_PATH_AFTER_MS,
  DIRECT_PATH_IDLE_MS,
  FORGET_AFTER_MS,
  HOLEPUNCH_RETRY_MS,
  LOSS_DECAY_HALF_LIFE_S,
  LOSS_FLOOR,
  LOSS_WEIGHT,
  PATH_PING_INTERVAL_MS,
  PAUSE_CHECK_MS,
  PAUSE_LIMIT_MS,
  PRIMARY_BACK_AFTER_MS,
  PRIMARY_BAD_LOSS,
  RELAY_REOPEN_TICKS,
  RESELECT_INTERVAL_MS,
  SIM_STEP_MS,
  SPARSE_MIN_SENT,
  STALE_AFTER_SESSION_MS,
  UDP_DEAD_AFTER_MS,
  UDP_READY_EVERY_MS,
  UDP_REPROBE_MAX_MS,
  UDP_REPROBE_MIN_MS,
  VIDEO_PPS,
  WARMUP_MS,
  WINDOW_MS,
  WINDOW_SAMPLE,
} from './constants.ts';
import { type Candidate, type Way, choose } from './select.ts';

export type PathId = 'lan' | 'punch' | 'ipv6' | 'vlan' | 'relayA' | 'relayB' | 'public';

export interface PathSpec {
  id: PathId;
  way: Way;
  /** Round trip in ms (over UDP for relays with a fast path). */
  rttMs: number;
  /** Round trip once a relay's UDP fast path fell back to TCP. */
  tcpRttMs?: number;
  /** Uniform RTT noise, ± this many ms per sample (smoothed like QUIC's srtt). */
  jitterMs?: number;
  /** Packet loss probability, 0..1. */
  loss?: number;
  /** The primary relay (own relays only). */
  primary?: boolean;
  /** A relay announcing the UDP data channel (`x-rc-udp`); falls back to TCP. */
  udpFastPath?: boolean;
  /** A direct path that a later hole punch can open again after it closed. */
  reopensOnPunch?: boolean;
}

export interface Scenario {
  id: string;
  paths: PathSpec[];
  /** All UDP is blocked: direct paths cannot open, relays run over TCP. */
  udpBlocked?: boolean;
  /** Hole punching never succeeds (symmetric NAT on both ends). */
  failedPunch?: boolean;
}

export type SimEventType =
  | 'cut'
  | 'restore'
  | 'stale'
  | 'closed'
  | 'switch'
  | 'punch-retry'
  | 'reopened'
  | 'udp-dead'
  | 'udp-back'
  | 'primary-failed'
  | 'primary-back'
  | 'paused'
  | 'resumed'
  | 'ended';

export interface SimEvent {
  /** Simulation time in ms (t = 0 when the visitor starts watching). */
  t: number;
  type: SimEventType;
  path?: PathId;
  from?: PathId | null;
  to?: PathId | null;
  /** `switch`: why the previous path lost the data; `primary-failed`: why the primary failed. */
  reason?: 'loss' | 'stale' | 'closed';
}

export interface PathState {
  id: PathId;
  way: Way;
  open: boolean;
  cut: boolean;
  /** Open and nothing received for `STALE_AFTER_SESSION_MS` (measured continuously). */
  stale: boolean;
  /** Smoothed round trip, ms. */
  rttMs: number;
  /** Window loss as the selector last measured it, 0..1. */
  loss: number;
  /** RTT × (1 + 10 × loss) as the selector last computed it, ms. */
  scoreMs: number;
  transport: 'udp' | 'tcp' | null;
  carrying: boolean;
  primary: boolean;
  /** As the selector last saw it: not stale and loss below 20 %. */
  healthy: boolean;
}

export interface SimState {
  t: number;
  carrying: PathId | null;
  stalled: boolean;
  paused: boolean;
  pausedMs: number;
  ended: boolean;
  paths: readonly PathState[];
}

interface Sample {
  t: number;
  sent: number;
  lost: number;
}

/** select.rs `Track`: per path instance. Times in ms of simulated time. */
export interface Track {
  samples: Sample[];
  /** Last loss rate measured with at least `WINDOW_SAMPLE` packets (decays while packets are sparse). */
  lastLoss: number;
  lastLossAt: number | null;
  rx: number;
  rxAt: number;
  seen: number;
}

/** select.rs `Track::new`. */
export function newTrack(now: number, rx: number): Track {
  return { samples: [], lastLoss: 0, lastLossAt: null, rx, rxAt: now, seen: now };
}

/**
 * select.rs `Track::record` (v0.5.7): updates the counters and returns `[effective loss, dSent]`.
 * With fewer than `WINDOW_SAMPLE` packets in the window the last measured loss is kept, halving
 * every `LOSS_DECAY_HALF_LIFE_S` (0 below `LOSS_FLOOR`); sparse packets with some lost (at least
 * `SPARSE_MIN_SENT` sent) still count.
 */
export function recordTrack(tr: Track, now: number, sent: number, lost: number, rx: number): [number, number] {
  tr.seen = now;
  if (rx !== tr.rx) {
    tr.rx = rx;
    tr.rxAt = now;
  }
  tr.samples.push({ t: now, sent, lost });
  while (tr.samples.length > 2 && now - tr.samples[0]!.t > WINDOW_MS) tr.samples.shift();
  const s0 = tr.samples[0]!;
  const dSent = Math.max(0, sent - s0.sent);
  const dLost = Math.max(0, lost - s0.lost);
  if (dSent >= WINDOW_SAMPLE) {
    const measured = dLost / dSent;
    tr.lastLoss = measured;
    tr.lastLossAt = now;
    return [measured, dSent];
  }
  let decayed = 0;
  if (tr.lastLossAt !== null && tr.lastLoss > 0) {
    const ageS = Math.max(0, now - tr.lastLossAt) / 1000;
    const v = tr.lastLoss * Math.pow(0.5, ageS / LOSS_DECAY_HALF_LIFE_S);
    decayed = v < LOSS_FLOOR ? 0 : v;
  }
  const loss = dSent >= SPARSE_MIN_SENT && dLost > 0 ? Math.max(decayed, dLost / dSent) : decayed;
  return [loss, dSent];
}

/** actor.rs `UdpFastPath`, one per relay. */
interface FastPath {
  udp: boolean;
  lastRx: number;
  since: number;
  nextReady: number;
  nextProbe: number;
  probeDelay: number;
  /** Died while the relay was cut: its UDP comeback is not news either. */
  quiet: boolean;
}

interface Live {
  spec: PathSpec;
  open: boolean;
  cut: boolean;
  /** Key of the current open instance (a reopened path is a new path with new stats). */
  key: string;
  sent: number;
  lost: number;
  rx: number;
  lastRx: number;
  /** `close_dead_paths` bookkeeping: rx count and when it last changed, at reselects. */
  heard: { rx: number; at: number } | null;
  srtt: number;
  staleNoted: boolean;
  videoDebt: number;
  fp: FastPath | null;
  st: PathState;
}

/** Packets per path and ping interval (site model: one ping each way). */
const PINGS_PER_INTERVAL = 2;

/** mulberry32: small, fast, deterministic. */
function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let x = a;
    x = Math.imul(x ^ (x >>> 15), x | 1);
    x ^= x + Math.imul(x ^ (x >>> 7), x | 61);
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
}

function cloneScenario(s: Scenario): Scenario {
  return { ...s, paths: s.paths.map((p) => ({ ...p })) };
}

export class PathSim {
  /** The scenario `reset()` returns to; never mutated. */
  private base: Scenario;
  private readonly seed: number;
  private rng: () => number = Math.random;
  private lives: Live[] = [];
  private tracks = new Map<string, Track>();
  private serial = 0;
  private t = 0;
  private carry = 0;
  private ticks = 0;
  private selected: PathId | null = null;
  private udpBlocked = false;
  private failedPunch = false;
  private lastPunch = 0;
  private scheduledPunch: number | null = null;
  private badAt: number | null = null;
  private primarySeenAt: number | null = null;
  private primaryFailing = false;
  private primaryOwed = false;
  private pausedSince: number | null = null;
  private ended = false;
  private recording = false;
  private events: SimEvent[] = [];
  private readonly st: SimState = { t: 0, carrying: null, stalled: false, paused: false, pausedMs: 0, ended: false, paths: [] };

  constructor(scenario: Scenario, opts?: { seed?: number }) {
    this.seed = opts?.seed ?? 1;
    this.base = cloneScenario(scenario);
    this.init();
  }

  get state(): Readonly<SimState> {
    return this.st;
  }

  /** Runs whole `SIM_STEP_MS` steps; a remainder below one step carries over to the next call. */
  advance(ms: number): SimEvent[] {
    this.carry += Math.max(0, ms);
    const steps = Math.floor((this.carry + 1e-9) / SIM_STEP_MS);
    this.carry -= steps * SIM_STEP_MS;
    if (this.carry < 0) this.carry = 0;
    for (let i = 0; i < steps; i++) this.step();
    this.refresh();
    const out = this.events;
    this.events = [];
    return out;
  }

  cut(id: PathId): void {
    const l = this.live(id);
    if (!l || l.cut || this.ended) return;
    l.cut = true;
    this.emit({ t: this.t, type: 'cut', path: id });
    this.refresh();
  }

  restore(id: PathId): void {
    const l = this.live(id);
    if (!l || !l.cut || this.ended) return;
    l.cut = false;
    this.emit({ t: this.t, type: 'restore', path: id });
    this.refresh();
  }

  setLoss(id: PathId, loss: number): void {
    const l = this.live(id);
    if (l) l.spec.loss = Math.min(1, Math.max(0, loss));
  }

  setUdpBlocked(on: boolean): void {
    this.udpBlocked = on;
    this.refresh();
  }

  /** Adds a path that opens now (e.g. the relay lab's "hole punch succeeds" toggle). */
  addPath(spec: PathSpec): void {
    if (this.ended) return;
    const old = this.live(spec.id);
    if (old) this.dropLive(old);
    const l = this.makeLive({ ...spec });
    this.lives.push(l);
    if (spec.way !== 'direct' || !this.udpBlocked) this.openPath(l, false);
    this.select();
    this.refresh();
  }

  removePath(id: PathId): void {
    const l = this.live(id);
    if (!l) return;
    this.dropLive(l);
    this.select();
    this.refresh();
  }

  sample(): { t: number; scoresMs: Partial<Record<PathId, number>>; carrying: PathId | null; stalled: boolean } {
    const scoresMs: Partial<Record<PathId, number>> = {};
    for (const l of this.lives) if (l.open) scoresMs[l.spec.id] = l.st.scoreMs;
    return { t: this.st.t, scoresMs, carrying: this.st.carrying, stalled: this.st.stalled };
  }

  reset(scenario?: Scenario): void {
    if (scenario) this.base = cloneScenario(scenario);
    this.init();
  }

  // --- setup ------------------------------------------------------------------------------

  private init(): void {
    this.rng = mulberry32(this.seed);
    this.tracks.clear();
    this.serial = 0;
    this.carry = 0;
    this.selected = null;
    this.udpBlocked = !!this.base.udpBlocked;
    this.failedPunch = !!this.base.failedPunch;
    this.badAt = null;
    this.primarySeenAt = null;
    this.primaryFailing = false;
    this.primaryOwed = false;
    this.pausedSince = null;
    this.ended = false;
    this.scheduledPunch = null;
    this.events = [];
    this.recording = false;

    // The session starts WARMUP_MS before the visitor watches (site model): its first hole
    // punch, its first reselect tick (tokio intervals tick at once) and full loss windows.
    this.t = -WARMUP_MS;
    this.lastPunch = this.t;
    this.lives = this.base.paths.map((p) => this.makeLive({ ...p }));
    for (const l of this.lives) {
      const direct = l.spec.way === 'direct';
      if (!direct || (!this.udpBlocked && !this.failedPunch)) this.openPath(l, false);
    }
    this.ticks = 1;
    this.select();
    while (this.t < 0) this.step();

    // t = 0: the visitor starts watching. A pause already running starts its countdown now.
    this.events = [];
    this.recording = true;
    if (this.pausedSince !== null) {
      this.pausedSince = 0;
      this.emit(this.selected ? { t: 0, type: 'paused', path: this.selected } : { t: 0, type: 'paused' });
    }
    this.refresh();
  }

  private makeLive(spec: PathSpec): Live {
    const fp: FastPath | null =
      spec.way === 'own-relay' && spec.udpFastPath
        ? {
            udp: !this.udpBlocked,
            lastRx: this.t,
            since: this.t,
            nextReady: this.t + UDP_READY_EVERY_MS,
            nextProbe: this.t,
            probeDelay: UDP_REPROBE_MIN_MS,
            quiet: false,
          }
        : null;
    const l: Live = {
      spec,
      open: false,
      cut: false,
      key: '',
      sent: 0,
      lost: 0,
      rx: 0,
      lastRx: this.t,
      heard: null,
      srtt: spec.rttMs,
      staleNoted: false,
      videoDebt: 0,
      fp,
      st: {
        id: spec.id,
        way: spec.way,
        open: false,
        cut: false,
        stale: false,
        rttMs: spec.rttMs,
        loss: 0,
        scoreMs: spec.rttMs,
        transport: null,
        carrying: false,
        primary: spec.way === 'own-relay' && !!spec.primary,
        healthy: true,
      },
    };
    if (fp && !fp.udp) this.probe(l);
    return l;
  }

  private live(id: PathId): Live | undefined {
    return this.lives.find((l) => l.spec.id === id);
  }

  private dropLive(l: Live): void {
    if (l.open) this.closePath(l);
    this.lives = this.lives.filter((x) => x !== l);
  }

  private emit(e: SimEvent): void {
    if (this.recording) this.events.push(e);
  }

  // --- paths ------------------------------------------------------------------------------

  private baseRtt(l: Live): number {
    if (l.fp && !l.fp.udp) return l.spec.tcpRttMs ?? l.spec.rttMs;
    return l.spec.rttMs;
  }

  private transport(l: Live): 'udp' | 'tcp' {
    if (l.spec.way === 'direct') return 'udp';
    if (l.fp) return l.fp.udp ? 'udp' : 'tcp';
    return 'tcp';
  }

  /** Whether packets on this path arrive at all right now. */
  private reachable(l: Live): boolean {
    if (l.cut) return false;
    if (this.udpBlocked && this.transport(l) === 'udp') return false;
    return true;
  }

  private openPath(l: Live, event: boolean): void {
    l.open = true;
    l.key = `${l.spec.id}#${++this.serial}`;
    l.sent = 0;
    l.lost = 0;
    l.rx = 0;
    l.lastRx = this.t;
    l.heard = null;
    l.srtt = this.baseRtt(l);
    l.staleNoted = false;
    l.videoDebt = 0;
    if (event) this.emit({ t: this.t, type: 'reopened', path: l.spec.id });
  }

  private closePath(l: Live): void {
    l.open = false;
    l.heard = null;
    this.emit({ t: this.t, type: 'closed', path: l.spec.id });
  }

  // --- one step ---------------------------------------------------------------------------

  private step(): void {
    if (this.ended) {
      this.t += SIM_STEP_MS;
      return;
    }
    this.t += SIM_STEP_MS;
    const t = this.t;
    let needSelect = false;

    // 1. Packets. Every 500 ms each open path carries a ping each way (ours, answered by an
    // ACK, and the peer's), counted as PINGS_PER_INTERVAL packets; the carrying path also
    // carries VIDEO_PPS. Off the carrying path that is fewer than WINDOW_SAMPLE per window,
    // so loss there is the decayed last measurement, or the pings' own loss (recordTrack).
    const ping = t % PATH_PING_INTERVAL_MS === 0;
    const video = this.selected !== null && this.pausedSince === null;
    for (const l of this.lives) {
      if (!l.open) continue;
      let n = ping ? PINGS_PER_INTERVAL : 0;
      if (video && l.spec.id === this.selected && l.spec.way !== 'public-relay') {
        l.videoDebt += (VIDEO_PPS * SIM_STEP_MS) / 1000;
        const v = Math.floor(l.videoDebt);
        l.videoDebt -= v;
        n += v;
      }
      if (n === 0 || !this.reachable(l)) continue;
      const loss = l.spec.loss ?? 0;
      let got = 0;
      for (let i = 0; i < n; i++) {
        l.sent++;
        if (loss > 0 && this.rng() < loss) l.lost++;
        else got++;
      }
      if (got > 0) {
        l.rx += got;
        l.lastRx = t;
        const j = l.spec.jitterMs ?? 0;
        const sample = this.baseRtt(l) + (j > 0 ? j * (2 * this.rng() - 1) : 0);
        l.srtt = (7 * l.srtt + sample) / 8;
      }
    }

    // 2. Relay UDP fast paths (actor.rs `UdpFastPath::on_tick`).
    for (const l of this.lives) {
      const fp = l.fp;
      if (!fp) continue;
      const up = !l.cut && !this.udpBlocked;
      if (fp.udp) {
        if (up && (l.lastRx === t || t >= fp.nextReady)) fp.lastRx = t;
        if (t >= fp.nextReady) fp.nextReady = t + UDP_READY_EVERY_MS;
        if (t - Math.max(fp.lastRx, fp.since) >= UDP_DEAD_AFTER_MS) {
          fp.udp = false;
          fp.probeDelay = UDP_REPROBE_MIN_MS;
          fp.nextProbe = t;
          fp.quiet = l.cut;
          if (!fp.quiet) this.emit({ t, type: 'udp-dead', path: l.spec.id });
          this.probe(l);
        }
      } else if (t >= fp.nextProbe) {
        this.probe(l);
      }
    }

    // 3. Continuous staleness (what the picture shows) and direct-path idle timeouts.
    for (const l of this.lives) {
      if (!l.open) continue;
      const quiet = t - l.lastRx;
      const stale = quiet >= STALE_AFTER_SESSION_MS;
      if (stale && !l.staleNoted) this.emit({ t, type: 'stale', path: l.spec.id });
      l.staleNoted = stale;
      if (l.spec.way === 'direct' && quiet >= DIRECT_PATH_IDLE_MS) {
        this.closePath(l);
        needSelect = true;
      }
    }

    // 4. A scheduled hole punch (remote_state.rs `scheduled_holepunch`).
    if (this.scheduledPunch !== null && t >= this.scheduledPunch) {
      this.scheduledPunch = null;
      if (!this.hasOpenDirect()) this.punch();
    }

    // 5. Reselect every second (remote_state.rs `reselect`), else on path events.
    if (t % RESELECT_INTERVAL_MS === 0) {
      this.ticks++;
      this.closeDeadPaths();
      this.select();
      needSelect = false;
      if (this.ticks % RELAY_REOPEN_TICKS === 0) this.reopenRelays();
      if (!this.hasOpenDirect()) this.triggerPunch();
    }
    if (needSelect) this.select();

    // 6. The host's pause (host.rs `watch_path`).
    if (t % PAUSE_CHECK_MS === 0) this.watchPath();
  }

  private probe(l: Live): void {
    const fp = l.fp!;
    if (!l.cut && !this.udpBlocked) {
      fp.udp = true;
      fp.since = this.t;
      fp.lastRx = this.t;
      fp.nextReady = this.t + UDP_READY_EVERY_MS;
      if (!fp.quiet) this.emit({ t: this.t, type: 'udp-back', path: l.spec.id });
      fp.quiet = false;
      return;
    }
    fp.nextProbe = this.t + fp.probeDelay;
    fp.probeDelay = Math.min(fp.probeDelay * 2, UDP_REPROBE_MAX_MS);
  }

  private hasOpenDirect(): boolean {
    return this.lives.some((l) => l.open && l.spec.way === 'direct');
  }

  /** remote_state.rs `trigger_holepunching`, rate limited by `HOLEPUNCH_ATTEMPTS_INTERVAL`. */
  private triggerPunch(): void {
    const next = this.lastPunch + HOLEPUNCH_RETRY_MS;
    if (next > this.t) {
      this.scheduledPunch = next;
      return;
    }
    this.punch();
  }

  private punch(): void {
    this.lastPunch = this.t;
    this.emit({ t: this.t, type: 'punch-retry' });
    if (this.failedPunch || this.udpBlocked) return;
    let opened = false;
    for (const l of this.lives) {
      if (l.open || l.cut || l.spec.way !== 'direct' || !l.spec.reopensOnPunch) continue;
      this.openPath(l, true);
      opened = true;
    }
    if (opened) this.select();
  }

  /** remote_state.rs `close_dead_paths` (client side). */
  private closeDeadPaths(): void {
    const t = this.t;
    const dead: Live[] = [];
    let alive = 0;
    for (const l of this.lives) {
      if (!l.open) continue;
      if (!l.heard || l.heard.rx !== l.rx) l.heard = { rx: l.rx, at: t };
      if (t - l.heard.at >= DEAD_PATH_AFTER_MS) dead.push(l);
      else alive++;
    }
    if (alive === 0) return;
    for (const l of dead) this.closePath(l);
  }

  /** Every `RELAY_REOPEN_TICKS` reselects: reopen relay paths that were lost. */
  private reopenRelays(): void {
    let opened = false;
    for (const l of this.lives) {
      if (l.open || l.spec.way === 'direct' || !this.reachable(l)) continue;
      this.openPath(l, true);
      opened = true;
    }
    if (opened) this.select();
  }

  /** `Prefer::select` followed by iroh applying the choice. */
  private select(): void {
    const t = this.t;
    const open = this.lives.filter((l) => l.open);
    const cands: Candidate[] = [];
    for (const l of open) {
      let tr = this.tracks.get(l.key);
      if (!tr) {
        tr = newTrack(t, l.rx);
        this.tracks.set(l.key, tr);
      }
      const [loss] = recordTrack(tr, t, l.sent, l.lost, l.rx);
      const stale = t - tr.rxAt >= STALE_AFTER_SESSION_MS;
      const healthy = !stale && loss < PRIMARY_BAD_LOSS;
      const primary = l.spec.way === 'own-relay' && !!l.spec.primary;
      const scoreS = (l.srtt / 1000) * (1 + LOSS_WEIGHT * loss);
      cands.push({ way: l.spec.way, score: scoreS, current: l.spec.id === this.selected, stale, primary, healthy, settled: true });
      l.st.loss = loss;
      l.st.scoreMs = scoreS * 1000;
      l.st.healthy = healthy;
    }
    for (const [k, tr] of this.tracks) if (t - tr.seen >= FORGET_AFTER_MS) this.tracks.delete(k);

    // The primary failing (or its path lost) holds it back for PRIMARY_BACK_AFTER.
    const primaryConfigured = this.lives.some((l) => l.spec.way === 'own-relay' && l.spec.primary);
    let lostPrimary = false;
    // v0.5.7 reads the remote from the selection context, so it is always known in a session
    // (v0.5.6 knew it only while an own-relay path was open).
    if (cands.some((c) => c.primary)) this.primarySeenAt = t;
    else lostPrimary = primaryConfigured && this.primarySeenAt !== null && t - this.primarySeenAt < FORGET_AFTER_MS;
    if (this.primarySeenAt !== null && t - this.primarySeenAt >= FORGET_AFTER_MS) this.primarySeenAt = null;
    const badPrimary = cands.findIndex((c) => c.primary && !c.healthy);
    const failing = lostPrimary || badPrimary >= 0;
    if (failing) this.badAt = t;
    const settled = this.badAt === null || t - this.badAt >= PRIMARY_BACK_AFTER_MS;
    for (const c of cands) if (c.primary) c.settled = settled;
    if (failing && !this.primaryFailing) {
      const reason = lostPrimary ? 'closed' : cands[badPrimary]!.stale ? 'stale' : 'loss';
      const p = this.lives.find((l) => l.spec.way === 'own-relay' && l.spec.primary);
      this.emit(p ? { t, type: 'primary-failed', path: p.spec.id, reason } : { t, type: 'primary-failed', reason });
      // Owed a `primary-back` only if the failure took the data off it.
      if (p && this.selected === p.spec.id) this.primaryOwed = true;
    }
    this.primaryFailing = failing;

    const i = choose(cands);
    if (i === null || cands[i]!.current) return;
    const to = open[i]!;
    const from = this.selected;
    const prev = from === null ? undefined : open.findIndex((l) => l.spec.id === from);
    let reason: SimEvent['reason'];
    if (from !== null) {
      if (prev === undefined || prev < 0) reason = 'closed';
      else if (cands[prev]!.stale) reason = 'stale';
      else if (cands[prev]!.primary && !cands[prev]!.healthy) reason = 'loss';
    }
    this.selected = to.spec.id;
    this.emit({ t, type: 'switch', from, to: to.spec.id, ...(reason ? { reason } : {}) });
    // The primary takes the data back after a failure (not after merely being reopened).
    if (cands[i]!.primary && this.primaryOwed) this.emit({ t, type: 'primary-back', path: to.spec.id });
    if (cands[i]!.primary) this.primaryOwed = false;
  }

  /** host.rs `watch_path`: pause while a public relay is the selected path; end after 10 s. */
  private watchPath(): void {
    const t = this.t;
    const cur = this.selected === null ? undefined : this.live(this.selected);
    const isPublic = !!cur && cur.open && cur.spec.way === 'public-relay';
    if (isPublic && this.pausedSince === null) {
      this.pausedSince = t;
      this.emit({ t, type: 'paused', path: cur.spec.id });
    } else if (isPublic && this.pausedSince !== null && t - this.pausedSince > PAUSE_LIMIT_MS) {
      this.ended = true;
      for (const l of this.lives) l.open = false;
      this.selected = null;
      this.emit({ t, type: 'ended' });
    } else if (!isPublic && this.pausedSince !== null) {
      this.pausedSince = null;
      this.emit(this.selected ? { t, type: 'resumed', path: this.selected } : { t, type: 'resumed' });
    }
  }

  // --- exposed state ----------------------------------------------------------------------

  private refresh(): void {
    const t = this.t;
    const st = this.st;
    st.t = t;
    const cur = this.selected === null ? undefined : this.live(this.selected);
    const carrying = cur && cur.open ? cur : undefined;
    st.carrying = carrying ? carrying.spec.id : null;
    st.ended = this.ended;
    st.paused = this.pausedSince !== null && !this.ended;
    st.pausedMs = st.paused ? t - this.pausedSince! : 0;
    const paths: PathState[] = [];
    for (const l of this.lives) {
      const s = l.st;
      s.open = l.open;
      s.cut = l.cut;
      s.stale = l.open && t - l.lastRx >= STALE_AFTER_SESSION_MS;
      s.rttMs = l.srtt;
      s.transport = l.open ? this.transport(l) : null;
      s.carrying = l === carrying;
      if (!l.open) s.healthy = false;
      paths.push(s);
    }
    st.paths = paths;
    st.stalled = !!carrying && carrying.st.stale;
  }
}
