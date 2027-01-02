// Path Lab topology (DESIGN.md 3.7): node positions and path curves in world units for
// landscape and portrait, Catmull-Rom sampling, and the projection shared by the build-time
// SVG poster and the WebGL camera, so the canvas lands exactly on the poster.
//
// World frame: x to the right, y up, z toward the viewer. The camera is orthographic,
// looks along the main axis's normal from the isometric elevation (35.264°, the angle whose
// tangent is 1/√2) with azimuth 0, so the local-remote axis stays level in landscape.
// For three.js: `OrthographicCamera`, position = target + (0, sin E, cos E) · d, `up` = +y,
// `lookAt(target)`, frustum from `cameraFit()`.
//
// Paths run from This PC (`local`) to the other PC (`remote`): sample index 0 is at This PC,
// so video shards travel from the last sample toward the first.

import type { PathId } from './engine.ts';

export type NodeId = 'local' | 'remote' | 'natL' | 'natR' | 'public' | 'relayA' | 'relayB' | 'firewall';
export type Orientation = 'landscape' | 'portrait';
export interface Vec3 {
  x: number;
  y: number;
  z: number;
}

/** Camera elevation: atan(1/√2), the isometric angle. */
export const ISO_ELEVATION = Math.atan(1 / Math.SQRT2);
const SIN_E = Math.sin(ISO_ELEVATION);
const COS_E = Math.cos(ISO_ELEVATION);

const v = (x: number, y: number, z: number): Vec3 => ({ x, y, z });

type Layout = { nodes: Record<NodeId, Vec3>; paths: Record<PathId, Vec3[]> };

function build(o: Orientation): Layout {
  if (o === 'landscape') {
    // This PC left, laptop right; relays behind the centre, the public node above it.
    const n: Record<NodeId, Vec3> = {
      local: v(-7, 0, 0),
      remote: v(7, 0, 0),
      natL: v(-4.6, 0, 0),
      natR: v(4.6, 0, 0),
      firewall: v(-5.8, 0, 0),
      public: v(0, 4.8, -1.6),
      relayA: v(0, 0, -3.4),
      relayB: v(0, 0, -6.2),
    };
    return {
      nodes: n,
      paths: {
        lan: [n.local, v(0, 0, 1.6), n.remote],
        ipv6: [n.local, v(0, 1.0, 2.2), n.remote],
        punch: [n.local, n.natL, n.natR, n.remote],
        vlan: [n.local, v(0, 0, 0), n.remote],
        relayA: [n.local, n.relayA, n.remote],
        relayB: [n.local, n.relayB, n.remote],
        public: [n.local, n.public, n.remote],
      },
    };
  }
  // Portrait: This PC at the bottom (front), the laptop at the top (back); relays to the right
  // of the centre, the public node to the left and raised.
  const n: Record<NodeId, Vec3> = {
    local: v(0, 0, 9),
    remote: v(0, 0, -9),
    natL: v(0, 0, 6.2),
    natR: v(0, 0, -6.2),
    firewall: v(0, 0, 7.6),
    public: v(-3.4, 1.0, 0),
    relayA: v(2.0, 0, 0),
    relayB: v(3.6, 0, 0),
  };
  return {
    nodes: n,
    paths: {
      lan: [n.local, v(-0.9, 0, 0), n.remote],
      ipv6: [n.local, v(-1.2, 0.6, 0), n.remote],
      punch: [n.local, n.natL, n.natR, n.remote],
      vlan: [n.local, v(0, 0, 0), n.remote],
      relayA: [n.local, n.relayA, n.remote],
      relayB: [n.local, n.relayB, n.remote],
      public: [n.local, n.public, n.remote],
    },
  };
}

const LAYOUTS: Record<Orientation, Layout> = { landscape: build('landscape'), portrait: build('portrait') };

const PATH_IDS: readonly PathId[] = ['lan', 'punch', 'ipv6', 'vlan', 'relayA', 'relayB', 'public'];

function copyLayout(l: Layout): Layout {
  const nodes = {} as Record<NodeId, Vec3>;
  for (const k of Object.keys(l.nodes) as NodeId[]) nodes[k] = { ...l.nodes[k] };
  const paths = {} as Record<PathId, Vec3[]>;
  for (const id of PATH_IDS) paths[id] = l.paths[id].map((p) => ({ ...p }));
  return { nodes, paths };
}

/** Node positions and each path's control points (a copy: callers may mutate it). */
export function layout(o: Orientation): { nodes: Record<NodeId, Vec3>; paths: Record<PathId, Vec3[]> } {
  return copyLayout(LAYOUTS[o]);
}

function dist(a: Vec3, b: Vec3): number {
  return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
}

/** One centripetal Catmull-Rom segment between p1 and p2 at u ∈ [0, 1] (Barry-Goldman). */
function catmull(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, u: number): Vec3 {
  const knot = (a: Vec3, b: Vec3) => Math.max(Math.sqrt(dist(a, b)), 1e-6);
  const t0 = 0;
  const t1 = t0 + knot(p0, p1);
  const t2 = t1 + knot(p1, p2);
  const t3 = t2 + knot(p2, p3);
  const t = t1 + (t2 - t1) * u;
  const lerp = (a: Vec3, b: Vec3, ta: number, tb: number): Vec3 => {
    const w = (t - ta) / (tb - ta);
    return { x: a.x + (b.x - a.x) * w, y: a.y + (b.y - a.y) * w, z: a.z + (b.z - a.z) * w };
  };
  const a1 = lerp(p0, p1, t0, t1);
  const a2 = lerp(p1, p2, t1, t2);
  const a3 = lerp(p2, p3, t2, t3);
  const b1 = lerp(a1, a2, t0, t2);
  const b2 = lerp(a2, a3, t1, t3);
  return lerp(b1, b2, t1, t2);
}

const sampleCache = new Map<string, Vec3[]>();

/**
 * `n` points (default 128, at least 2) along a path's centripetal Catmull-Rom curve, evenly
 * spaced by arc length, from This PC to the other PC. Returns copies.
 */
export function samplePath(o: Orientation, id: PathId, n = 128): Vec3[] {
  const count = Math.max(2, Math.floor(n));
  const key = `${o}:${id}:${count}`;
  let out = sampleCache.get(key);
  if (!out) {
    const pts = LAYOUTS[o].paths[id];
    // Phantom end points: the ends mirrored, so the curve starts and ends on the nodes.
    const first = pts[0]!;
    const last = pts[pts.length - 1]!;
    const second = pts[1]!;
    const beforeLast = pts[pts.length - 2]!;
    const ext = [
      v(2 * first.x - second.x, 2 * first.y - second.y, 2 * first.z - second.z),
      ...pts,
      v(2 * last.x - beforeLast.x, 2 * last.y - beforeLast.y, 2 * last.z - beforeLast.z),
    ];
    const dense: Vec3[] = [];
    const PER = 64;
    for (let s = 1; s < ext.length - 2; s++) {
      for (let k = 0; k < PER; k++) dense.push(catmull(ext[s - 1]!, ext[s]!, ext[s + 1]!, ext[s + 2]!, k / PER));
    }
    dense.push({ ...last });
    const cum = [0];
    for (let i = 1; i < dense.length; i++) cum.push(cum[i - 1]! + dist(dense[i - 1]!, dense[i]!));
    const total = cum[cum.length - 1]!;
    out = [];
    let j = 1;
    for (let i = 0; i < count; i++) {
      const target = (total * i) / (count - 1);
      while (j < dense.length - 1 && cum[j]! < target) j++;
      const a = dense[j - 1]!;
      const b = dense[j]!;
      const span = cum[j]! - cum[j - 1]!;
      const w = span > 0 ? Math.min(1, Math.max(0, (target - cum[j - 1]!) / span)) : 0;
      out.push({ x: a.x + (b.x - a.x) * w, y: a.y + (b.y - a.y) * w, z: a.z + (b.z - a.z) * w });
    }
    out[0] = { ...first };
    out[count - 1] = { ...last };
    sampleCache.set(key, out);
  }
  return out.map((p) => ({ ...p }));
}

/** Camera-plane coordinates (x right, y up) of a world point. */
export function toCamera(p: Vec3): { x: number; y: number } {
  return { x: p.x, y: p.y * COS_E - p.z * SIN_E };
}

/** Padding around the drawing, as a share of the smaller view side (room for labels). */
const PAD = 0.1;

const boundsCache = new Map<Orientation, { minX: number; maxX: number; minY: number; maxY: number }>();

function bounds(o: Orientation) {
  let b = boundsCache.get(o);
  if (!b) {
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    const add = (p: Vec3) => {
      const c = toCamera(p);
      minX = Math.min(minX, c.x);
      maxX = Math.max(maxX, c.x);
      minY = Math.min(minY, c.y);
      maxY = Math.max(maxY, c.y);
    };
    for (const p of Object.values(LAYOUTS[o].nodes)) add(p);
    for (const id of PATH_IDS) for (const p of samplePath(o, id, 64)) add(p);
    b = { minX, maxX, minY, maxY };
    boundsCache.set(o, b);
  }
  return b;
}

/**
 * The orthographic frustum (camera-plane units) that `project()` maps onto a view: pass
 * `left, right, top, bottom` to `OrthographicCamera` with the camera aimed as described in
 * the header. `scale` is pixels per world unit.
 */
export function cameraFit(view: { width: number; height: number; o: Orientation }): {
  left: number;
  right: number;
  top: number;
  bottom: number;
  scale: number;
} {
  const b = bounds(view.o);
  const pad = PAD * Math.min(view.width, view.height);
  const w = Math.max(1, view.width - 2 * pad);
  const h = Math.max(1, view.height - 2 * pad);
  const scale = Math.min(w / (b.maxX - b.minX), h / (b.maxY - b.minY));
  const cx = (b.minX + b.maxX) / 2;
  const cy = (b.minY + b.maxY) / 2;
  const halfW = view.width / 2 / scale;
  const halfH = view.height / 2 / scale;
  return { left: cx - halfW, right: cx + halfW, top: cy + halfH, bottom: cy - halfH, scale };
}

/** The isometric orthographic projection of a world point to view pixels (y down). */
export function project(p: Vec3, view: { width: number; height: number; o: Orientation }): { x: number; y: number } {
  const f = cameraFit(view);
  const c = toCamera(p);
  return { x: (c.x - f.left) * f.scale, y: (f.top - c.y) * f.scale };
}
