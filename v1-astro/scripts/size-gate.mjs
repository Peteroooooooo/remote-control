#!/usr/bin/env node
// size-gate: gzip budgets for the built JavaScript and CSS (DESIGN.md sections 5 and 6).
//
// Gzips every `dist/_astro/*.js`, prints a table, and fails when
//   - the total is above 350 KB, or
//   - the chunks of a budget row (named after a section, see BUDGETS) exceed its budget by more
//     than 10%, or
//   - a page's inline <head> script is above 0.7 KB, its critical-path JS (inline module
//     scripts + `<script src>` / modulepreload chunks + their static imports) above 17 KB, or its
//     CSS (linked + inline <style>) above 45 KB, each with the same 10% tolerance.
// Vendor rows (GSAP, ScrollTrigger, Lenis) are measured references in section 5, so they only warn.
// 1 KB = 1000 bytes (as Vite reports sizes). Gzip uses zlib's default level.
//
// Usage: node scripts/size-gate.mjs [--dist <dir>] [--limit <KB>] [--tolerance <fraction>]
//                                   [--exclude <prefix>]... [--skip <check>]... [--json]
// Exit codes: 0 pass, 1 over budget, 2 no dist folder or bad arguments.

import { parseArgs } from 'node:util';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';
import { PROJECT_ROOT, listFiles } from './lib/load-ts.mjs';

/**
 * Budget rows from DESIGN.md section 5. A chunk belongs to the first row whose `names` contains
 * the chunk's first name token (`Hero.astro_astro_type_script_index_0_lang.Ab12Cd34.js` -> `hero`,
 * `pathlab-gl.Ab12Cd34.js` -> `pathlab-gl`), or, failing that, whose `content` regex matches the
 * chunk source (vendor code that keeps its package file name, such as gsap's `index.js`).
 * `enforce: false` rows only warn.
 */
export const BUDGETS = [
  { id: 'base', label: 'Base bundle (motion core, reveals, nav, release-client, copy-button, footer cursor)', kb: 8,
    names: ['base', 'page', 'nav', 'footer', 'mobiledownloadbar', 'downloadcta', 'motion', 'cursor', 'reveal', 'reveals', 'release-client', 'copy-button', 'ui-copy', 'i18n', 'sources'] },
  { id: 'hero', label: 'hero.ts', kb: 8, names: ['hero'] },
  { id: 'desktop', label: 'desktop.ts + loupe', kb: 10, names: ['desktop', 'loupe'] },
  { id: 'resilience', label: 'resilience.ts + rs.ts', kb: 9, names: ['resilience', 'rs'] },
  { id: 'agent', label: 'agent.ts + replay.ts', kb: 9, names: ['agent', 'replay'] },
  { id: 'mobile', label: 'mobile.ts', kb: 8, names: ['mobile'] },
  { id: 'connect', label: 'connect.ts + codes.ts + BLAKE3', kb: 12, names: ['connect', 'codes', 'blake3', '_blake'] },
  { id: 'network', label: 'network.ts', kb: 10, names: ['network'] },
  { id: 'pathsim', label: 'pathsim (shared)', kb: 6, names: ['pathsim', 'engine', 'select', 'topology', 'scenarios', 'constants'] },
  { id: 'pathlab', label: 'pathlab-gl.ts + three.js', kb: 148, names: ['pathlab-gl', 'pathlab', 'three', 'webglrenderer'],
    content: /REVISION\s*=\s*["']\d+|WebGLRenderer/ },
  { id: 'relay', label: 'relay.ts', kb: 9, names: ['relay'] },
  { id: 'fleet', label: 'fleet.ts', kb: 4, names: ['fleet'] },
  { id: 'faq', label: 'faq hash opener', kb: 0.5, names: ['faq'] },
  { id: 'scrolltrigger', label: 'GSAP ScrollTrigger (if used)', kb: 16.5, enforce: false, names: ['scrolltrigger'],
    content: /ScrollTrigger\s*=|_scrollers|scrollerProxy/ },
  { id: 'gsap', label: 'GSAP core', kb: 26.8, enforce: false, names: ['gsap', 'gsap-core'], content: /GreenSock|gsap\.com/ },
  { id: 'lenis', label: 'Lenis', kb: 5.9, enforce: false, names: ['lenis'], content: /lenis-(smooth|prevent|stopped)/ },
];
export const PAGE_BUDGETS = { inlineHead: 0.7, critical: 17, css: 45 };

const HELP = `Usage: node scripts/size-gate.mjs [options]

  --dist <dir>             built site (default: <repo>/dist)
  --limit <KB>             total gzip limit for dist/_astro/*.js (default 350)
  --tolerance <fraction>   allowed overshoot for row and page budgets (default 0.10)
  --exclude <prefix>       skip pages whose dist-relative path starts with this; repeatable
                           (default: demo/)
  --skip <check>           do not enforce a page budget: inline-head, critical or css; repeatable
  --json                   print the measurements as JSON instead of tables
`;

const kb = (bytes) => bytes / 1000;
const fmt = (bytes) => `${kb(bytes).toFixed(1)} KB`;
const gz = (buf) => gzipSync(buf).length;

/** `Hero.astro_astro_type_script_index_0_lang.Ab12Cd34.js` -> `hero`, `pathlab-gl.Ab12Cd34.js` -> `pathlab-gl`. */
export function chunkToken(file) {
  return basename(file).split(/\.|_astro_type_script/)[0].toLowerCase();
}

export function assignRow(file, source) {
  const token = chunkToken(file);
  const byName = BUDGETS.find((b) => b.names.includes(token));
  if (byName) return byName.id;
  const byContent = BUDGETS.find((b) => b.content?.test(source));
  return byContent ? byContent.id : null;
}

/** Relative specifiers of static imports and re-exports in a built ES module (not `import()`). */
export function staticImports(source) {
  const out = new Set();
  const re = /(?:^|[;}\n\r])\s*(?:import\s*(?:[\w$*{}\s,]+?\s*from\s*)?|export\s*(?:\*(?:\s*as\s+[\w$]+)?|\{[^}]*\})\s*from\s*)["']([^"']+)["']/g;
  for (const m of source.matchAll(re)) out.add(m[1]);
  return [...out];
}

function measure(dist, tolerance, limitKb, excludes) {
  const astroDir = join(dist, '_astro');
  const chunks = (existsSync(astroDir) ? readdirSync(astroDir) : [])
    .filter((f) => f.endsWith('.js'))
    .sort()
    .map((name) => {
      const buf = readFileSync(join(astroDir, name));
      const source = buf.toString('utf8');
      return { name, raw: buf.length, gzip: gz(buf), row: assignRow(name, source), imports: staticImports(source) };
    });
  const byName = new Map(chunks.map((c) => [c.name, c]));
  const total = chunks.reduce((s, c) => s + c.gzip, 0);

  const rows = BUDGETS.map((b) => {
    const members = chunks.filter((c) => c.row === b.id);
    const size = members.reduce((s, c) => s + c.gzip, 0);
    const over = members.length > 0 && kb(size) > b.kb * (1 + tolerance);
    const enforce = b.enforce !== false;
    return { id: b.id, label: b.label, budgetKb: b.kb, gzip: size, chunks: members.map((c) => c.name), enforce,
      status: !members.length ? 'none' : !over ? 'ok' : enforce ? 'FAIL' : 'warn' };
  });

  // Pages: inline head script, critical path, CSS.
  const pages = listFiles(dist, (n) => n.endsWith('.html'))
    .filter((p) => !excludes.some((x) => p.startsWith(x)))
    .map((page) => {
      const html = readFileSync(join(dist, page), 'utf8');
      const head = /<head[\s>][\s\S]*?<\/head>/i.exec(html)?.[0] ?? '';
      const inlineScripts = (scope) =>
        [...scope.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)]
          .filter(([, attrs, body]) => !/\bsrc\s*=/i.test(attrs) && body.trim() &&
            (!/\btype\s*=/i.test(attrs) || /\btype\s*=\s*["']?(module|text\/javascript)["']?/i.test(attrs)))
          .map(([, , body]) => body);
      const headScripts = inlineScripts(head);
      const inlineHead = headScripts.length ? gz(Buffer.from(headScripts.join('\n'))) : 0;
      const inlineAll = inlineScripts(html);
      const inlineJs = inlineAll.length ? gz(Buffer.from(inlineAll.join('\n'))) : 0;

      // Entry chunks: <script src> and modulepreload links into _astro/; stylesheets for CSS.
      const astroFile = (url, ext) => (url ? new RegExp(`/_astro/([^/?#]+\\${ext})(?:[?#]|$)`).exec(url)?.[1] : undefined);
      const attrOf = (tag, name) => new RegExp(`\\s${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s>]+))`, 'i').exec(tag)?.slice(1).find((v) => v !== undefined);
      const entries = new Set();
      const stylesheets = new Set();
      for (const [tag] of html.matchAll(/<script\b[^>]*>/gi)) {
        const name = astroFile(attrOf(tag, 'src'), '.js');
        if (name) entries.add(name);
      }
      for (const [tag] of html.matchAll(/<link\b[^>]*>/gi)) {
        const relAttr = (attrOf(tag, 'rel') ?? '').toLowerCase().split(/\s+/);
        const href = attrOf(tag, 'href');
        if (relAttr.includes('modulepreload')) {
          const name = astroFile(href, '.js');
          if (name) entries.add(name);
        } else if (relAttr.includes('stylesheet')) {
          const name = astroFile(href, '.css');
          if (name) stylesheets.add(name);
        }
      }
      for (const body of inlineAll) {
        for (const spec of staticImports(body)) {
          const name = astroFile(spec, '.js');
          if (name) entries.add(name);
        }
      }
      const closure = new Set();
      const visit = (name) => {
        if (closure.has(name) || !byName.has(name)) return;
        closure.add(name);
        for (const spec of byName.get(name)?.imports ?? []) {
          const target = basename(spec.split(/[?#]/)[0]);
          if (byName.has(target)) visit(target);
        }
      };
      for (const e of entries) visit(e);
      const critical = inlineJs + [...closure].reduce((s, n) => s + (byName.get(n)?.gzip ?? 0), 0);

      let css = 0;
      for (const name of stylesheets) {
        if (existsSync(join(astroDir, name))) css += gz(readFileSync(join(astroDir, name)));
      }
      const styles = [...html.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi)].map((m) => m[1]).join('\n');
      if (styles.trim()) css += gz(Buffer.from(styles));

      const check = (bytes, budget) => (kb(bytes) > budget * (1 + tolerance) ? 'FAIL' : 'ok');
      return {
        page, inlineHead, critical, criticalChunks: [...closure], css,
        status: {
          inlineHead: check(inlineHead, PAGE_BUDGETS.inlineHead),
          critical: check(critical, PAGE_BUDGETS.critical),
          css: check(css, PAGE_BUDGETS.css),
        },
      };
    });

  return { chunks, rows, pages, total, limitKb, tolerance, totalStatus: kb(total) > limitKb ? 'FAIL' : 'ok' };
}

function table(headers, rows) {
  const widths = headers.map((h, i) => Math.max(h.length, ...rows.map((r) => String(r[i]).length)));
  const fmtRow = (r) => r.map((c, i) => (i === 0 ? String(c).padEnd(widths[i]) : String(c).padStart(widths[i]))).join('  ');
  return [fmtRow(headers), widths.map((w) => '-'.repeat(w)).join('  '), ...rows.map(fmtRow)].join('\n');
}

function main() {
  let args;
  try {
    args = parseArgs({
      options: {
        dist: { type: 'string' },
        limit: { type: 'string', default: '350' },
        exclude: { type: 'string', multiple: true },
        skip: { type: 'string', multiple: true },
        tolerance: { type: 'string', default: '0.10' },
        json: { type: 'boolean', default: false },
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
  const limitKb = Number(args.limit);
  const tolerance = Number(args.tolerance);
  if (!(limitKb > 0) || !(tolerance >= 0)) {
    console.error('--limit must be > 0 and --tolerance >= 0');
    return 2;
  }
  const dist = resolve(args.dist ?? join(PROJECT_ROOT, 'dist'));
  if (!existsSync(dist)) {
    console.error(`FAIL  ${dist} not found; run \`npm run build\` first`);
    return 2;
  }

  const excludes = (args.exclude ?? ['demo/']).map((p) => p.replace(/\\/g, '/').replace(/^\.?\//, ''));
  const skipKeys = { 'inline-head': 'inlineHead', critical: 'critical', css: 'css' };
  const skip = new Set();
  for (const s of args.skip ?? []) {
    if (!skipKeys[s]) {
      console.error(`--skip takes ${Object.keys(skipKeys).join(', ')}; got ${JSON.stringify(s)}`);
      return 2;
    }
    skip.add(skipKeys[s]);
  }
  const r = measure(dist, tolerance, limitKb, excludes);
  for (const p of r.pages) for (const k of skip) p.status[k] = 'skip';
  const failures = [
    ...(r.totalStatus === 'FAIL' ? [`total ${fmt(r.total)} is above ${limitKb} KB`] : []),
    ...r.rows.filter((row) => row.status === 'FAIL')
      .map((row) => `${row.id} ${fmt(row.gzip)} is over ${row.budgetKb} KB + ${Math.round(tolerance * 100)}% (${row.chunks.join(', ')})`),
    ...r.pages.flatMap((p) => Object.entries(p.status).filter(([, s]) => s === 'FAIL')
      .map(([k]) => `${p.page} ${k} ${fmt(p[k])} is over ${PAGE_BUDGETS[k]} KB + ${Math.round(tolerance * 100)}%`)),
  ];
  const warnings = r.rows.filter((row) => row.status === 'warn')
    .map((row) => `${row.id} ${fmt(row.gzip)} is over its measured ${row.budgetKb} KB (${row.chunks.join(', ')})`);

  if (args.json) {
    console.log(JSON.stringify({ ...r, failures, warnings }, null, 2));
    return failures.length ? 1 : 0;
  }

  console.log(table(['chunk (dist/_astro)', 'raw', 'gzip', 'row'],
    r.chunks.map((c) => [c.name, fmt(c.raw), fmt(c.gzip), c.row ?? '-'])));
  console.log('');
  console.log(table(['budget row', 'budget', 'gzip', 'status'],
    r.rows.filter((row) => row.status !== 'none').map((row) => [`${row.id}: ${row.label}`, `${row.budgetKb} KB`, fmt(row.gzip), row.status])));
  const unassigned = r.chunks.filter((c) => !c.row);
  if (unassigned.length) console.log(`(not in a budget row, counted in the total only: ${unassigned.map((c) => c.name).join(', ')})`);
  console.log('');
  if (r.pages.length) {
    console.log(table(['page', 'inline head', 'critical path', 'css'],
      r.pages.map((p) => [p.page, `${fmt(p.inlineHead)} ${p.status.inlineHead}`, `${fmt(p.critical)} ${p.status.critical}`, `${fmt(p.css)} ${p.status.css}`])));
    console.log(`(page budgets: inline head ${PAGE_BUDGETS.inlineHead} KB, critical path ${PAGE_BUDGETS.critical} KB, CSS ${PAGE_BUDGETS.css} KB)`);
    console.log('');
  }
  for (const w of warnings) console.warn(`warn  ${w}`);
  for (const f of failures) console.error(`FAIL  ${f}`);
  console.log(`size-gate: ${r.chunks.length} chunk(s), total ${fmt(r.total)} of ${limitKb} KB ${r.totalStatus}; ${failures.length} failure(s), ${warnings.length} warning(s)`);
  return failures.length ? 1 : 0;
}

if (import.meta.main) process.exitCode = main();
