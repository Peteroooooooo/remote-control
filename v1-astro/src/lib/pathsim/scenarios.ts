// Scenarios for the Path Lab (network, DESIGN.md 3.7) and the Failover Lab (relay, 3.8).
//
// The seven rows are the README connectivity matrix (facts 3.1). Path RTTs are illustrative
// (the labs tag them `示意` / illustrative), not product numbers.

import type { PathId, PathSpec, Scenario } from './engine.ts';

export type NetKind = 'home' | 'public' | 'ipv6' | 'sym' | 'vlan' | 'udp';
export type RowId = 1 | 2 | 3 | 4 | 5 | 6 | 7;

/** Illustrative round trips in ms (DESIGN.md 3.7). relay-a is the primary relay. */
export const ILLUSTRATIVE_RTT: Record<PathId, { udp: number; tcp?: number }> = {
  lan: { udp: 2 },
  ipv6: { udp: 18 },
  punch: { udp: 22 },
  vlan: { udp: 24 },
  relayA: { udp: 38, tcp: 44 },
  relayB: { udp: 52, tcp: 58 },
  public: { udp: 160 },
};

/** The spec of one lab path with its illustrative RTTs (also used by `addPath`). */
export function specFor(id: PathId): PathSpec {
  const rtt = ILLUSTRATIVE_RTT[id];
  const tcp = rtt.tcp ?? rtt.udp;
  switch (id) {
    case 'relayA':
      return { id, way: 'own-relay', rttMs: rtt.udp, tcpRttMs: tcp, primary: true, udpFastPath: true };
    case 'relayB':
      return { id, way: 'own-relay', rttMs: rtt.udp, tcpRttMs: tcp, udpFastPath: true };
    case 'public':
      // Public iroh relays run over HTTPS (TCP); they only carry data when nothing else is open.
      return { id, way: 'public-relay', rttMs: rtt.udp };
    default:
      return { id, way: 'direct', rttMs: rtt.udp, reopensOnPunch: true };
  }
}

const ROW_DIRECT: Record<RowId, PathId | null> = { 1: 'lan', 2: 'ipv6', 3: 'punch', 4: 'punch', 5: 'vlan', 6: null, 7: null };

/** The scenario of one README matrix row; `relays` adds relay-a (primary) and relay-b. */
export function scenarioForRow(row: RowId, relays: boolean): Scenario {
  const direct = ROW_DIRECT[row];
  const paths: PathSpec[] = [];
  if (direct) paths.push(specFor(direct));
  if (relays) paths.push(specFor('relayA'), specFor('relayB'));
  paths.push(specFor('public'));
  const s: Scenario = { id: `row${row}${relays ? '-relays' : ''}`, paths };
  if (row === 6) s.failedPunch = true;
  if (row === 7) s.udpBlocked = true;
  return s;
}

/** No README row: only the public node, exchanging addresses (the lab draws no data). */
const UNLISTED: Scenario = { id: 'unlisted', paths: [specFor('public')] };

/**
 * Resolves two network kinds to a README row, first match wins (DESIGN.md 3.7):
 * sameLan → 1; either udp → 7; either public → 3; both ipv6 → 2; both vlan → 5;
 * both home → 4; both sym → 6; anything else → unlisted.
 */
export function scenarioFor(
  a: NetKind,
  b: NetKind,
  opts: { sameLan: boolean; relays: boolean },
): { row: RowId | 'unlisted'; scenario: Scenario } {
  const either = (k: NetKind) => a === k || b === k;
  const both = (k: NetKind) => a === k && b === k;
  let row: RowId | null = null;
  if (opts.sameLan) row = 1;
  else if (either('udp')) row = 7;
  else if (either('public')) row = 3;
  else if (both('ipv6')) row = 2;
  else if (both('vlan')) row = 5;
  else if (both('home')) row = 4;
  else if (both('sym')) row = 6;
  if (row === null) return { row: 'unlisted', scenario: { ...UNLISTED, paths: UNLISTED.paths.map((p) => ({ ...p })) } };
  return { row, scenario: scenarioForRow(row, opts.relays) };
}

/**
 * The relay section's Failover Lab: two strict campus networks (hole punching fails),
 * relay-a primary 38 ms (TCP 44), relay-b 52 ms (TCP 58), the public node 160 ms. The
 * "hole punch succeeds" toggle adds `specFor('punch')` with `addPath`.
 */
export const RELAY_LAB: Scenario = {
  id: 'relay-lab',
  paths: [specFor('relayA'), specFor('relayB'), specFor('public')],
  failedPunch: true,
};
