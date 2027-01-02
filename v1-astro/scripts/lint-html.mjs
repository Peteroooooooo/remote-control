#!/usr/bin/env node
// lint-html: structural and wording checks on the built pages (DESIGN.md section 6).
//
// Parses every `dist/**/*.html` (except `demo/`, the upstream demo copied verbatim) with parse5
// and checks:
//   ports      every `7842/UDP` has `7843/UDP` within 120 characters of page text
//   demo-link  every link to the demo (`…/demo/`, or the upstream demo URL) has the demo caveat
//              text inside its parent element
//   img        no <img> (or <picture><source>) whose src, srcset, alt or title mentions
//              App Store or TestFlight
//   h1         exactly one <h1>
//   section    every <section> has aria-labelledby, and each id it names exists
//   ids        no duplicate (or empty) id attributes
//   dom        at most 2,500 elements per page, 400 per <section> (network 500) (DESIGN.md
//              section 5)
// Contents of <template>, <script> and <style> are ignored; <noscript> content is checked.
//
// Usage: node scripts/lint-html.mjs [--dist <dir>] [--exclude <prefix>]... [--root <dir>]
//                                   [--port-window <n>] [--caveat-depth <n>] [--verbose]
// Exit codes: 0 pass, 1 a check failed, 2 no dist folder or bad arguments.

import { parseArgs } from 'node:util';
import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parse } from 'parse5';
import { PROJECT_ROOT, importTs, listFiles } from './lib/load-ts.mjs';

// DESIGN.md 2.7 `shared.demoCaveat`; the live values from src/lib/ui-copy.ts are added at run time.
const DEFAULT_CAVEATS = [
  '网页交互预览：大厅界面的网页模拟，含少量 v0.5.6 尚未提供的功能（如虚拟显示器）。',
  'Interactive web preview: a web mock-up of the lobby. It shows a few features that are not in v0.5.6, such as virtual displays.',
];
const DEFAULT_DEMO_URL = 'https://peteroooooooo.github.io/remote-control/';
const DOM_PAGE_MAX = 2500;
const DOM_SECTION_MAX = { default: 400, network: 500 };
const APP_STORE_RE = /app[\s_-]*store|testflight/i;
const SKIP_TEXT = new Set(['script', 'style', 'template']);

const HELP = `Usage: node scripts/lint-html.mjs [options]

  --dist <dir>          built site (default: <root>/dist)
  --exclude <prefix>    skip pages whose dist-relative path starts with this; repeatable
                        (default: demo/)
  --root <dir>          project root, used for src/lib/ui-copy.ts and src/lib/release.ts
                        (default: this repo)
  --port-window <n>     characters allowed between 7842/UDP and 7843/UDP (default 120)
  --caveat-depth <n>    1 = the caveat must be in the link's parent element, 2 = grandparent...
                        (default 1)
  --verbose             list every page checked
`;

const norm = (s) => s.replace(/\s+/g, ' ').trim();
const attr = (node, name) => node.attrs?.find((a) => a.name === name)?.value;
const line = (node) => node.sourceCodeLocation?.startLine ?? 0;

/** Depth-first walk over element nodes, skipping <template> content. */
function walkElements(node, visit) {
  for (const child of node.childNodes ?? []) {
    if (!child.tagName) continue;
    visit(child);
    walkElements(child, visit);
  }
}

/** Text content, ignoring script, style and template. Text nodes are joined with spaces. */
function textOf(node) {
  const parts = [];
  const walk = (n) => {
    for (const child of n.childNodes ?? []) {
      if (child.nodeName === '#text') parts.push(child.value);
      else if (child.tagName && !SKIP_TEXT.has(child.tagName)) walk(child);
    }
  };
  walk(node);
  return norm(parts.join(' '));
}

function countElements(node) {
  let n = 0;
  walkElements(node, () => {
    n += 1;
  });
  return n;
}

function isDemoHref(href, demoUrl) {
  let url;
  try {
    url = new URL(href, 'https://site.invalid/page/');
  } catch {
    return false;
  }
  if (url.origin === 'https://site.invalid') return /\/demo\/(index\.html)?$/.test(url.pathname);
  const demo = new URL(demoUrl);
  const path = (p) => p.replace(/\/(index\.html)?$/, '');
  return url.origin === demo.origin && path(url.pathname) === path(demo.pathname);
}

/** Lint one page; returns `[{ line, rule, message }]`. */
export function lintPage(html, opts) {
  const { caveats, demoUrl, portWindow = 120, caveatDepth = 1 } = opts;
  const doc = parse(html, { scriptingEnabled: false, sourceCodeLocationInfo: true });
  const problems = [];
  const report = (node, rule, message) => problems.push({ line: node ? line(node) : 0, rule, message });

  const elements = [];
  const parents = new Map();
  const track = (node) => {
    for (const child of node.childNodes ?? []) {
      if (!child.tagName) continue;
      parents.set(child, node);
      elements.push(child);
      track(child);
    }
  };
  track(doc);

  // ports
  const text = textOf(doc);
  for (const m of text.matchAll(/7842\/UDP/g)) {
    const from = Math.max(0, m.index - portWindow - '7843/UDP'.length);
    const window = text.slice(from, m.index + m[0].length + portWindow + '7843/UDP'.length);
    if (!window.includes('7843/UDP')) {
      const excerpt = text.slice(Math.max(0, m.index - 40), m.index + 48);
      report(null, 'ports', `7842/UDP without 7843/UDP within ${portWindow} characters: "…${excerpt}…"`);
    }
  }

  // ids (collected first; section checks use them)
  const ids = new Map();
  for (const el of elements) {
    const id = attr(el, 'id');
    if (id === undefined) continue;
    if (id.trim() === '') {
      report(el, 'ids', `<${el.tagName}> has an empty id`);
      continue;
    }
    if (!ids.has(id)) ids.set(id, []);
    ids.get(id).push(el);
  }
  for (const [id, els] of ids) {
    if (els.length > 1) report(els[1], 'ids', `duplicate id "${id}" on lines ${els.map(line).join(', ')}`);
  }

  // h1
  const h1s = elements.filter((el) => el.tagName === 'h1');
  if (h1s.length !== 1) {
    report(h1s[1] ?? null, 'h1', `expected exactly one <h1>, found ${h1s.length}${h1s.length ? ` (lines ${h1s.map(line).join(', ')})` : ''}`);
  }

  // section, dom
  const pageCount = elements.length;
  if (pageCount > DOM_PAGE_MAX) report(null, 'dom', `${pageCount} elements on the page (budget ${DOM_PAGE_MAX})`);
  for (const el of elements) {
    if (el.tagName !== 'section') continue;
    const sid = attr(el, 'id') ?? '';
    const label = sid ? `<section id="${sid}">` : '<section>';
    const labelledby = attr(el, 'aria-labelledby');
    if (!labelledby || !labelledby.trim()) report(el, 'section', `${label} has no aria-labelledby`);
    else {
      for (const ref of labelledby.trim().split(/\s+/)) {
        if (!ids.has(ref)) report(el, 'section', `${label} aria-labelledby="${ref}" names no element`);
      }
    }
    const max = DOM_SECTION_MAX[sid] ?? DOM_SECTION_MAX.default;
    const n = 1 + countElements(el);
    if (n > max) report(el, 'dom', `${label} has ${n} elements (budget ${max})`);
  }

  // img
  for (const el of elements) {
    const isImg = el.tagName === 'img';
    const isSource = el.tagName === 'source' && parents.get(el)?.tagName === 'picture';
    if (!isImg && !isSource) continue;
    for (const name of ['src', 'srcset', 'alt', 'title']) {
      const value = attr(el, name);
      if (value && APP_STORE_RE.test(value)) report(el, 'img', `<${el.tagName} ${name}="${value}"> mentions App Store or TestFlight`);
    }
  }

  // demo-link
  const caveatTexts = caveats.map(norm).filter(Boolean);
  for (const el of elements) {
    if (el.tagName !== 'a') continue;
    const href = attr(el, 'href');
    if (!href || !isDemoHref(href, demoUrl)) continue;
    let container = el;
    for (let i = 0; i < caveatDepth && parents.get(container)?.tagName; i++) container = parents.get(container);
    const where = textOf(container);
    if (!caveatTexts.some((c) => where.includes(c))) {
      report(el, 'demo-link', `link to ${href} ("${textOf(el)}") has no demo caveat in its <${container.tagName}>`);
    }
  }

  return problems.sort((a, b) => a.line - b.line);
}

async function liveValues(root) {
  const caveats = [...DEFAULT_CAVEATS];
  let demoUrl = DEFAULT_DEMO_URL;
  const ui = join(root, 'src', 'lib', 'ui-copy.ts');
  if (existsSync(ui)) {
    const { mod } = await importTs(ui);
    for (const lang of ['zh', 'en']) {
      const c = mod?.shared?.[lang]?.demoCaveat;
      if (typeof c === 'string' && !caveats.includes(c)) caveats.push(c);
    }
  }
  const release = join(root, 'src', 'lib', 'release.ts');
  if (existsSync(release)) {
    const { mod } = await importTs(release);
    if (typeof mod?.DEMO_URL === 'string') demoUrl = mod.DEMO_URL;
  }
  return { caveats, demoUrl };
}

async function main() {
  let args;
  try {
    args = parseArgs({
      options: {
        dist: { type: 'string' },
        exclude: { type: 'string', multiple: true },
        root: { type: 'string' },
        'port-window': { type: 'string', default: '120' },
        'caveat-depth': { type: 'string', default: '1' },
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
  const portWindow = Number(args['port-window']);
  const caveatDepth = Number(args['caveat-depth']);
  if (!Number.isInteger(portWindow) || portWindow < 0 || !Number.isInteger(caveatDepth) || caveatDepth < 1) {
    console.error('--port-window must be an integer >= 0 and --caveat-depth an integer >= 1');
    return 2;
  }

  const root = resolve(args.root ?? PROJECT_ROOT);
  const dist = resolve(args.dist ?? join(root, 'dist'));
  if (!existsSync(dist)) {
    console.error(`FAIL  ${dist} not found; run \`npm run build\` first`);
    return 2;
  }
  const excludes = (args.exclude ?? ['demo/']).map((p) => p.replace(/\\/g, '/').replace(/^\.?\//, ''));
  const pages = listFiles(dist, (name) => name.endsWith('.html')).filter((p) => !excludes.some((x) => p.startsWith(x)));
  const opts = { ...(await liveValues(root)), portWindow, caveatDepth };

  let failures = 0;
  for (const page of pages) {
    const problems = lintPage(readFileSync(join(dist, page), 'utf8'), opts);
    if (args.verbose && !problems.length) console.log(`ok    ${page}`);
    for (const p of problems) {
      failures += 1;
      console.error(`FAIL  ${page}${p.line ? `:${p.line}` : ''}  [${p.rule}] ${p.message}`);
    }
  }
  console.log(`lint-html: ${pages.length} page(s) in ${dist}, ${failures} problem(s)${excludes.length ? `; skipped ${excludes.join(', ')}` : ''}`);
  return failures ? 1 : 0;
}

if (import.meta.main) process.exitCode = await main();
