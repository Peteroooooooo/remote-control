#!/usr/bin/env node
// check-replay-strings: every app string the site quotes must exist in the upstream source.
//
// DESIGN.md section 6. Imports each `src/sections/*/copy.ts` that exports `appStrings`
// (`{ shown, source, file, tag? }[]`), reads `file` at `tags/<tag>` from the upstream repo with
// `git -C <upstream> show`, and fails when `source` is not a substring of that file, either as
// written or after unescaping Rust string escapes (`\"`, `\\`, `\n`, `\t`, `\u{..}`, line
// continuations).
//
// Usage: node scripts/check-replay-strings.mjs [--root <dir>] [--upstream <dir>] [--tag <tag>]
//                                              [--strict] [--verbose]
// Exit codes: 0 pass, 1 a string is missing or an entry is malformed, 2 upstream unreadable.

import { parseArgs } from 'node:util';
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { PROJECT_ROOT, listCopyFiles, importTs, describeError, countStrings, rel } from './lib/load-ts.mjs';

const FALLBACK_TAG = 'v0.5.6';
const FALLBACK_UPSTREAM = 'D:/AI/github/remote-control-ios';

// Coverage DESIGN.md section 6 asks for: each of these sections lists strings from this file.
const REQUIRED = [
  { id: 'agent', file: 'apps/remote-control/src/term.rs', what: 'term.rs strings' },
  { id: 'network', file: 'apps/remote-control/src/doctor.rs', what: 'doctor titles' },
  { id: 'fleet', file: 'apps/remote-control/src/cli.rs', what: 'the cli.rs `set` error' },
];

const HELP = `Usage: node scripts/check-replay-strings.mjs [options]

  --root <dir>      project root holding src/sections (default: this repo)
  --upstream <dir>  upstream git checkout (default: $RC_UPSTREAM or ${FALLBACK_UPSTREAM})
  --tag <tag>       tag for entries without \`tag\` (default: SOURCE_TAG from
                    src/lib/sources.ts, else ${FALLBACK_TAG})
  --strict          missing coverage (agent, network, fleet) fails even when that copy file is
                    missing or still a stub
  --verbose         list every checked string
`;

/** Undo Rust string-literal escapes in a whole source file (single left-to-right pass). */
export function unescapeRust(text) {
  const simple = { n: '\n', r: '\r', t: '\t', 0: '\0', '\\': '\\', '"': '"', "'": "'" };
  return text.replace(/\\(?:u\{([0-9a-fA-F]{1,6})\}|x([0-7][0-9a-fA-F])|\r?\n[ \t\r\n]*|(.))/g, (m, u, x, ch) => {
    if (u) return String.fromCodePoint(parseInt(u, 16));
    if (x) return String.fromCharCode(parseInt(x, 16));
    if (ch === undefined) return ''; // `\` at end of line: continuation, drops leading whitespace
    return simple[ch] ?? m;
  });
}

// Values are passed to git as argv (no shell); these guards only keep them from looking like options.
const SAFE_REF = /^[A-Za-z0-9][\w./-]*$/;
const SAFE_FILE = /^\w[\w./-]*$/;

function makeReader(upstream) {
  const cache = new Map();
  return (tag, file) => {
    const key = `${tag}\0${file}`;
    if (cache.has(key)) return cache.get(key);
    let result;
    if (!SAFE_REF.test(tag) || !SAFE_FILE.test(file) || file.includes('..')) {
      result = { error: `refusing unusual tag or path: ${JSON.stringify(tag)} ${JSON.stringify(file)}` };
    } else {
      // `tags/<tag>` is what section 6 names; a bare `<tag>` is tried second.
      let last = '';
      for (const ref of [`tags/${tag}`, tag]) {
        const r = spawnSync('git', ['-C', upstream, 'show', `${ref}:${file}`], {
          encoding: 'utf8',
          maxBuffer: 64 * 1024 * 1024,
          windowsHide: true,
        });
        if (r.status === 0) {
          result = { raw: r.stdout, unescaped: unescapeRust(r.stdout) };
          break;
        }
        last = (r.stderr || r.error?.message || '').trim().split('\n')[0];
      }
      result ??= { error: `git show tags/${tag}:${file} failed: ${last}` };
    }
    cache.set(key, result);
    return result;
  };
}

async function defaultTag(root, warnings) {
  const file = join(root, 'src', 'lib', 'sources.ts');
  if (!existsSync(file)) return FALLBACK_TAG;
  const { mod, error } = await importTs(file);
  if (error) {
    warnings.push(`cannot import ${rel(root, file)} (${describeError(error)}); default tag ${FALLBACK_TAG}`);
    return FALLBACK_TAG;
  }
  return typeof mod.SOURCE_TAG === 'string' ? mod.SOURCE_TAG : FALLBACK_TAG;
}

const short = (s, n = 90) => {
  const one = s.replace(/\s+/g, ' ');
  return JSON.stringify(one.length > n ? `${one.slice(0, n - 1)}…` : one);
};

async function main() {
  let args;
  try {
    args = parseArgs({
      options: {
        root: { type: 'string' },
        upstream: { type: 'string' },
        tag: { type: 'string' },
        strict: { type: 'boolean', default: false },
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
  const upstream = resolve(args.upstream ?? process.env.RC_UPSTREAM ?? FALLBACK_UPSTREAM);
  const errors = []; // content problems: exit 1
  const envErrors = []; // upstream unreadable: exit 2
  const warnings = [];
  const tag = args.tag ?? (await defaultTag(root, warnings));

  // Collect entries.
  const files = listCopyFiles(root);
  const entries = [];
  const modules = new Map();
  for (const { id, file } of files) {
    const { mod, error } = await importTs(file);
    if (error) {
      errors.push(`${rel(root, file)}: cannot import (${describeError(error)})`);
      continue;
    }
    modules.set(id, mod);
    if (!('appStrings' in mod)) continue;
    if (!Array.isArray(mod.appStrings)) {
      errors.push(`${rel(root, file)}: appStrings is not an array`);
      continue;
    }
    mod.appStrings.forEach((entry, i) => {
      const where = `${rel(root, file)} appStrings[${i}]`;
      const bad = [];
      if (typeof entry?.shown !== 'string') bad.push('shown');
      if (typeof entry?.source !== 'string' || entry.source === '') bad.push('source');
      if (typeof entry?.file !== 'string' || entry.file === '') bad.push('file');
      if (entry?.tag !== undefined && typeof entry.tag !== 'string') bad.push('tag');
      if (bad.length) errors.push(`${where}: missing or invalid ${bad.join(', ')}`);
      else entries.push({ id, where, shown: entry.shown, source: entry.source, file: entry.file, tag: entry.tag ?? tag });
    });
  }

  // Required coverage. A missing or stub copy file only warns unless --strict.
  for (const req of REQUIRED) {
    if (entries.some((e) => e.id === req.id && e.file === req.file)) continue;
    const exists = files.some((f) => f.id === req.id);
    if (exists && !modules.has(req.id)) continue; // import error already reported
    // A copy file still carrying the lead's `// STUB` marker (top of file) counts as a stub too.
    const file = files.find((f) => f.id === req.id)?.file;
    const marked = Boolean(file) && /^\s*\/\/\s*STUB(?!\w)/.test(readFileSync(file, 'utf8'));
    const stub = !exists || marked || countStrings(modules.get(req.id).copy) === 0;
    const msg = `src/sections/${req.id}/copy.ts: no appStrings entry from ${req.file} (${req.what})`;
    if (stub && !args.strict) warnings.push(`${msg}; ${exists ? 'copy is still a stub' : 'file not written yet'}`);
    else errors.push(msg);
  }

  // Check against upstream.
  let checked = 0;
  if (entries.length) {
    const probe = spawnSync('git', ['-C', upstream, 'rev-parse', '--git-dir'], { encoding: 'utf8', windowsHide: true });
    if (probe.status !== 0) {
      envErrors.push(`upstream ${upstream} is not a git repository (set RC_UPSTREAM or pass --upstream)`);
    } else {
      const read = makeReader(upstream);
      for (const e of entries) {
        const src = read(e.tag, e.file);
        if (src.error) {
          envErrors.push(`${e.where}: ${src.error}`);
          continue;
        }
        checked += 1;
        if (src.raw.includes(e.source) || src.unescaped.includes(e.source)) {
          if (args.verbose) console.log(`ok    ${e.id.padEnd(10)} ${e.tag}:${e.file}  ${short(e.source)}`);
        } else {
          errors.push(`${e.where}: source ${short(e.source)} not found in ${e.file} at ${e.tag}`);
        }
      }
    }
  }

  for (const w of warnings) console.warn(`warn  ${w}`);
  for (const e of [...errors, ...envErrors]) console.error(`FAIL  ${e}`);
  console.log(
    `check-replay-strings: ${files.length} copy file(s), ${entries.length} app string(s), ` +
      `${checked} checked against ${upstream} (default tag ${tag}); ` +
      `${errors.length + envErrors.length} error(s), ${warnings.length} warning(s)`,
  );
  if (errors.length) return 1;
  return envErrors.length ? 2 : 0;
}

if (import.meta.main) process.exitCode = await main();
