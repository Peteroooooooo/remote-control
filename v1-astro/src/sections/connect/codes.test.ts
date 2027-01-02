// Unit tests for rc1 / rcr1 Base58 + BLAKE3 encoder/decoder (DESIGN.md 3.6, 6).
// Run: node --test src/sections/connect/codes.test.ts

import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  BASE58_ALPHABET,
  CONN_PREFIX,
  DEMO_ADDRS,
  DEMO_RELAYS,
  RELAY_PREFIX,
  STATIC_DEMO_CLAIM,
  STATIC_DEMO_KEY,
  STATIC_DEMO_TOKEN,
  decodeConnCode,
  decodeText,
  encodeConnCode,
  encodeRelayCode,
  encodeText,
} from './codes.ts';

test('rc1 encode/decode round trip for relay, public, and nowhere modes', () => {
  const cases = [
    {
      key: STATIC_DEMO_KEY,
      token: STATIC_DEMO_TOKEN,
      find: { kind: 'relay' as const, urls: [DEMO_RELAYS[0].url, DEMO_RELAYS[1].url] },
      addrs: [DEMO_ADDRS[0], DEMO_ADDRS[1], DEMO_ADDRS[2]],
    },
    {
      key: STATIC_DEMO_KEY,
      token: STATIC_DEMO_TOKEN,
      find: { kind: 'public' as const, index: 1 },
      addrs: [DEMO_ADDRS[0]],
    },
    {
      key: STATIC_DEMO_KEY,
      token: STATIC_DEMO_TOKEN,
      find: { kind: 'nowhere' as const },
      addrs: [],
    },
  ];

  for (const input of cases) {
    const encoded = encodeConnCode(input);
    assert.ok(encoded.code.startsWith(CONN_PREFIX));
    for (const ch of encoded.code.slice(CONN_PREFIX.length)) {
      assert.ok(BASE58_ALPHABET.includes(ch), `unexpected char ${ch}`);
    }
    const decoded = decodeConnCode(encoded.code);
    assert.equal(decoded.ok, true);
    if (!decoded.ok) continue;
    assert.deepEqual(decoded.value.key, input.key);
    assert.deepEqual(decoded.value.token, input.token);
    assert.deepEqual(decoded.value.find, input.find);
    assert.deepEqual(decoded.value.addrs, input.addrs);
  }
});

test('every single-character substitution in the Base58 alphabet fails checksum', () => {
  const { code } = encodeConnCode({
    key: STATIC_DEMO_KEY,
    token: STATIC_DEMO_TOKEN,
    find: { kind: 'relay', urls: [DEMO_RELAYS[0].url] },
    addrs: [DEMO_ADDRS[0], DEMO_ADDRS[1]],
  });
  const chars = [...code];
  for (let i = CONN_PREFIX.length; i < chars.length; i++) {
    for (const c of BASE58_ALPHABET) {
      if (c === chars[i]) continue;
      const mutated = chars.slice();
      mutated[i] = c;
      const res = decodeConnCode(mutated.join(''));
      assert.equal(res.ok, false, `mutation at ${i} -> ${c} unexpectedly passed`);
      if (!res.ok) assert.equal(res.error, 'checksum');
    }
  }
});

test('typo checks distinguish wrong prefix, non-Base58 chars (0/O/I/l), and checksum', () => {
  const { code } = encodeConnCode({
    key: STATIC_DEMO_KEY,
    token: STATIC_DEMO_TOKEN,
    find: { kind: 'public', index: 1 },
    addrs: [DEMO_ADDRS[0]],
  });

  // Wrong prefix
  for (const badPrefix of ['rcr1abc', 'rcd1abc', 'abc' + code.slice(3), '']) {
    const r = decodeConnCode(badPrefix);
    assert.equal(r.ok, false);
    if (!r.ok) assert.equal(r.error, 'prefix');
  }

  // Characters excluded from Base58: 0, O, I, l
  for (const forbidden of ['0', 'O', 'I', 'l']) {
    const r = decodeConnCode(code.slice(0, 10) + forbidden + code.slice(11));
    assert.equal(r.ok, false);
    if (!r.ok) assert.equal(r.error, 'notBase58');
  }

  // Truncated / checksum mismatch
  const truncated = decodeConnCode(code.slice(0, -1));
  assert.equal(truncated.ok, false);
  if (!truncated.ok) assert.equal(truncated.error, 'checksum');

  // Same body under another prefix fails checksum because BLAKE3 covers the prefix
  const payload = new Uint8Array([1, 2, 3, 4]);
  const rcx = encodeText('rcx1', payload);
  const wrongCheck = decodeText('rcy1', 'rcy1' + rcx.slice(4));
  assert.equal(wrongCheck.ok, false);
  if (!wrongCheck.ok) assert.equal(wrongCheck.error, 'checksum');
});

test('rcr1 relay code encodes and passes BLAKE3 checksum', () => {
  const { code, segments } = encodeRelayCode([DEMO_RELAYS[0].url, DEMO_RELAYS[1].url], STATIC_DEMO_CLAIM);
  assert.ok(code.startsWith(RELAY_PREFIX));
  const res = decodeText(RELAY_PREFIX, code);
  assert.equal(res.ok, true);
  assert.equal(segments.map((s) => s.kind).join(','), 'version,count,urls,key,check');
});
