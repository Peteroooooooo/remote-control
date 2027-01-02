// Live rc1 / rcr1 Base58 + BLAKE3 encoder/decoder (facts N17, N18, N19).
// Matches crates/rc-ident/src/{text,conn_code,relay_code}.rs byte for byte.
// Pure module (no DOM access) so Astro SSR, client lazy chunk and node:test share one source.

import { blake3 } from '@noble/hashes/blake3.js';

export const BASE58_ALPHABET = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
export const CONN_PREFIX = 'rc1';
export const RELAY_PREFIX = 'rcr1';
export const CHECK_LEN = 4;
export const MAX_RELAY_URLS = 8;
export const MAX_ADDRS = 3;
export const MAX_RELAY_CODE_URLS = 4;

const ALPHABET_MAP = new Map<string, number>();
for (let i = 0; i < BASE58_ALPHABET.length; i++) ALPHABET_MAP.set(BASE58_ALPHABET[i], i);

const utf8Encoder = new TextEncoder();

export function base58Encode(bytes: Uint8Array): string {
  if (bytes.length === 0) return '';
  let zeros = 0;
  while (zeros < bytes.length && bytes[zeros] === 0) zeros++;
  const size = Math.ceil((bytes.length * 138) / 100) + 1;
  const b58 = new Uint8Array(size);
  let length = 0;
  for (let i = zeros; i < bytes.length; i++) {
    let carry = bytes[i];
    let j = 0;
    for (let k = size - 1; (carry !== 0 || j < length) && k >= 0; k--, j++) {
      carry += 256 * b58[k];
      b58[k] = carry % 58;
      carry = Math.floor(carry / 58);
    }
    length = j;
  }
  let it = size - length;
  while (it < size && b58[it] === 0) it++;
  let out = '1'.repeat(zeros);
  for (; it < size; it++) out += BASE58_ALPHABET[b58[it]];
  return out;
}

export function base58Decode(text: string): Uint8Array | null {
  if (text.length === 0) return new Uint8Array(0);
  let zeros = 0;
  while (zeros < text.length && text[zeros] === '1') zeros++;
  const size = Math.ceil((text.length * 733) / 1000) + 1;
  const b256 = new Uint8Array(size);
  let length = 0;
  for (let i = zeros; i < text.length; i++) {
    const val = ALPHABET_MAP.get(text[i]);
    if (val === undefined) return null;
    let carry = val;
    let j = 0;
    for (let k = size - 1; (carry !== 0 || j < length) && k >= 0; k--, j++) {
      carry += 58 * b256[k];
      b256[k] = carry % 256;
      carry = Math.floor(carry / 256);
    }
    length = j;
  }
  let it = size - length;
  while (it < size && b256[it] === 0) it++;
  const out = new Uint8Array(zeros + (size - it));
  out.set(b256.subarray(it), zeros);
  return out;
}

export function blake3Check(prefix: string, payload: Uint8Array): Uint8Array {
  const pre = utf8Encoder.encode(prefix);
  const input = new Uint8Array(pre.length + payload.length);
  input.set(pre, 0);
  input.set(payload, pre.length);
  return blake3(input).subarray(0, CHECK_LEN);
}

export function encodeText(prefix: string, payload: Uint8Array): string {
  const sum = blake3Check(prefix, payload);
  const full = new Uint8Array(payload.length + CHECK_LEN);
  full.set(payload, 0);
  full.set(sum, payload.length);
  return prefix + base58Encode(full);
}

export type DecodeTextError = 'prefix' | 'notBase58' | 'checksum';

export type DecodeTextResult =
  | { ok: true; payload: Uint8Array; check: Uint8Array }
  | { ok: false; error: DecodeTextError };

export function decodeText(prefix: string, raw: string): DecodeTextResult {
  const trimmed = raw.trim();
  if (!trimmed.startsWith(prefix)) return { ok: false, error: 'prefix' };
  const body = trimmed.slice(prefix.length);
  const bytes = base58Decode(body);
  if (bytes === null) return { ok: false, error: 'notBase58' };
  if (bytes.length < CHECK_LEN) return { ok: false, error: 'checksum' };
  const payload = bytes.subarray(0, bytes.length - CHECK_LEN);
  const sum = bytes.subarray(bytes.length - CHECK_LEN);
  const expected = blake3Check(prefix, payload);
  for (let i = 0; i < CHECK_LEN; i++) {
    if (sum[i] !== expected[i]) return { ok: false, error: 'checksum' };
  }
  return { ok: true, payload, check: sum };
}

export type FindSpec =
  | { kind: 'nowhere' }
  | { kind: 'relay'; urls: string[] }
  | { kind: 'public'; index: number };

export interface ConnCodeInput {
  key: Uint8Array;   // 32 bytes
  token: Uint8Array; // 8 bytes
  find: FindSpec;
  addrs: string[];   // "192.168.1.20:51420" or "[2001:db8::20]:51420"
}

export type ConnFieldKind = 'version' | 'key' | 'token' | 'find' | 'addrs' | 'check';

export interface ByteSegment {
  kind: ConnFieldKind;
  bytes: Uint8Array;
}

export interface EncodedConnCode {
  code: string;
  payload: Uint8Array;
  check: Uint8Array;
  segments: ByteSegment[];
}

export function parseSocketAddr(addr: string): { family: 4 | 6; ip: Uint8Array; port: number } {
  const s = addr.trim();
  if (s.startsWith('[')) {
    const close = s.indexOf(']');
    if (close < 0 || s[close + 1] !== ':') throw new Error(`Invalid IPv6 socket addr: ${addr}`);
    const host = s.slice(1, close);
    const port = Number(s.slice(close + 2));
    return { family: 6, ip: parseIpv6(host), port };
  }
  const colon = s.lastIndexOf(':');
  if (colon < 0) throw new Error(`Invalid IPv4 socket addr: ${addr}`);
  const host = s.slice(0, colon);
  const port = Number(s.slice(colon + 1));
  const parts = host.split('.');
  if (parts.length !== 4) throw new Error(`Invalid IPv4 host: ${host}`);
  const ip = new Uint8Array(4);
  for (let i = 0; i < 4; i++) {
    const n = Number(parts[i]);
    if (!Number.isInteger(n) || n < 0 || n > 255) throw new Error(`Invalid IPv4 octet: ${parts[i]}`);
    ip[i] = n;
  }
  return { family: 4, ip, port };
}

function parseIpv6(host: string): Uint8Array {
  const halves = host.split('::');
  if (halves.length > 2) throw new Error(`Invalid IPv6: ${host}`);
  const parsePart = (part: string): number[] =>
    part === '' ? [] : part.split(':').map((g) => parseInt(g, 16));
  const left = parsePart(halves[0]);
  const right = halves.length === 2 ? parsePart(halves[1]) : [];
  const missing = 8 - (left.length + right.length);
  if (missing < 0 || (halves.length === 1 && missing !== 0)) throw new Error(`Invalid IPv6: ${host}`);
  const groups = [...left, ...new Array<number>(missing).fill(0), ...right];
  const out = new Uint8Array(16);
  for (let i = 0; i < 8; i++) {
    out[i * 2] = (groups[i] >> 8) & 0xff;
    out[i * 2 + 1] = groups[i] & 0xff;
  }
  return out;
}

export function formatSocketAddr(family: 4 | 6, ip: Uint8Array, port: number): string {
  if (family === 4) return `${ip[0]}.${ip[1]}.${ip[2]}.${ip[3]}:${port}`;
  const groups: string[] = [];
  for (let i = 0; i < 16; i += 2) groups.push(((ip[i] << 8) | ip[i + 1]).toString(16));
  // Collapse longest zero run for canonical output.
  let bestStart = -1;
  let bestLen = 0;
  let curStart = -1;
  let curLen = 0;
  for (let i = 0; i < 8; i++) {
    if (groups[i] === '0') {
      if (curStart < 0) curStart = i;
      curLen++;
      if (curLen > bestLen) {
        bestStart = curStart;
        bestLen = curLen;
      }
    } else {
      curStart = -1;
      curLen = 0;
    }
  }
  if (bestLen > 1) {
    const before = groups.slice(0, bestStart).join(':');
    const after = groups.slice(bestStart + bestLen).join(':');
    return `[${before}::${after}]:${port}`;
  }
  return `[${groups.join(':')}]:${port}`;
}

export function encodeConnCode(input: ConnCodeInput): EncodedConnCode {
  if (input.key.length !== 32) throw new Error('key must be 32 bytes');
  if (input.token.length !== 8) throw new Error('token must be 8 bytes');

  const versionBytes = new Uint8Array([2]);
  const keyBytes = new Uint8Array(input.key);
  const tokenBytes = new Uint8Array(input.token);

  const findChunks: number[] = [];
  if (input.find.kind === 'relay' && input.find.urls.length > 0) {
    const urls = input.find.urls.slice(0, MAX_RELAY_URLS);
    findChunks.push(1, urls.length);
    for (const u of urls) {
      const b = utf8Encoder.encode(u);
      if (b.length > 255) throw new Error('relay URL too long');
      findChunks.push(b.length, ...b);
    }
  } else if (input.find.kind === 'public') {
    findChunks.push(2, input.find.index & 0xff);
  } else {
    findChunks.push(0);
  }
  const findBytes = new Uint8Array(findChunks);

  const addrs = input.addrs.slice(0, MAX_ADDRS);
  const addrChunks: number[] = [addrs.length];
  for (const a of addrs) {
    const parsed = parseSocketAddr(a);
    addrChunks.push(parsed.family, ...parsed.ip, (parsed.port >> 8) & 0xff, parsed.port & 0xff);
  }
  const addrBytes = new Uint8Array(addrChunks);

  const payload = new Uint8Array(
    versionBytes.length + keyBytes.length + tokenBytes.length + findBytes.length + addrBytes.length,
  );
  let off = 0;
  for (const part of [versionBytes, keyBytes, tokenBytes, findBytes, addrBytes]) {
    payload.set(part, off);
    off += part.length;
  }
  const check = blake3Check(CONN_PREFIX, payload);
  const full = new Uint8Array(payload.length + CHECK_LEN);
  full.set(payload, 0);
  full.set(check, payload.length);
  const code = CONN_PREFIX + base58Encode(full);

  return {
    code,
    payload,
    check,
    segments: [
      { kind: 'version', bytes: versionBytes },
      { kind: 'key', bytes: keyBytes },
      { kind: 'token', bytes: tokenBytes },
      { kind: 'find', bytes: findBytes },
      { kind: 'addrs', bytes: addrBytes },
      { kind: 'check', bytes: check },
    ],
  };
}

export type DecodeConnResult =
  | { ok: true; value: ConnCodeInput }
  | { ok: false; error: DecodeTextError | 'version' | 'length' | 'field' };

export function decodeConnCode(raw: string): DecodeConnResult {
  const res = decodeText(CONN_PREFIX, raw);
  if (!res.ok) return res;
  const p = res.payload;
  let pos = 0;
  const u8 = (): number | null => (pos < p.length ? p[pos++] : null);
  const take = (n: number): Uint8Array | null => {
    if (pos + n > p.length) return null;
    const slice = p.subarray(pos, pos + n);
    pos += n;
    return slice;
  };
  const ver = u8();
  if (ver === null) return { ok: false, error: 'length' };
  if (ver !== 2) return { ok: false, error: 'version' };
  const key = take(32);
  const token = take(8);
  const findTag = u8();
  if (!key || !token || findTag === null) return { ok: false, error: 'length' };

  let find: FindSpec;
  if (findTag === 0) {
    find = { kind: 'nowhere' };
  } else if (findTag === 1) {
    const count = u8();
    if (count === null) return { ok: false, error: 'length' };
    if (count === 0 || count > MAX_RELAY_URLS) return { ok: false, error: 'field' };
    const urls: string[] = [];
    const decoder = new TextDecoder('utf-8', { fatal: true });
    for (let i = 0; i < count; i++) {
      const len = u8();
      if (len === null) return { ok: false, error: 'length' };
      const rawUrl = take(len);
      if (!rawUrl) return { ok: false, error: 'length' };
      try {
        urls.push(decoder.decode(rawUrl));
      } catch {
        return { ok: false, error: 'field' };
      }
    }
    find = { kind: 'relay', urls };
  } else if (findTag === 2) {
    const idx = u8();
    if (idx === null) return { ok: false, error: 'length' };
    find = { kind: 'public', index: idx };
  } else {
    return { ok: false, error: 'field' };
  }

  const addrCount = u8();
  if (addrCount === null) return { ok: false, error: 'length' };
  if (addrCount > MAX_ADDRS) return { ok: false, error: 'field' };
  const addrs: string[] = [];
  for (let i = 0; i < addrCount; i++) {
    const fam = u8();
    if (fam === null) return { ok: false, error: 'length' };
    if (fam !== 4 && fam !== 6) return { ok: false, error: 'field' };
    const ip = take(fam === 4 ? 4 : 16);
    const portBytes = take(2);
    if (!ip || !portBytes) return { ok: false, error: 'length' };
    const port = (portBytes[0] << 8) | portBytes[1];
    addrs.push(formatSocketAddr(fam, ip, port));
  }
  if (pos !== p.length) return { ok: false, error: 'length' };

  return { ok: true, value: { key, token, find, addrs } };
}

export type RelayFieldKind = 'version' | 'count' | 'urls' | 'key' | 'check';

export interface RelayByteSegment {
  kind: RelayFieldKind;
  bytes: Uint8Array;
}

export interface EncodedRelayCode {
  code: string;
  payload: Uint8Array;
  check: Uint8Array;
  segments: RelayByteSegment[];
}

export function encodeRelayCode(urls: string[], claimKey: Uint8Array): EncodedRelayCode {
  if (urls.length === 0 || urls.length > MAX_RELAY_CODE_URLS) {
    throw new Error('relay code expects 1 to 4 URLs');
  }
  if (claimKey.length !== 16) throw new Error('claim key must be 16 bytes');

  const versionBytes = new Uint8Array([1]);
  const countBytes = new Uint8Array([urls.length]);
  const urlChunks: number[] = [];
  for (const u of urls) {
    const b = utf8Encoder.encode(u);
    if (b.length > 255) throw new Error('relay URL too long');
    urlChunks.push(b.length, ...b);
  }
  const urlBytes = new Uint8Array(urlChunks);
  const keyBytes = new Uint8Array(claimKey);

  const payload = new Uint8Array(2 + urlBytes.length + keyBytes.length);
  payload[0] = 1;
  payload[1] = urls.length;
  payload.set(urlBytes, 2);
  payload.set(keyBytes, 2 + urlBytes.length);

  const check = blake3Check(RELAY_PREFIX, payload);
  const full = new Uint8Array(payload.length + CHECK_LEN);
  full.set(payload, 0);
  full.set(check, payload.length);
  const code = RELAY_PREFIX + base58Encode(full);

  return {
    code,
    payload,
    check,
    segments: [
      { kind: 'version', bytes: versionBytes },
      { kind: 'count', bytes: countBytes },
      { kind: 'urls', bytes: urlBytes },
      { kind: 'key', bytes: keyBytes },
      { kind: 'check', bytes: check },
    ],
  };
}

export const DEMO_RELAYS = [
  { id: 'relay-a', label: 'relay-a', url: 'https://203.0.113.7:7843/' },
  { id: 'relay-b', label: 'relay-b', url: 'https://[2001:db8::7]:7843/' },
] as const;

export const DEMO_ADDRS = [
  '192.168.1.20:51420',
  '198.51.100.23:51420',
  '[2001:db8::20]:51420',
] as const;

// Deterministic bytes used for build-time static SSR / reduced-motion / no-JS fallback.
// Replaced client-side by crypto.getRandomValues when connect.ts initializes.
export const STATIC_DEMO_KEY = Uint8Array.from({ length: 32 }, (_, i) => (0x31 + i * 7) & 0xff);
export const STATIC_DEMO_TOKEN = Uint8Array.from([0x8c, 0x1f, 0x2a, 0x9d, 0x03, 0xb4, 0x7e, 0x65]);
export const STATIC_DEMO_CLAIM = Uint8Array.from({ length: 16 }, (_, i) => (0x5a + i * 3) & 0xff);

export function hexByte(b: number): string {
  return b.toString(16).padStart(2, '0');
}
