// Line-by-line port of `clearly_better()`, `relay_beats_direct()` and `choose()` from
// crates/rc-proto/src/select.rs at v0.5.7 (facts N11-N13, N20). Keep it in step with the
// source: the network section's caption says so.

import { DIRECT_TO_RELAY_MIN_S, DIRECT_TO_RELAY_SHARE, SWITCH_MIN_S, SWITCH_SHARE } from './constants.ts';

export type Way = 'direct' | 'own-relay' | 'public-relay';

/** One open path as the choice sees it (select.rs `Candidate`). */
export interface Candidate {
  way: Way;
  /** Round trip with loss counted in, in seconds: lower is better. */
  score: number;
  current: boolean;
  /** Received nothing for `STALE_AFTER` (`STALE_AFTER_SESSION` in a session). */
  stale: boolean;
  /** Through the primary relay. */
  primary: boolean;
  /** Not stale and loss below `PRIMARY_BAD_LOSS`. */
  healthy: boolean;
  /** For the primary: no failure of it seen for `PRIMARY_BACK_AFTER`. */
  settled: boolean;
}

/** `Candidate::new`. */
export function candidate(way: Way, scoreSeconds: number, current: boolean): Candidate {
  return { way, score: scoreSeconds, current, stale: false, primary: false, healthy: true, settled: true };
}

/** Whether `a` is clearly better than `b` (`clearly_better`). */
export function clearlyBetter(a: number, b: number): boolean {
  return a + Math.max(b * SWITCH_SHARE, SWITCH_MIN_S) < b;
}

/** Whether relay score `a` is good enough to leave the current direct path `b` (`relay_beats_direct`). */
export function relayBeatsDirect(a: number, b: number): boolean {
  return a + Math.max(b * DIRECT_TO_RELAY_SHARE, DIRECT_TO_RELAY_MIN_S) < b;
}

/** Rust `f64::total_cmp` for the values a score can take (no NaN handling needed beyond order). */
function totalCmp(a: number, b: number): number {
  if (a < b) return -1;
  if (a > b) return 1;
  // -0.0 sorts before +0.0 in total_cmp.
  if (a === 0 && b === 0) return Object.is(a, -0) === Object.is(b, -0) ? 0 : Object.is(a, -0) ? -1 : 1;
  return 0;
}

/** The path to carry the data (`choose`): an index into `c`, or null for none. */
export function choose(c: readonly Candidate[]): number | null {
  const pickFrom = (keep: (x: Candidate) => boolean): number[] => {
    const out: number[] = [];
    for (let i = 0; i < c.length; i++) if (keep(c[i]!)) out.push(i);
    return out;
  };
  // Live, not public, and not a primary that failed (or did so lately and carries nothing
  // now); else less picky.
  let pool = pickFrom(
    (x) => x.way !== 'public-relay' && !x.stale && !(x.primary && (!x.healthy || (!x.settled && !x.current))),
  );
  if (pool.length === 0) pool = pickFrom((x) => x.way !== 'public-relay' && !x.stale);
  if (pool.length === 0) pool = pickFrom((x) => x.way !== 'public-relay');
  if (pool.length === 0) pool = c.map((_, i) => i);

  // `Iterator::min_by`: the first of several equal minima wins.
  const lowest = (ix: readonly number[]): number | null => {
    let best: number | null = null;
    for (const i of ix) if (best === null || totalCmp(c[i]!.score, c[best]!.score) < 0) best = i;
    return best;
  };

  let pick = lowest(pool);
  if (pick === null) return null;
  if (c[pick]!.way !== 'direct') {
    const d = lowest(pool.filter((i) => c[i]!.way === 'direct'));
    if (d !== null && !clearlyBetter(c[pick]!.score, c[d]!.score)) pick = d;
  }
  const cur = pool.find((i) => c[i]!.current);
  if (cur !== undefined) {
    const toDirect =
      c[pick]!.way === 'direct' && c[cur]!.way !== 'direct' && !clearlyBetter(c[cur]!.score, c[pick]!.score);
    const better =
      c[cur]!.way === 'direct' && c[pick]!.way !== 'direct'
        ? relayBeatsDirect(c[pick]!.score, c[cur]!.score)
        : clearlyBetter(c[pick]!.score, c[cur]!.score);
    if (!better && !toDirect) pick = cur;
  }
  // A relay carries the data: the primary one while it works.
  if (c[pick]!.way === 'own-relay') {
    const p = pool.find((i) => c[i]!.primary && c[i]!.healthy && (c[i]!.current || c[i]!.settled));
    if (p !== undefined) pick = p;
  }
  return pick;
}
