// Screenshot helper for visual QA, driving the system Chrome through playwright-core.
//
// Usage:
//   node scripts/shot.mjs <path-or-url> <out.png> [options]
//
// Options:
//   --width <px>        viewport width (default 1440)
//   --height <px>       viewport height (default 900)
//   --mobile            390x844 viewport, DPR 3, touch, mobile UA
//   --full              full-page screenshot
//   --selector <css>    scroll element into view and screenshot only that element
//   --scroll <px>       scroll the window to this y before the shot
//   --wait <ms>         extra wait after load/scroll (default 1200)
//   --reduced           emulate prefers-reduced-motion: reduce
//   --click <css>       click an element before the shot (repeatable)
//   --base <url>        server origin (default http://localhost:4321)
//   --live-api          let release-client.ts hit the real GitHub API (default: serve the
//                       snapshot in scripts/fixtures/github-api/, so shots are deterministic and
//                       do not burn the 60 requests/hour unauthenticated limit and log 403s)
//
// Console errors and failed requests are printed so builders can catch runtime bugs.

import { chromium } from 'playwright-core';
import { mkdirSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const FIXTURES = resolve(dirname(fileURLToPath(import.meta.url)), 'fixtures', 'github-api');

const CHROME = process.env.CHROME_PATH || 'C:/Program Files/Google/Chrome/Application/chrome.exe';

// C: is nearly full on this machine; keep Chrome's throwaway profiles on D:.
if (!process.env.RC_KEEP_TEMP) {
  const tmp = 'D:/AI/cache/tmp';
  mkdirSync(tmp, { recursive: true });
  process.env.TEMP = process.env.TMP = tmp;
}

function parseArgs(argv) {
  const opts = { width: 1440, height: 900, wait: 1200, clicks: [], base: 'http://localhost:4321' };
  const pos = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => argv[++i];
    if (a === '--width') opts.width = Number(next());
    else if (a === '--height') opts.height = Number(next());
    else if (a === '--mobile') opts.mobile = true;
    else if (a === '--full') opts.full = true;
    else if (a === '--selector') opts.selector = next();
    else if (a === '--scroll') opts.scroll = Number(next());
    else if (a === '--wait') opts.wait = Number(next());
    else if (a === '--reduced') opts.reduced = true;
    else if (a === '--click') opts.clicks.push(next());
    else if (a === '--base') opts.base = next();
    else if (a === '--live-api') opts.liveApi = true;
    else pos.push(a);
  }
  if (pos.length < 2) {
    console.error('usage: node scripts/shot.mjs <path-or-url> <out.png> [options]');
    process.exit(2);
  }
  // Git Bash rewrites "/en/" into "C:/Program Files/Git/en/"; undo that.
  const raw = pos[0].replace(/^[A-Za-z]:[\\/].*?[\\/]Git(?=[\\/]|$)/i, '').replace(/\\/g, '/');
  opts.target = /^https?:/.test(raw) ? raw : opts.base.replace(/\/$/, '') + '/' + raw.replace(/^\//, '');
  opts.out = resolve(pos[1]);
  return opts;
}

const opts = parseArgs(process.argv.slice(2));
const browser = await chromium.launch({
  executablePath: CHROME,
  args: ['--enable-gpu-rasterization', '--ignore-gpu-blocklist', '--use-angle=d3d11'],
});
const context = await browser.newContext(
  opts.mobile
    ? {
        viewport: { width: 390, height: 844 },
        deviceScaleFactor: 3,
        isMobile: true,
        hasTouch: true,
        userAgent:
          'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36',
        reducedMotion: opts.reduced ? 'reduce' : 'no-preference',
      }
    : {
        viewport: { width: opts.width, height: opts.height },
        deviceScaleFactor: 1,
        reducedMotion: opts.reduced ? 'reduce' : 'no-preference',
      },
);
const page = await context.newPage();
if (!opts.liveApi) {
  const json = (file) => ({
    status: 200,
    contentType: 'application/json; charset=utf-8',
    headers: { 'access-control-allow-origin': '*' },
    body: readFileSync(resolve(FIXTURES, file), 'utf8'),
  });
  await page.route('https://api.github.com/**', (route) => {
    const path = new URL(route.request().url()).pathname.replace(/\/$/, '');
    if (path.endsWith('/releases')) return route.fulfill(json('releases.json'));
    if (/^\/repos\/[^/]+\/[^/]+$/.test(path)) return route.fulfill(json('repo.json'));
    return route.fulfill({ status: 404, body: '{}' });
  });
}
const problems = [];
page.on('console', (m) => {
  if (m.type() === 'error' || m.type() === 'warning') problems.push(`[console.${m.type()}] ${m.text()}`);
});
page.on('pageerror', (e) => problems.push(`[pageerror] ${e.message}`));
page.on('requestfailed', (r) => problems.push(`[requestfailed] ${r.url()} ${r.failure()?.errorText ?? ''}`));
page.on('response', (r) => {
  if (r.status() >= 400) problems.push(`[http ${r.status()}] ${r.url()}`);
});

await page.goto(opts.target, { waitUntil: 'networkidle', timeout: 60000 });
if (opts.full) {
  // Walk the page once so scroll-triggered reveals and lazy sections run before the full shot.
  await page.evaluate(async () => {
    const step = Math.max(200, Math.floor(innerHeight * 0.8));
    for (let y = 0; y < document.documentElement.scrollHeight; y += step) {
      window.scrollTo({ top: y, behavior: 'instant' });
      await new Promise((r) => setTimeout(r, 120));
    }
    window.scrollTo({ top: 0, behavior: 'instant' });
  });
}
if (opts.scroll != null) {
  await page.evaluate((y) => window.scrollTo({ top: y, behavior: 'instant' }), opts.scroll);
}
for (const sel of opts.clicks) {
  await page.click(sel);
  await page.waitForTimeout(400);
}
let target = page;
if (opts.selector) {
  const el = page.locator(opts.selector).first();
  await el.scrollIntoViewIfNeeded();
  target = el;
}
await page.waitForTimeout(opts.wait);
mkdirSync(dirname(opts.out), { recursive: true });
await target.screenshot({ path: opts.out, fullPage: opts.selector ? undefined : !!opts.full });
console.log(`saved ${opts.out}`);
if (problems.length) {
  console.log(`problems (${problems.length}):`);
  for (const p of problems) console.log('  ' + p);
} else {
  console.log('no console errors');
}
await browser.close();
