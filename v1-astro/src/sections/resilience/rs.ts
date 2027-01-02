// Systematic Reed-Solomon over GF(2^8) using a Cauchy parity matrix + log/exp tables.
// Used by the Shard Lab in src/sections/resilience/ to encode and reconstruct real pixel tiles.
// Pure module (no DOM access) so `node --test` runs it directly.

const EXP = new Uint8Array(512);
const LOG = new Uint8Array(256);

// Primitive polynomial 0x11d (x^8 + x^4 + x^3 + x^2 + 1), generator alpha = 2.
{
  let x = 1;
  for (let i = 0; i < 255; i++) {
    EXP[i] = x;
    EXP[i + 255] = x;
    LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
}

export function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  return EXP[LOG[a] + LOG[b]];
}

export function gfInv(a: number): number {
  if (a === 0) throw new RangeError('GF(2^8) zero has no inverse');
  return EXP[255 - LOG[a]];
}

/**
 * Cauchy matrix M[r][c] = 1 / ((k + r) ^ c) for 0 <= r < parity, 0 <= c < k.
 * Because all evaluation points {0..k-1} U {k..k+parity-1} are distinct in GF(2^8),
 * any k x k submatrix of [I_k ; M] is guaranteed nonsingular for k + parity <= 255.
 */
function buildParityRows(k: number, parity: number): Uint8Array[] {
  if (k < 1 || parity < 0 || k + parity > 255) {
    throw new RangeError(`invalid shard counts: k=${k}, parity=${parity}`);
  }
  const rows: Uint8Array[] = [];
  for (let r = 0; r < parity; r++) {
    const row = new Uint8Array(k);
    const xr = k + r;
    for (let c = 0; c < k; c++) {
      row[c] = gfInv(xr ^ c);
    }
    rows.push(row);
  }
  return rows;
}

/**
 * Splits `bytes` into `k` equal-length shards (zero-padded at the end) and generates
 * `parity` systematic Reed-Solomon parity shards.
 */
export function encodeShards(bytes: Uint8Array, k: number, parity: number): {
  shardLen: number;
  data: Uint8Array[];
  parity: Uint8Array[];
} {
  if (k < 1 || parity < 0 || k + parity > 255) {
    throw new RangeError(`invalid shard counts: k=${k}, parity=${parity}`);
  }
  const shardLen = Math.max(1, Math.ceil(bytes.length / k));
  const data: Uint8Array[] = new Array(k);
  for (let i = 0; i < k; i++) {
    const shard = new Uint8Array(shardLen);
    const start = i * shardLen;
    if (start < bytes.length) {
      const end = Math.min(bytes.length, start + shardLen);
      shard.set(bytes.subarray(start, end));
    }
    data[i] = shard;
  }

  const rows = buildParityRows(k, parity);
  const parityShards: Uint8Array[] = new Array(parity);
  for (let r = 0; r < parity; r++) {
    const out = new Uint8Array(shardLen);
    const row = rows[r];
    for (let c = 0; c < k; c++) {
      const coef = row[c];
      if (coef === 0) continue;
      const src = data[c];
      const logC = LOG[coef];
      for (let b = 0; b < shardLen; b++) {
        const v = src[b];
        if (v !== 0) out[b] ^= EXP[logC + LOG[v]];
      }
    }
    parityShards[r] = out;
  }

  return { shardLen, data, parity: parityShards };
}

/** Invert an n x n matrix over GF(2^8) in place; returns null if singular. */
function invertMatrix(mat: Uint8Array[], n: number): Uint8Array[] | null {
  const aug: Uint8Array[] = new Array(n);
  for (let i = 0; i < n; i++) {
    const row = new Uint8Array(n * 2);
    row.set(mat[i]);
    row[n + i] = 1;
    aug[i] = row;
  }

  for (let col = 0; col < n; col++) {
    let pivot = -1;
    for (let r = col; r < n; r++) {
      if (aug[r][col] !== 0) {
        pivot = r;
        break;
      }
    }
    if (pivot === -1) return null;
    if (pivot !== col) {
      const tmp = aug[col];
      aug[col] = aug[pivot];
      aug[pivot] = tmp;
    }

    const pRow = aug[col];
    const inv = gfInv(pRow[col]);
    if (inv !== 1) {
      for (let j = col; j < 2 * n; j++) {
        pRow[j] = gfMul(pRow[j], inv);
      }
    }

    for (let r = 0; r < n; r++) {
      if (r === col) continue;
      const factor = aug[r][col];
      if (factor === 0) continue;
      const rRow = aug[r];
      const logF = LOG[factor];
      for (let j = col; j < 2 * n; j++) {
        const pv = pRow[j];
        if (pv !== 0) rRow[j] ^= EXP[logF + LOG[pv]];
      }
    }
  }

  const invOut: Uint8Array[] = new Array(n);
  for (let i = 0; i < n; i++) {
    invOut[i] = aug[i].slice(n);
  }
  return invOut;
}

/**
 * Reconstructs missing data shards from any `k` received shards (`shards[0..k+parity-1]`,
 * where `null` means lost). Returns a length-`k` array of data shards (with lost data shards
 * reconstructed in place), or `null` if fewer than `k` shards were received.
 */
export function decodeShards(
  shards: readonly (Uint8Array | null)[],
  k: number,
  parity: number,
): Uint8Array[] | null {
  if (k < 1 || parity < 0 || k + parity > 255 || shards.length < k + parity) {
    return null;
  }

  const presentIdx: number[] = [];
  let shardLen = 0;
  let missingData = 0;
  for (let i = 0; i < k + parity; i++) {
    const s = shards[i];
    if (s) {
      if (shardLen === 0) shardLen = s.length;
      if (presentIdx.length < k) presentIdx.push(i);
    } else if (i < k) {
      missingData += 1;
    }
  }

  if (presentIdx.length < k) return null;

  const out: Uint8Array[] = new Array(k);
  if (missingData === 0) {
    for (let i = 0; i < k; i++) {
      out[i] = shards[i]!;
    }
    return out;
  }

  const pRows = buildParityRows(k, parity);
  const sub: Uint8Array[] = new Array(k);
  for (let i = 0; i < k; i++) {
    const idx = presentIdx[i];
    if (idx < k) {
      const row = new Uint8Array(k);
      row[idx] = 1;
      sub[i] = row;
    } else {
      sub[i] = pRows[idx - k];
    }
  }

  const inv = invertMatrix(sub, k);
  if (!inv) return null;

  for (let d = 0; d < k; d++) {
    const existing = shards[d];
    if (existing) {
      out[d] = existing;
      continue;
    }
    const rebuilt = new Uint8Array(shardLen);
    const invRow = inv[d];
    for (let j = 0; j < k; j++) {
      const coef = invRow[j];
      if (coef === 0) continue;
      const src = shards[presentIdx[j]]!;
      const logC = LOG[coef];
      for (let b = 0; b < shardLen; b++) {
        const v = src[b];
        if (v !== 0) rebuilt[b] ^= EXP[logC + LOG[v]];
      }
    }
    out[d] = rebuilt;
  }

  return out;
}

/** Reassemble original `byteLen` bytes from reconstructed data shards. */
export function joinShards(dataShards: readonly Uint8Array[], byteLen: number): Uint8Array {
  const out = new Uint8Array(byteLen);
  let offset = 0;
  for (const s of dataShards) {
    if (offset >= byteLen) break;
    const take = Math.min(s.length, byteLen - offset);
    out.set(s.subarray(0, take), offset);
    offset += take;
  }
  return out;
}

/** Exact frame budget & FEC model from facts D8a–D8b + DESIGN.md §8.3. */
export const SHARD_PAYLOAD_BYTES = 1384;
export const MIN_PARITY = 2;
export const RUN_MAX = 8;
export const RUN_DECAY = 0.1;
export const BURST_STEP = 10;
export const BURST_MAX = 30;
export const BURST_DECAY = 2;
export const FEC_MIN_PCT = 10;
export const FEC_MAX_PCT = 100;

export function frameBudget(bitrateMbps: number, fps: number): { bytes: number; k: number } {
  const bytes = Math.round((bitrateMbps * 1_000_000) / fps / 8);
  const k = Math.max(1, Math.ceil(bytes / SHARD_PAYLOAD_BYTES));
  return { bytes, k };
}

export function computeFecPct(lossPct: number, burstAllowance: number): number {
  const raw = Math.ceil(10 + 3 * lossPct + burstAllowance);
  return Math.max(FEC_MIN_PCT, Math.min(FEC_MAX_PCT, raw));
}

export function computeParityCount(k: number, fecPct: number, minParity: number): number {
  if (fecPct <= 0) return 0;
  return Math.max(minParity, Math.ceil((k * fecPct) / 100));
}
