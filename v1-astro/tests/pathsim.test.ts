// Path simulator tests (DESIGN.md 4.4): the Rust tests of select.rs at v0.5.7 ported with the
// same values and assertions (the seven `choose` tests and the loss-decay test; the duplicate
// four-tuple merge has no counterpart in the lab), then the engine scenarios.
// Run: node --test tests/pathsim.test.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { type Candidate, type Way, candidate, choose, clearlyBetter, relayBeatsDirect } from '../src/lib/pathsim/select.ts';
import { PathSim, newTrack, recordTrack, type PathId, type Scenario, type SimEvent } from '../src/lib/pathsim/engine.ts';
import { RELAY_LAB, ILLUSTRATIVE_RTT, scenarioFor, scenarioForRow, specFor } from '../src/lib/pathsim/scenarios.ts';
import { layout, project, samplePath, cameraFit } from '../src/lib/pathsim/topology.ts';
import {
  HOLEPUNCH_RETRY_MS,
  PAUSE_CHECK_MS,
  PAUSE_LIMIT_MS,
  PRIMARY_BACK_AFTER_MS,
  RESELECT_INTERVAL_MS,
  SIM_STEP_MS,
  UDP_DEAD_AFTER_MS,
} from '../src/lib/pathsim/constants.ts';

// --- 1. select.rs `mod tests`, line for line ------------------------------------------------

const Direct: Way = 'direct';
const OwnRelay: Way = 'own-relay';
const PublicRelay: Way = 'public-relay';
const c = (way: Way, ms: number, current: boolean): Candidate => candidate(way, ms / 1000, current);
const p = (ms: number, current: boolean, healthy: boolean, settled: boolean): Candidate => ({
  ...c(OwnRelay, ms, current),
  primary: true,
  healthy,
  settled,
});

test('select.rs: the_better_path_wins_whatever_its_kind', () => {
  const slowDirect = [c(OwnRelay, 200.0, true), c(Direct, 2980.0, false)];
  assert.equal(choose(slowDirect), 0, 'a 3 s direct path does not beat a 200 ms relay');
  const fastDirect = [c(OwnRelay, 200.0, true), c(Direct, 60.0, false)];
  assert.equal(choose(fastDirect), 1);
  const fromSlowDirect = [c(Direct, 2980.0, true), c(OwnRelay, 200.0, false)];
  assert.equal(choose(fromSlowDirect), 1, 'leaves a direct path that turned slow');
});

test('select.rs: about_as_good_goes_direct_and_otherwise_stays', () => {
  const close = [c(OwnRelay, 200.0, true), c(Direct, 210.0, false)];
  assert.equal(choose(close), 1, 'about as good: direct, which costs the relay nothing');
  const stay = [c(Direct, 200.0, true), c(OwnRelay, 190.0, false)];
  assert.equal(choose(stay), 0, '10 ms less is not clearly better');
  const twoDirect = [c(Direct, 100.0, true), c(Direct, 96.0, false)];
  assert.equal(choose(twoDirect), 0, 'no flapping between direct paths');
  const first = [c(OwnRelay, 200.0, false), c(Direct, 205.0, false)];
  assert.equal(choose(first), 1);
});

test('select.rs: a_loaded_direct_path_is_not_left_for_a_slightly_faster_relay', () => {
  const wifi = [c(Direct, 18.0, true), c(OwnRelay, 2.0, false)];
  assert.equal(choose(wifi), 0, 'Wi-Fi jitter on the direct path is not a reason to leave it');
  const bad = [c(Direct, 80.0, true), c(OwnRelay, 2.0, false)];
  assert.equal(choose(bad), 1, 'a direct path that really turned slow is left');
  const back = [c(OwnRelay, 20.0, true), c(Direct, 18.0, false)];
  assert.equal(choose(back), 1, 'about as good: back to direct');
});

test('select.rs: a_public_relay_only_while_nothing_else_is_open', () => {
  const only = [c(PublicRelay, 300.0, true)];
  assert.equal(choose(only), 0);
  const slowerOwn = [c(PublicRelay, 150.0, true), c(OwnRelay, 400.0, false)];
  assert.equal(choose(slowerOwn), 1);
  assert.equal(choose([]), null);
});

test('select.rs: without_a_primary_the_best_relay_wins', () => {
  let v = [c(OwnRelay, 200.0, true), c(OwnRelay, 60.0, false)];
  assert.equal(choose(v), 1, 'a clearly faster relay takes over mid-session');
  v = [c(OwnRelay, 100.0, true), c(OwnRelay, 95.0, false)];
  assert.equal(choose(v), 0, 'no flapping between about equal relays');
});

test('select.rs: a_dead_path_loses_to_a_live_one', () => {
  const dead: Candidate = { ...c(Direct, 3.0, true), stale: true };
  assert.equal(choose([dead, c(OwnRelay, 120.0, false)]), 1);
  assert.equal(choose([dead]), 0, 'still taken when nothing else is open');
});

test('select.rs: the_primary_relay_carries_the_data_while_it_works', () => {
  let v = [c(OwnRelay, 40.0, true), p(200.0, false, true, true)];
  assert.equal(choose(v), 1, 'the primary even though slower');
  v = [p(200.0, true, true, false), c(OwnRelay, 40.0, false)];
  assert.equal(choose(v), 0, 'stays on the primary');
  v = [p(200.0, true, false, false), c(OwnRelay, 400.0, false)];
  assert.equal(choose(v), 1, 'a failed primary rolls to another relay');
  v = [c(OwnRelay, 400.0, true), p(200.0, false, true, false)];
  assert.equal(choose(v), 0, 'back only after working for a while');
  v = [c(OwnRelay, 400.0, true), p(200.0, false, true, true)];
  assert.equal(choose(v), 1, 'then back');
  v = [p(200.0, true, true, true), c(Direct, 5.0, false)];
  assert.equal(choose(v), 1, 'a direct path still wins');
  v = [p(200.0, true, false, false)];
  assert.equal(choose(v), 0, 'a failed primary that is all there is');
});

test('select.rs: sparse_pings_decay_loss_instead_of_ping_ponging_at_5s', () => {
  const t0 = 0;
  const tr = newTrack(t0, 0);
  // Active traffic observes 25% loss over 100 packets.
  recordTrack(tr, t0, 0, 0, 0);
  const [loss] = recordTrack(tr, t0 + 1000, 100, 25, 75);
  assert.ok(Math.abs(loss - 0.25) < 1e-6);
  // Traffic switches away; the path only sends 2 pings/s (< 20 packets in 4 s).
  let sent = 100;
  let rx = 75;
  for (let sec = 2; sec <= 6; sec++) {
    sent += 2;
    rx += 2;
    const [l] = recordTrack(tr, t0 + sec * 1000, sent, 25, rx);
    // 5 s after leaving the lossy path the remembered loss is still substantial (~0.198), not 0.
    if (sec === 6) assert.ok(l > 0.15, `loss decayed too fast after 5 s: ${l}`);
  }
  // After 45 s of clean pings (3 half-lives) the loss has decayed below 4%.
  const [later] = recordTrack(tr, t0 + 46_000, sent + 2, 25, rx + 2);
  assert.ok(later < 0.04, `loss should eventually decay to let a recovered path retry: ${later}`);
});

test('relayBeatsDirect: 35 % of the direct score and at least 30 ms', () => {
  assert.equal(relayBeatsDirect(0.002, 0.018), false);
  assert.equal(relayBeatsDirect(0.002, 0.08), true);
  assert.equal(relayBeatsDirect(0.129, 0.2), true);
  assert.equal(relayBeatsDirect(0.131, 0.2), false);
});

test('clearlyBetter: 10 % of the other score and at least 5 ms', () => {
  assert.equal(clearlyBetter(0.0449, 0.05), true);
  assert.equal(clearlyBetter(0.045, 0.05), false);
  assert.equal(clearlyBetter(0.179, 0.2), true);
  assert.equal(clearlyBetter(0.181, 0.2), false);
});

// --- helpers ------------------------------------------------------------------------------

/** Runs the sim step by step until `until` (ms), collecting events; `at` runs actions. */
function run(sim: PathSim, until: number, at: Record<number, (s: PathSim) => void> = {}, onStep?: (s: PathSim) => void): SimEvent[] {
  const events: SimEvent[] = [];
  at[sim.state.t]?.(sim);
  while (sim.state.t < until) {
    events.push(...sim.advance(SIM_STEP_MS));
    at[sim.state.t]?.(sim);
    onStep?.(sim);
  }
  events.push(...sim.advance(0));
  return events;
}

const switchesTo = (ev: SimEvent[], to: PathId) => ev.filter((e) => e.type === 'switch' && e.to === to);

// --- engine scenarios ---------------------------------------------------------------------

test('starts as DESIGN.md says: row 4 with relays on the hole-punched path, relay lab on relay-a', () => {
  const row4 = new PathSim(scenarioForRow(4, true));
  assert.equal(row4.state.t, 0);
  assert.equal(row4.state.carrying, 'punch');
  assert.equal(row4.state.paused, false);
  const punch = row4.state.paths.find((x) => x.id === 'punch')!;
  assert.equal(Math.round(punch.rttMs), 22);
  const lab = new PathSim(RELAY_LAB);
  assert.equal(lab.state.carrying, 'relayA');
  assert.deepEqual(
    lab.state.paths.map((x) => [x.id, x.transport]),
    [['relayA', 'udp'], ['relayB', 'udp'], ['public', 'tcp']],
  );
});

test('2. unplugging the carrying primary relay moves the data to relay-b within [1500, 2600] ms', () => {
  const sim = new PathSim(RELAY_LAB);
  sim.cut('relayA');
  const ev = run(sim, 4000);
  const sw = switchesTo(ev, 'relayB');
  assert.equal(sw.length, 1);
  assert.ok(sw[0]!.t >= 1500 && sw[0]!.t <= 2600, `switch at ${sw[0]!.t}`);
  assert.equal(sw[0]!.from, 'relayA');
  const stale = ev.find((e) => e.type === 'stale' && e.path === 'relayA');
  assert.equal(stale?.t, 1500, 'the picture marks relay-a stale after 1.5 s');
  assert.ok(ev.some((e) => e.type === 'primary-failed' && e.path === 'relayA'));
});

test('2b. a cut between reselects is noticed at the next reselect after 1.5 s (2.0 to 3.0 s)', () => {
  for (const at of [100, 500, 990]) {
    const sim = new PathSim(RELAY_LAB);
    const ev = run(sim, 6000, { [at]: (s) => s.cut('relayA') });
    const sw = switchesTo(ev, 'relayB')[0]!;
    assert.ok(sw.t - at >= 2000 && sw.t - at < 3000, `cut at ${at}, switch at ${sw.t}`);
    assert.equal(sw.t % RESELECT_INTERVAL_MS, 0);
  }
});

test('3. 30 % loss on the carrying primary switches at t in [2667, 3700] ms', () => {
  const sim = new PathSim(RELAY_LAB);
  sim.setLoss('relayA', 0.3);
  const ev = run(sim, 5000);
  const sw = switchesTo(ev, 'relayB');
  assert.equal(sw.length, 1);
  assert.ok(sw[0]!.t >= 2667 && sw[0]!.t <= 3700, `switch at ${sw[0]!.t}`);
  assert.equal(sw[0]!.reason, 'loss');
  assert.ok(ev.some((e) => e.type === 'primary-failed' && e.reason === 'loss'));
});

test('4. after the loss stops, the primary takes the data back 30 s after its last unhealthy sample', () => {
  const sim = new PathSim(RELAY_LAB);
  sim.setLoss('relayA', 0.3);
  let lastBad = -Infinity;
  const ev = run(sim, 60_000, { 5000: (s) => s.setLoss('relayA', 0) }, (s) => {
    if (s.state.t % RESELECT_INTERVAL_MS !== 0) return;
    const a = s.state.paths.find((x) => x.id === 'relayA')!;
    if (a.open && !a.healthy) lastBad = s.state.t;
  });
  const back = switchesTo(ev, 'relayA');
  assert.equal(back.length, 1);
  assert.ok(Number.isFinite(lastBad));
  assert.ok(back[0]!.t - lastBad >= PRIMARY_BACK_AFTER_MS, `back at ${back[0]!.t}, last unhealthy ${lastBad}`);
  assert.ok(back[0]!.t - lastBad <= PRIMARY_BACK_AFTER_MS + RESELECT_INTERVAL_MS);
  assert.ok(ev.some((e) => e.type === 'primary-back' && e.t === back[0]!.t));
});

test('4b. loss that never stops: probes keep the primary failed, so the data stays on relay-b (v0.5.7 loss decay)', () => {
  const sim = new PathSim(RELAY_LAB);
  sim.setLoss('relayA', 0.3);
  const ev = run(sim, 120_000);
  assert.equal(switchesTo(ev, 'relayA').length, 0);
  assert.equal(switchesTo(ev, 'relayB').length, 1);
  assert.equal(sim.state.carrying, 'relayB');
});

test('5. only the public path: paused at once, ended after 10 s', () => {
  const sim = new PathSim(scenarioForRow(6, false));
  assert.equal(sim.state.carrying, 'public');
  assert.equal(sim.state.paused, true);
  const ev = run(sim, 12_000);
  const paused = ev.find((e) => e.type === 'paused');
  assert.equal(paused?.t, 0);
  const ended = ev.find((e) => e.type === 'ended');
  assert.ok(ended, 'session ended');
  // host.rs ends the session at the first 100 ms check where the pause is *longer* than 10 s.
  assert.ok(ended.t >= PAUSE_LIMIT_MS && ended.t <= PAUSE_LIMIT_MS + PAUSE_CHECK_MS, `ended at ${ended.t}`);
  assert.equal(sim.state.ended, true);
  assert.equal(sim.state.carrying, null);
});

test('5b. a path that returns within 10 s resumes the picture', () => {
  const sim = new PathSim(scenarioForRow(6, false));
  const ev = run(sim, 12_000, { 3000: (s) => s.addPath(specFor('relayA')) });
  const resumed = ev.find((e) => e.type === 'resumed');
  assert.ok(resumed && resumed.t >= 3000 && resumed.t <= 3000 + PAUSE_CHECK_MS, `resumed at ${resumed?.t}`);
  assert.equal(resumed.path, 'relayA');
  assert.ok(!ev.some((e) => e.type === 'ended'));
  assert.equal(sim.state.paused, false);
  assert.equal(sim.state.pausedMs, 0);
});

test('5c. pausedMs counts the countdown', () => {
  const sim = new PathSim(scenarioForRow(6, false));
  sim.advance(4000);
  assert.equal(sim.state.pausedMs, 4000);
});

test('6. cutting the hole-punched path: relay-a within 2.6 s, back at the next 5 s retry after restore', () => {
  const sim = new PathSim(scenarioForRow(4, true));
  sim.cut('punch');
  const ev = run(sim, 15_000, { 4000: (s) => s.restore('punch') });
  const toRelay = switchesTo(ev, 'relayA');
  assert.equal(toRelay.length, 1);
  assert.ok(toRelay[0]!.t <= 2600, `relay-a at ${toRelay[0]!.t}`);
  const retries = ev.filter((e) => e.type === 'punch-retry').map((e) => e.t);
  assert.ok(retries.length >= 2);
  for (let i = 1; i < retries.length; i++) assert.equal(retries[i]! - retries[i - 1]!, HOLEPUNCH_RETRY_MS);
  const nextRetry = retries.find((t) => t >= 4000)!;
  const reopened = ev.find((e) => e.type === 'reopened' && e.path === 'punch');
  assert.equal(reopened?.t, nextRetry);
  const back = switchesTo(ev, 'punch');
  assert.equal(back.length, 1);
  assert.equal(back[0]!.t, nextRetry);
  assert.equal(sim.state.carrying, 'punch');
});

test('6b. a cut direct path stays closed while still cut', () => {
  const sim = new PathSim(scenarioForRow(4, true));
  sim.cut('punch');
  const ev = run(sim, 20_000);
  assert.ok(!ev.some((e) => e.type === 'reopened'));
  assert.equal(sim.state.carrying, 'relayA');
});

test('7. UDP blocked: the relay UDP fast path falls back to TCP 2.5 s after the block', () => {
  for (const at of [0, 300]) {
    const sim = new PathSim(RELAY_LAB);
    const ev = run(sim, 9000, { [at]: (s) => s.setUdpBlocked(true) });
    const dead = ev.find((e) => e.type === 'udp-dead' && e.path === 'relayA');
    assert.ok(dead, 'udp-dead');
    assert.ok(Math.abs(dead.t - at - UDP_DEAD_AFTER_MS) <= SIM_STEP_MS, `block at ${at}, TCP at ${dead.t}`);
    const a = sim.state.paths.find((x) => x.id === 'relayA')!;
    assert.equal(a.transport, 'tcp');
    assert.equal(Math.round(a.rttMs), ILLUSTRATIVE_RTT.relayA.tcp);
    if (at === 300) {
      assert.equal(sim.state.carrying, 'relayA');
      continue;
    }
    // Blocked at 0, both relay paths close before the TCP fallback, so the primary counts as
    // lost (v0.5.7 knows the remote without a relay path): relay-b carries until relay-a has
    // been back for 30 s.
    assert.ok(ev.some((e) => e.type === 'primary-failed' && e.reason === 'closed'));
    assert.equal(sim.state.carrying, 'relayB');
    const later = run(sim, 9000 + PRIMARY_BACK_AFTER_MS);
    const back = switchesTo(later, 'relayA');
    assert.equal(back.length, 1);
    assert.ok(later.some((e) => e.type === 'primary-back' && e.t === back[0]!.t));
    assert.equal(sim.state.carrying, 'relayA');
  }
});

test('7b. UDP back: a re-probe (100 ms doubling to 5 s) returns relays to UDP', () => {
  const sim = new PathSim(RELAY_LAB);
  const ev = run(sim, 12_000, { 300: (s) => s.setUdpBlocked(true), 8000: (s) => s.setUdpBlocked(false) });
  // Probes after the fallback at 2800: +0, +100, +300, +700, +1500, +3100, +6300 (= 9100).
  const back = ev.find((e) => e.type === 'udp-back' && e.path === 'relayA');
  assert.equal(back?.t, 9100);
  assert.equal(sim.state.paths.find((x) => x.id === 'relayA')!.transport, 'udp');
});

test('7c. row 7 (UDP blocked from the start): no direct path, relays on TCP', () => {
  const sim = new PathSim(scenarioForRow(7, true));
  assert.equal(sim.state.carrying, 'relayA');
  for (const x of sim.state.paths) assert.equal(x.transport, 'tcp');
});

test('8. a 210 ms direct path beats a 200 ms current relay; a 2980 ms direct path does not', () => {
  const base: Scenario = { id: 't8', paths: [{ id: 'relayA', way: 'own-relay', rttMs: 200 }, specFor('public')] };
  const near = new PathSim(base);
  assert.equal(near.state.carrying, 'relayA');
  near.addPath({ id: 'punch', way: 'direct', rttMs: 210 });
  near.advance(3000);
  assert.equal(near.state.carrying, 'punch');
  const far = new PathSim(base);
  far.addPath({ id: 'punch', way: 'direct', rttMs: 2980 });
  far.advance(3000);
  assert.equal(far.state.carrying, 'relayA');
});

test('the public node never carries data while another path is open', () => {
  const sim = new PathSim(scenarioForRow(4, false));
  run(sim, 10_000, {}, (s) => {
    const open = s.state.paths.filter((x) => x.open && x.id !== 'public');
    if (open.length && s.state.carrying === 'public') {
      // Allowed only while every other open path is stale in the selector's eyes; not here.
      assert.fail(`public carries at ${s.state.t}`);
    }
  });
});

test('deterministic: same seed, same events; reset() replays', () => {
  const a = new PathSim(RELAY_LAB, { seed: 7 });
  const b = new PathSim(RELAY_LAB, { seed: 7 });
  a.setLoss('relayA', 0.3);
  b.setLoss('relayA', 0.3);
  const ea = run(a, 8000);
  const eb = run(b, 8000);
  assert.deepEqual(ea, eb);
  a.addPath(specFor('punch'));
  a.reset();
  assert.equal(a.state.t, 0);
  assert.equal(a.state.carrying, 'relayA');
  assert.equal(a.state.paths.length, 3, 'reset returns to the scenario without added paths');
  a.setLoss('relayA', 0.3);
  assert.deepEqual(run(a, 8000), ea);
});

test('advance carries sub-step remainders', () => {
  const sim = new PathSim(RELAY_LAB);
  for (let i = 0; i < 60; i++) sim.advance(1000 / 60);
  assert.equal(sim.state.t, 1000);
});

test('sample() reports open paths only', () => {
  const sim = new PathSim(scenarioForRow(4, true));
  const s = sim.sample();
  assert.deepEqual(Object.keys(s.scoresMs).sort(), ['public', 'punch', 'relayA', 'relayB']);
  assert.equal(s.carrying, 'punch');
  assert.equal(s.stalled, false);
});

// --- scenarios ----------------------------------------------------------------------------

test('scenarioFor: first match wins (DESIGN.md 3.7)', () => {
  const r = (a: Parameters<typeof scenarioFor>[0], b: Parameters<typeof scenarioFor>[1], sameLan = false) =>
    scenarioFor(a, b, { sameLan, relays: false }).row;
  assert.equal(r('sym', 'udp', true), 1);
  assert.equal(r('udp', 'public'), 7);
  assert.equal(r('public', 'sym'), 3);
  assert.equal(r('ipv6', 'ipv6'), 2);
  assert.equal(r('vlan', 'vlan'), 5);
  assert.equal(r('home', 'home'), 4);
  assert.equal(r('sym', 'sym'), 6);
  assert.equal(r('home', 'sym'), 'unlisted');
  assert.equal(r('ipv6', 'home'), 'unlisted');
  const un = scenarioFor('home', 'vlan', { sameLan: false, relays: true }).scenario;
  assert.deepEqual(un.paths.map((x) => x.id), ['public']);
});

test('scenarioForRow: row paths and relays', () => {
  const ids = (row: 1 | 2 | 3 | 4 | 5 | 6 | 7, relays: boolean) => scenarioForRow(row, relays).paths.map((x) => x.id);
  assert.deepEqual(ids(1, false), ['lan', 'public']);
  assert.deepEqual(ids(2, false), ['ipv6', 'public']);
  assert.deepEqual(ids(3, false), ['punch', 'public']);
  assert.deepEqual(ids(4, true), ['punch', 'relayA', 'relayB', 'public']);
  assert.deepEqual(ids(5, false), ['vlan', 'public']);
  assert.deepEqual(ids(6, false), ['public']);
  assert.equal(scenarioForRow(6, false).failedPunch, true);
  assert.deepEqual(ids(7, true), ['relayA', 'relayB', 'public']);
  assert.equal(scenarioForRow(7, true).udpBlocked, true);
  const a = scenarioForRow(1, true).paths.find((x) => x.id === 'relayA')!;
  assert.equal(a.primary, true);
  assert.equal(a.rttMs, 38);
  assert.equal(a.tcpRttMs, 44);
});

// --- topology -----------------------------------------------------------------------------

test('topology: paths start at This PC and end at the other PC, 128 samples by default', () => {
  for (const o of ['landscape', 'portrait'] as const) {
    const l = layout(o);
    for (const id of ['lan', 'punch', 'ipv6', 'vlan', 'relayA', 'relayB', 'public'] as const) {
      const s = samplePath(o, id);
      assert.equal(s.length, 128);
      assert.deepEqual(s[0], l.nodes.local);
      assert.deepEqual(s[127], l.nodes.remote);
      // Evenly spaced by arc length (within 5 %).
      const d = s.slice(1).map((q, i) => Math.hypot(q.x - s[i]!.x, q.y - s[i]!.y, q.z - s[i]!.z));
      const mean = d.reduce((x, y) => x + y, 0) / d.length;
      for (const x of d) assert.ok(Math.abs(x - mean) / mean < 0.05, `${o} ${id} spacing`);
    }
    // Relay paths pass through their relay node.
    const ra = samplePath(o, 'relayA', 257);
    const near = Math.min(...ra.map((q) => Math.hypot(q.x - l.nodes.relayA.x, q.y - l.nodes.relayA.y, q.z - l.nodes.relayA.z)));
    assert.ok(near < 0.1);
  }
});

test('topology: project() fits everything inside the view; landscape is left to right, portrait bottom to top', () => {
  const land = { width: 800, height: 480, o: 'landscape' as const };
  const port = { width: 390, height: 560, o: 'portrait' as const };
  for (const view of [land, port]) {
    const l = layout(view.o);
    for (const q of Object.values(l.nodes)) {
      const s = project(q, view);
      assert.ok(s.x >= 0 && s.x <= view.width && s.y >= 0 && s.y <= view.height, `${view.o} node off view`);
    }
    const f = cameraFit(view);
    assert.ok(f.right > f.left && f.top > f.bottom && f.scale > 0);
  }
  const ll = layout('landscape');
  assert.ok(project(ll.nodes.local, land).x < project(ll.nodes.remote, land).x);
  assert.ok(Math.abs(project(ll.nodes.local, land).y - project(ll.nodes.remote, land).y) < 1e-9);
  assert.ok(project(ll.nodes.public, land).y < project(ll.nodes.local, land).y, 'public above');
  const lp = layout('portrait');
  assert.ok(project(lp.nodes.local, port).y > project(lp.nodes.remote, port).y, 'This PC at the bottom');
  // layout() returns copies.
  ll.nodes.local.x = 99;
  assert.notEqual(layout('landscape').nodes.local.x, 99);
});
