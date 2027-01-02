// Tests for the QA scripts in scripts/ (DESIGN.md section 6), run against scripts/fixtures/ and
// against small dist folders generated in a temp directory.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { unescapeRust } from '../scripts/check-replay-strings.mjs';
import { findClaims } from '../scripts/lint-claims.mjs';
import { lintPage } from '../scripts/lint-html.mjs';
import { chunkToken, staticImports, assignRow } from '../scripts/size-gate.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const FIX = join(ROOT, 'scripts', 'fixtures');
const UPSTREAM = process.env.RC_UPSTREAM ?? 'D:/AI/github/remote-control-ios';

function run(script, ...args) {
  const r = spawnSync(process.execPath, [join(ROOT, 'scripts', script), ...args], { cwd: ROOT, encoding: 'utf8' });
  return { code: r.status, out: `${r.stdout}${r.stderr}` };
}

const failLines = (out) => out.split('\n').filter((l) => l.startsWith('FAIL'));

const hasUpstream = spawnSync('git', ['-C', UPSTREAM, 'rev-parse', '--verify', '--quiet', 'tags/v0.5.6^{commit}'], {
  encoding: 'utf8',
}).status === 0;

function tempDir(t) {
  const dir = mkdtempSync(join(tmpdir(), 'rc-qa-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function write(dir, rel, content) {
  const file = join(dir, rel);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, content);
}

/** Deterministic, nearly incompressible JS of about `bytes` characters. */
function noiseModule(bytes, seed = 1, prefix = '') {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  let x = seed >>> 0;
  let s = '';
  for (let i = 0; i < bytes; i++) {
    x = (Math.imul(x, 1664525) + 1013904223) >>> 0;
    s += alphabet[x >>> 26];
  }
  return `${prefix}export const d="${s}";\n`;
}

// check-replay-strings

test('unescapeRust undoes Rust string escapes', () => {
  assert.equal(unescapeRust(String.raw`click \"Allow Control\" now`), 'click "Allow Control" now');
  assert.equal(unescapeRust(String.raw`a\\nb`), String.raw`a\nb`);
  assert.equal(unescapeRust(String.raw`a\nb\tc`), 'a\nb\tc');
  assert.equal(unescapeRust('one \\\n        two'), 'one two');
  assert.equal(unescapeRust(String.raw`\u{1F600} \x41 \q`), '\u{1F600} A \\q');
});

test('check-replay-strings passes real upstream strings', { skip: !hasUpstream && `no upstream at ${UPSTREAM}` }, () => {
  const r = run('check-replay-strings.mjs', '--root', join(FIX, 'replay', 'pass'), '--upstream', UPSTREAM);
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /8 app string\(s\), 8 checked/);
});

test('check-replay-strings fails on a reworded string, a malformed entry and missing coverage', { skip: !hasUpstream && `no upstream at ${UPSTREAM}` }, () => {
  const r = run('check-replay-strings.mjs', '--root', join(FIX, 'replay', 'fail'), '--upstream', UPSTREAM);
  assert.equal(r.code, 1, r.out);
  const fails = failLines(r.out);
  assert.equal(fails.length, 3, r.out);
  assert.ok(fails.some((l) => l.includes('appStrings[0]') && l.includes('not found in apps/remote-control/src/term.rs')));
  assert.ok(fails.some((l) => l.includes('appStrings[1]') && l.includes('missing or invalid file')));
  assert.ok(fails.some((l) => l.includes('network/copy.ts') && l.includes('doctor titles')));
});

test('check-replay-strings only warns for stubs unless --strict', () => {
  const dir = join(FIX, 'replay', 'stub');
  const loose = run('check-replay-strings.mjs', '--root', dir, '--upstream', UPSTREAM);
  assert.equal(loose.code, 0, loose.out);
  assert.equal(loose.out.match(/^warn/gm)?.length, 3, loose.out);
  const strict = run('check-replay-strings.mjs', '--root', dir, '--upstream', UPSTREAM, '--strict');
  assert.equal(strict.code, 1, strict.out);
  assert.equal(failLines(strict.out).length, 3, strict.out);
});

test('check-replay-strings exits 2 when the upstream is unreadable', (t) => {
  const r = run('check-replay-strings.mjs', '--root', join(FIX, 'replay', 'pass'), '--upstream', tempDir(t));
  assert.equal(r.code, 2, r.out);
});

// lint-claims

test('findClaims applies substrings, whole words and the user-count regex', () => {
  assert.deepEqual(findClaims('Runs on MACOS'), ['macOS']);
  assert.deepEqual(findClaims('App\u00a0Store'), ['App Store']);
  assert.deepEqual(findClaims('MIT license'), ['MIT']);
  assert.deepEqual(findClaims('MIT许可'), ['MIT']);
  assert.deepEqual(findClaims('SUBMIT, MITM, the cursor'), []);
  assert.deepEqual(findClaims('5000 users'), ['user count "5000 users"']);
  assert.deepEqual(findClaims('3 万 用户'), ['user count "3 万 用户"']);
  assert.deepEqual(findClaims('members and guests are users'), []);
});

test('lint-claims passes allow-listed strings and skipped keys', () => {
  const r = run('lint-claims.mjs', '--root', join(FIX, 'claims', 'pass'));
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /6 allowed hit\(s\)/);
});

test('lint-claims fails every denied string', () => {
  const r = run('lint-claims.mjs', '--root', join(FIX, 'claims', 'fail'));
  assert.equal(r.code, 1, r.out);
  const fails = failLines(r.out);
  assert.equal(fails.length, 15, r.out);
  for (let i = 0; i < 6; i++) assert.ok(fails.some((l) => l.includes(`copy.zh.bad[${i}]`)), `zh.bad[${i}]`);
  for (let i = 0; i < 9; i++) assert.ok(fails.some((l) => l.includes(`copy.en.bad[${i}]`)), `en.bad[${i}]`);
  assert.ok(!fails.some((l) => l.includes('copy.en.ok')));
});

test('lint-claims rejects a malformed allow-list', (t) => {
  const dir = tempDir(t);
  write(dir, 'allow.json', '{"allow": [{"where": "no text"}]}');
  const r = run('lint-claims.mjs', '--root', join(FIX, 'claims', 'pass'), '--allow', join(dir, 'allow.json'));
  assert.equal(r.code, 2, r.out);
});

test('lint-claims passes when no copy files exist yet', (t) => {
  const r = run('lint-claims.mjs', '--root', tempDir(t));
  assert.equal(r.code, 0, r.out);
});

// lint-html

test('lint-html passes the good pages and skips demo/', () => {
  const r = run('lint-html.mjs', '--dist', join(FIX, 'html', 'pass'));
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /2 page\(s\)/);
  const all = run('lint-html.mjs', '--dist', join(FIX, 'html', 'pass'), '--exclude', 'none/');
  assert.equal(all.code, 1, all.out);
  assert.ok(failLines(all.out).every((l) => l.includes('demo/index.html')));
});

test('lint-html reports each rule on the bad page', () => {
  const r = run('lint-html.mjs', '--dist', join(FIX, 'html', 'fail'));
  assert.equal(r.code, 1, r.out);
  const count = (rule) => failLines(r.out).filter((l) => l.includes(`[${rule}]`)).length;
  assert.deepEqual(
    { ports: count('ports'), demo: count('demo-link'), img: count('img'), h1: count('h1'), section: count('section'), ids: count('ids') },
    { ports: 1, demo: 2, img: 2, h1: 1, section: 2, ids: 2 },
    r.out,
  );
  const deeper = run('lint-html.mjs', '--dist', join(FIX, 'html', 'fail'), '--caveat-depth', '2');
  assert.equal(failLines(deeper.out).filter((l) => l.includes('[demo-link]')).length, 1, deeper.out);
});

test('lint-html measures the port distance and DOM budgets', () => {
  const opts = { caveats: [], demoUrl: 'https://peteroooooooo.github.io/remote-control/' };
  const page = (body) => `<!DOCTYPE html><html><head><title>t</title></head><body><h1 id="h">x</h1>${body}</body></html>`;
  const near = lintPage(page(`<p>7843/UDP ${'x'.repeat(100)} 7842/UDP</p>`), opts);
  assert.equal(near.filter((p) => p.rule === 'ports').length, 0);
  const far = lintPage(page(`<p>7843/UDP ${'x'.repeat(130)} 7842/UDP</p>`), opts);
  assert.equal(far.filter((p) => p.rule === 'ports').length, 1);
  const big = lintPage(page(`<section id="network" aria-labelledby="h">${'<i></i>'.repeat(450)}</section>`), opts);
  assert.equal(big.filter((p) => p.rule === 'dom').length, 0);
  const bigger = lintPage(page(`<section id="relay" aria-labelledby="h">${'<i></i>'.repeat(450)}</section>${'<b></b>'.repeat(2100)}`), opts);
  assert.equal(bigger.filter((p) => p.rule === 'dom').length, 2);
});

test('lint-html exits 2 without a dist folder', (t) => {
  const r = run('lint-html.mjs', '--dist', join(tempDir(t), 'missing'));
  assert.equal(r.code, 2, r.out);
});

// size-gate

test('size-gate maps chunk names and static imports', () => {
  assert.equal(chunkToken('Hero.astro_astro_type_script_index_0_lang.Ab12Cd34.js'), 'hero');
  assert.equal(chunkToken('pathlab-gl.Ab12Cd34.js'), 'pathlab-gl');
  assert.equal(chunkToken('three.module.Ab12Cd34.js'), 'three');
  assert.equal(assignRow('loupe.Ab12Cd34.js', ''), 'desktop');
  assert.equal(assignRow('index.Ab12Cd34.js', '/*! GSAP 3.15.1 GreenSock */'), 'gsap');
  assert.equal(assignRow('index.Ab12Cd34.js', 'const x=1'), null);
  assert.deepEqual(
    staticImports('import{a as b}from"./motion.X.js";import"./side.Y.js";export*from"./re.Z.js";const m=import("./lazy.W.js");'),
    ['./motion.X.js', './side.Y.js', './re.Z.js'],
  );
});

function sizeDist(t, { bigHero = false, heroOnPage = false } = {}) {
  const dist = tempDir(t);
  write(dist, '_astro/Base.astro_astro_type_script_index_0_lang.AAAAAAAA.js', 'import{m}from"./motion.BBBBBBBB.js";m();const g=()=>import("./index.DDDDDDDD.js");');
  write(dist, '_astro/motion.BBBBBBBB.js', noiseModule(3000, 2));
  write(dist, '_astro/hero.CCCCCCCC.js', noiseModule(bigHero ? 25000 : 4000, 3));
  write(dist, '_astro/index.DDDDDDDD.js', noiseModule(42000, 4, '/*! GSAP 3.15.1 https://gsap.com GreenSock */\n'));
  write(dist, '_astro/misc.EEEEEEEE.js', noiseModule(1000, 5));
  write(dist, '_astro/page.FFFFFFFF.css', 'body{margin:0}');
  const heroTag = heroOnPage ? '<script type="module" src="/_astro/hero.CCCCCCCC.js"></script>' : '';
  write(dist, 'index.html', `<!DOCTYPE html><html><head><script>document.documentElement.className='js'</script>
<link rel="stylesheet" href="/_astro/page.FFFFFFFF.css"><link href="/_astro/motion.BBBBBBBB.js" rel="modulepreload">
<style>h1{color:red}</style></head><body><h1>x</h1>
<script type="module" src="/_astro/Base.astro_astro_type_script_index_0_lang.AAAAAAAA.js"></script>${heroTag}</body></html>`);
  write(dist, 'demo/index.html', `<script>${noiseModule(5000, 6)}</script>`);
  return dist;
}

test('size-gate passes within budget and warns on vendor rows', (t) => {
  const r = run('size-gate.mjs', '--dist', sizeDist(t));
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /warn {2}gsap/);
  assert.match(r.out, /not in a budget row.*misc\.EEEEEEEE\.js/);
});

test('size-gate fails a section row over budget + 10%', (t) => {
  const r = run('size-gate.mjs', '--dist', sizeDist(t, { bigHero: true }));
  assert.equal(r.code, 1, r.out);
  assert.equal(failLines(r.out).length, 1, r.out);
  assert.match(failLines(r.out)[0], /^FAIL {2}hero /);
});

test('size-gate fails the total limit', (t) => {
  const r = run('size-gate.mjs', '--dist', sizeDist(t), '--limit', '20');
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /FAIL {2}total/);
});

test('size-gate follows the critical path and honours --skip', (t) => {
  const dist = sizeDist(t, { heroOnPage: true, bigHero: false });
  const json = JSON.parse(run('size-gate.mjs', '--dist', dist, '--json').out);
  const page = json.pages.find((p) => p.page === 'index.html');
  assert.deepEqual(page.criticalChunks.sort(), ['Base.astro_astro_type_script_index_0_lang.AAAAAAAA.js', 'hero.CCCCCCCC.js', 'motion.BBBBBBBB.js']);
  assert.equal(json.pages.length, 1, 'demo/ is skipped');
  const strictBudget = run('size-gate.mjs', '--dist', sizeDist(t, { heroOnPage: true, bigHero: true }));
  assert.match(strictBudget.out, /FAIL {2}index\.html critical/);
  const skipped = run('size-gate.mjs', '--dist', sizeDist(t, { heroOnPage: true, bigHero: true }), '--skip', 'critical');
  assert.doesNotMatch(skipped.out, /FAIL {2}index\.html critical/);
});

test('size-gate exits 2 without a dist folder', (t) => {
  const r = run('size-gate.mjs', '--dist', join(tempDir(t), 'missing'));
  assert.equal(r.code, 2, r.out);
});
