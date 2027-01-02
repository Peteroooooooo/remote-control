#!/usr/bin/env node
// lint-claims: deny product claims the site must not make (DESIGN.md section 6).
//
// Walks every string value exported by `src/sections/*/copy.ts` and `src/lib/ui-copy.ts`,
// skipping the keys `id`, `file`, `href` and `source` (and everything under them), and fails on
// the denied patterns below unless the exact string is listed in `scripts/claims-allow.json`.
// Whitespace runs (including no-break spaces) count as one space when matching.
//
// Usage: node scripts/lint-claims.mjs [--root <dir>] [--allow <file>] [--verbose]
// Exit codes: 0 pass, 1 denied claim or a copy file that cannot be imported, 2 bad allow-list.

import { parseArgs } from 'node:util';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { PROJECT_ROOT, listCopyFiles, importTs, describeError, walkStrings, rel } from './lib/load-ts.mjs';

// Case-insensitive substrings. v0.5.7 (DESIGN.md section 8): virtual displays and the software
// H.264 fallback ship now, so '虚拟显示' / 'virtual display' / '软件编码' / 'software encod' are no
// longer denied; GPU-less claims, the README's stale sizes, hard-coded versions and the old
// "audio on Windows only" lines are.
export const DENY_SUBSTRINGS = [
  'App Store', 'TestFlight', 'macOS', 'Mac 版', '自动更新',
  'automatic update', 'auto-update', '始终优先', 'always wins', 'always preferred', '延迟最低',
  'lowest-latency', 'lowest latency', '无缝', 'seamless', 'never stops', '零知识', 'zero-knowledge',
  'TLS 1.3', '游戏串流', 'game streaming', 'multi-touch', '多点触控', '首次弹窗确认', 'prompt once',
  // Sizes and versions come from release data (facts.md 5.24).
  '5.2 MB', '约 20 MB', '~20 MB', 'about 20 MB', '20.8 MB', '5.4 MB', '0.5.6', '0.5.7',
  // The software fallback is not a GPU-less mode (facts.md 5.13).
  '无需显卡', '不需要显卡', '无显卡', 'no GPU', 'without a GPU', 'GPU-less', 'GPU-free',
  // Android plays audio since v0.5.7 (facts.md 5.4).
  '声音只在 Windows', '两款 App 当前版本都没有声音', 'audio plays on the windows viewer only',
  'neither app has audio',
];
// Case-sensitive whole words (ASCII word boundaries, so CJK neighbours still count as a boundary).
export const DENY_WORDS = ['MIT', 'Apache', 'Cursor', 'Copilot', 'Gemini'];
// User counts.
export const DENY_USER_COUNT = /\d[\d,.]*\s*(万|\+)?\s*(用户|users)/i;

export const SKIP_KEYS = new Set(['id', 'file', 'href', 'source']);

const WORD_RES = DENY_WORDS.map((w) => [w, new RegExp(`(?<![A-Za-z0-9_])${w}(?![A-Za-z0-9_])`)]);
const SUB_LOWER = DENY_SUBSTRINGS.map((s) => [s, s.toLowerCase()]);

const norm = (s) => s.replace(/\s+/g, ' ');

/** Denied patterns found in one string (empty array if clean). */
export function findClaims(text) {
  const t = norm(text);
  const lower = t.toLowerCase();
  const hits = [];
  for (const [label, needle] of SUB_LOWER) if (lower.includes(needle)) hits.push(label);
  for (const [label, re] of WORD_RES) if (re.test(t)) hits.push(label);
  const m = DENY_USER_COUNT.exec(t);
  if (m) hits.push(`user count "${m[0]}"`);
  return hits;
}

const HELP = `Usage: node scripts/lint-claims.mjs [options]

  --root <dir>    project root holding src/sections and src/lib (default: this repo)
  --allow <file>  allow-list JSON (default: <root>/scripts/claims-allow.json, falling back to
                  this repo's scripts/claims-allow.json)
  --verbose       also list allowed hits and allow-list entries that matched nothing
`;

function loadAllow(file) {
  const data = JSON.parse(readFileSync(file, 'utf8'));
  const list = Array.isArray(data) ? data : data.allow;
  if (!Array.isArray(list)) throw new Error('expected an array or an object with an "allow" array');
  return list.map((item, i) => {
    const text = typeof item === 'string' ? item : item?.text;
    if (typeof text !== 'string' || text === '') throw new Error(`entry ${i} has no "text" string`);
    return { text, where: typeof item === 'object' ? item.where ?? '' : '' };
  });
}

const short = (s, n = 110) => {
  const one = norm(s);
  return JSON.stringify(one.length > n ? `${one.slice(0, n - 1)}…` : one);
};

async function main() {
  let args;
  try {
    args = parseArgs({
      options: {
        root: { type: 'string' },
        allow: { type: 'string' },
        verbose: { type: 'boolean', default: false },
        help: { type: 'boolean', short: 'h', default: false },
      },
    }).values;
  } catch (err) {
    console.error(`${err.message}\n\n${HELP}`);
    return 2;
  }
  if (args.help) {
    console.log(HELP);
    return 0;
  }

  const root = resolve(args.root ?? PROJECT_ROOT);
  let allowFile = args.allow ? resolve(args.allow) : resolve(root, 'scripts', 'claims-allow.json');
  if (!args.allow && !existsSync(allowFile)) allowFile = resolve(PROJECT_ROOT, 'scripts', 'claims-allow.json');
  let allow = [];
  if (existsSync(allowFile)) {
    try {
      allow = loadAllow(allowFile);
    } catch (err) {
      console.error(`FAIL  ${allowFile}: ${err.message}`);
      return 2;
    }
  } else if (args.allow) {
    console.error(`FAIL  allow-list ${allowFile} not found`);
    return 2;
  }
  const allowed = new Map(allow.map((a) => [a.text, a]));
  const used = new Set();

  const files = listCopyFiles(root, { includeUiCopy: true });
  const errors = [];
  let strings = 0;
  let allowedHits = 0;
  for (const { file } of files) {
    const where = rel(root, file);
    const { mod, error } = await importTs(file);
    if (error) {
      errors.push(`${where}: cannot import (${describeError(error)})`);
      continue;
    }
    for (const [name, value] of Object.entries(mod)) {
      walkStrings(
        value,
        name,
        (text, path) => {
          strings += 1;
          const hits = findClaims(text);
          if (!hits.length) return;
          if (allowed.has(text)) {
            used.add(text);
            allowedHits += 1;
            if (args.verbose) console.log(`allow ${where} ${path}: ${hits.join(', ')}`);
            return;
          }
          errors.push(`${where} ${path}: ${hits.join(', ')}\n        ${short(text)}`);
        },
        SKIP_KEYS,
      );
    }
  }

  for (const e of errors) console.error(`FAIL  ${e}`);
  const unused = allow.filter((a) => !used.has(a.text));
  if (args.verbose) for (const a of unused) console.log(`note  allow-list entry matched nothing: ${a.where || short(a.text, 60)}`);
  console.log(
    `lint-claims: ${files.length} file(s), ${strings} string(s), ${allowedHits} allowed hit(s), ` +
      `${unused.length}/${allow.length} allow-list entries unused; ${errors.length} error(s)`,
  );
  return errors.length ? 1 : 0;
}

if (import.meta.main) process.exitCode = await main();
