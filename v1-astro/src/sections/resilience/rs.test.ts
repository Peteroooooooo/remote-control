import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  encodeShards,
  decodeShards,
  joinShards,
  frameBudget,
  computeFecPct,
  computeParityCount,
  gfMul,
  gfInv,
} from './rs.ts';

function sampleBytes(len: number): Uint8Array {
  const out = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    out[i] = (i * 131 + 17) & 0xff;
  }
  return out;
}

describe('GF(2^8) Reed-Solomon', () => {
  it('satisfies field inverse identities for every nonzero element', () => {
    for (let x = 1; x < 256; x++) {
      assert.equal(gfMul(x, gfInv(x)), 1);
    }
  });

  it('round-trips without loss', () => {
    const src = sampleBytes(160 * 90 * 4);
    const { data, parity } = encodeShards(src, 31, 5);
    const all = [...data, ...parity];
    const decoded = decodeShards(all, 31, 5);
    assert.ok(decoded);
    assert.deepEqual(joinShards(decoded, src.length), src);
  });

  it('rebuilds pixel-identical bytes when parity data shards are lost', () => {
    const src = sampleBytes(160 * 90 * 4);
    const k = 31;
    const p = 5;
    const { data, parity } = encodeShards(src, k, p);
    const recv: (Uint8Array | null)[] = [...data, ...parity];
    // Drop 5 data shards at varied positions
    for (const idx of [0, 3, 14, 21, 30]) {
      recv[idx] = null;
    }
    const decoded = decodeShards(recv, k, p);
    assert.ok(decoded);
    assert.deepEqual(joinShards(decoded, src.length), src);
  });

  it('rebuilds from parity shards only when k data shards are lost and k <= p', () => {
    const src = sampleBytes(10_003);
    const k = 15;
    const p = 15;
    const { data, parity } = encodeShards(src, k, p);
    // Drop every single data shard; keep only the 15 parity shards
    const recv: (Uint8Array | null)[] = [...new Array(k).fill(null), ...parity];
    const decoded = decodeShards(recv, k, p);
    assert.ok(decoded);
    assert.deepEqual(joinShards(decoded, src.length), src);

    // Also test mixed data + parity loss up to p total drops
    const mixed: (Uint8Array | null)[] = [...data, ...parity];
    for (let i = 0; i < p; i++) {
      mixed[i * 2] = null;
    }
    const decodedMixed = decodeShards(mixed, k, p);
    assert.ok(decodedMixed);
    assert.deepEqual(joinShards(decodedMixed, src.length), src);
  });

  it('returns null when fewer than k shards arrive', () => {
    const src = sampleBytes(4096);
    const k = 10;
    const p = 3;
    const { data, parity } = encodeShards(src, k, p);
    const recv: (Uint8Array | null)[] = [...data, ...parity];
    recv[0] = null;
    recv[1] = null;
    recv[10] = null;
    recv[11] = null; // 4 lost > 3 parity
    assert.equal(decodeShards(recv, k, p), null);
  });

  it('matches the largest lab configuration (40 Mbps @ 30 fps, 100% FEC) within GF(2^8) limit', () => {
    const { bytes, k } = frameBudget(40, 30);
    assert.equal(k, 121);
    assert.ok(bytes > 0);
    const fecPct = computeFecPct(20, 30);
    assert.equal(fecPct, 100);
    const p = computeParityCount(k, fecPct, 2);
    assert.equal(p, 121);
    assert.ok(k + p <= 255);

    const src = sampleBytes(160 * 90 * 4);
    const { data, parity } = encodeShards(src, k, p);
    const recv: (Uint8Array | null)[] = [...data, ...parity];
    for (let i = 0; i < 60; i++) recv[i] = null;
    for (let i = k; i < k + 61; i++) recv[i] = null; // total 121 lost, exactly k=121 remaining
    const decoded = decodeShards(recv, k, p);
    assert.ok(decoded);
    assert.deepEqual(joinShards(decoded, src.length), src);
  });

  it('matches default 20 Mbps @ 60 fps and 2% loss defaults', () => {
    const { bytes, k } = frameBudget(20, 60);
    assert.equal(bytes, 41667);
    assert.equal(k, 31);
    const pct = computeFecPct(2, 0);
    assert.equal(pct, 16);
    const p = computeParityCount(k, pct, 2);
    assert.equal(p, 5);
  });
});
