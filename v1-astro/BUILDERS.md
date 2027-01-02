# BUILDERS.md: section builder guide

Read DESIGN.md §0, §1, your own §3 entry, and §4–5. Product truth is in `research/facts.md`. You own only
`src/sections/<id>/`. Everything else (lib, components, styles, scripts) belongs to the lead: ask, don't edit.

## Environment

```sh
export PATH="/d/Programs/nodejs:$PATH"; export npm_config_cache=D:/AI/cache/npm; cd /d/AI/projects/remote-control-site
```

- The shared dev server is already running at http://localhost:4321 (hot reload). Do not start another,
  and do not run `astro build`/`astro preview` (`dist/` is shared). Write files with Write/Edit (Bash
  heredocs mangle backslashes here). Do not install dependencies; three, gsap, lenis, @noble/hashes exist.

## Your files

- `<Id>.astro`: delete the `// STUB` line and the `.stub` box. Keep exactly one root
  `<section id="<id>" class="section[ section--band]" aria-labelledby="<id>-h">` with one `<h2 id="<id>-h">`
  (hero: the page's only `<h1 id="hero-h">`); internal headings `h3`. Props: `{ lang: Lang; release: Releases }`.
- `copy.ts`: paste the §3 block word for word as `export const copy = { zh, en } as const`. Plain data
  only (no enums, `.astro`/CSS imports, `import.meta.env`). Quoted app strings go in
  `export const appStrings: AppString[]` (`../../lib/sources.ts`); agent, network and fleet must have them.
- `<id>.ts`: the client script. Load it with `<script>import './<id>.ts';</script>` in the `.astro`.
  Name lazy modules after their §5 budget row (`loupe.ts`, `rs.ts`, `replay.ts`, `codes.ts`,
  `pathlab-gl.ts`), because size-gate assigns chunks by file name.
- Styles: a scoped `<style>` in the `.astro`, using tokens (`var(--sky)`, `--space-*`, `--r-*`,
  `--fs-*`, `--dur-*`, `--ease-*`). No global selectors: `:global()` is allowed only on
  `html[data-os]`, `html[data-motion]` or `html.js`, and only in front of your own classes. Do not
  restyle the shared classes (`.container .section .label .h2 .h3 .lead .prose .small .btn .app-btn
  .chip .card .panel .win .term .kbd .mono .visually-hidden .spill`); extend them with your own classes.
  The `.win` markup is `.win > .win__bar > .win__title`, then `.term` or `.win__body`. CSS draws the
  `— □ ×` glyphs and the `> ` prompt on `.t-in`. Use `data-lenis-prevent` on inner scrollers.
  Reveals: add `data-reveal` (plus `data-reveal-group` on a parent for stagger); `SectionHead` already does.

## Components (import paths are relative to `src/sections/<id>/<Id>.astro`)

```astro
import SectionHead from '../../components/SectionHead.astro'; // id label title lead? align?='start'|'center' class?; slot after lead; uses rich()
import Tag from '../../components/Tag.astro';                 // kind='illustration'|'illustrative'|'simulated'|'prerelease' lang
import SourceChip from '../../components/SourceChip.astro';   // file tag?='v0.5.6' label? lang
import CodeBlock from '../../components/CodeBlock.astro';     // code lang?='powershell'|'yaml'|'bat'|'text' title? copy?=true locale id?
import Keycap from '../../components/Keycap.astro';           // keys={['Ctrl','Alt','Del']}
import LobbyRow from '../../components/LobbyRow.astro';       // name status tier='mine'|'trusted'|'temp' device='laptop'|'desktop' online?=true action? extra? interactive?
import ConsentPopup from '../../components/ConsentPopup.astro'; // lang name kind='trusted'|'temp-code'|'temp-lan' seconds?=30 interactive?
import Icon from '../../components/Icon.astro';               // name size?=20 label? (aria-hidden without label)
import DownloadCta from '../../components/DownloadCta.astro'; // hero only: lang release size='lg'
```

- `LobbyRow` is sized in em (16 px design; set `font-size` on the replica); wrap each group's rows in their own element
  (siblings merge into one card); `.is-pressed` = pressed; hooks `[data-lobby-row]`, `data-tier`, `data-online`.
  `ConsentPopup` hooks: `[data-consent]`, `[data-consent-count]`, `[data-consent-bar]` (`--left` 0..1), `[data-consent-answer]`.
- Icon names: laptop desktop phone tablet monitors terminal agent relay public-node direct-path relay-path key code shard
  waveform clipboard lock shield download mirror docker github copy check external arrow-right play pause replay step
  warn info close pen keyboard trackpad menu star plus more link settings devices. Copy buttons: any
  `data-copy="literal"` or `data-copy="#id"` element works (global handler).

## Lib helpers

```ts
import { type Lang, pick, rich, plain, fill, fmtNumber, withBase, demoPath, repoDoc } from '../../lib/i18n.ts';
<p set:html={rich(c.lead)} />            // escapes, then `code` -> <code>
fill(c.meta, { version: r.windows.version, size: formatSize(r.windows.size) });
import { type Releases, formatSize, formatDate, shortHash, cnbUrl, RELEASES_URL, RELAY_IMAGE } from '../../lib/release.ts';
// release.windows|android|ios: { version, tag, size, url, sha256, cnbUrl, publishedAt }; release.stars may be null.
// Live refresh: data-rc-version|size|date|href|sha="windows|android|ios" (full list: header of src/lib/release-client.ts).
import { shared } from '../../lib/ui-copy.ts';              // illustration, simulated, pause, play, replay, copy, demoCaveat …
import { srcUrl, SOURCE_TAG, IOS_TAG, type AppString } from '../../lib/sources.ts';

// client script (<id>.ts)
import { onReady, onVisible, nearViewport, rafLoop, bindPause, announce, reducedMotion, deviceTier, EASE, DUR, loadGsap } from '../../lib/motion.ts';
onReady(() => {
  const root = document.getElementById('network'); if (!root) return;
  const lang = document.documentElement.lang.startsWith('zh') ? 'zh' : 'en';
  nearViewport(root, () => import('./pathlab-gl.ts').then((m) => m.start(root)));  // once, 600px ahead
  const off = onVisible(el, (v) => v ? enter() : leave(), { threshold: 0.15 });
  const loop = rafLoop(canvas, (dt, now) => draw(dt), { fps: 30 }); loop.start();  // ticks only while visible + tab shown
  bindPause(pauseBtn, { play: () => loop.start(), pause: () => loop.stop(), get paused() { return !loop.running; } },
    { pause: shared[lang].pause, play: shared[lang].play });
  announce(liveRegion, 'Switched to relay B');    // aria-live, throttled to one message per 2 s
  if (reducedMotion()) showEndState();
});
import { createCursor, fittsMs, CURSOR_SVG } from '../../lib/cursor.ts';
const cur = createCursor(stage /* position: relative */, { size: 22, onPress: (x, y) => react(x, y) });
await cur.show(); await cur.moveTo(x, y, { targetWidth: 64 }); await cur.dblclick(); cur.cancel(); cur.destroy();
```

## pathsim (network, relay)

```ts
import { PathSim, type PathId, type SimEvent } from '../../lib/pathsim/engine.ts';
import { scenarioFor, scenarioForRow, RELAY_LAB, ILLUSTRATIVE_RTT, specFor } from '../../lib/pathsim/scenarios.ts';
import { layout, samplePath, project, toCamera, cameraFit, ISO_ELEVATION } from '../../lib/pathsim/topology.ts';
const sim = new PathSim(RELAY_LAB, { seed: 1 });
const events: SimEvent[] = sim.advance(dtMs);   // cut/restore/setLoss/setUdpBlocked/addPath(specFor('punch'))/removePath
sim.state;  /* { t, carrying, stalled, paused, pausedMs, ended, paths[] } */  sim.sample(); sim.reset();
```

- Filter `punch-retry` (every 5 s with no direct path open); handle `paused`/`resumed` (blocking UDP can pause the picture);
  never `advance()` an `unlisted` scenario; `cut()`/`restore()` events come with the next `advance()`; `ended` at 10.1 s.

## Screenshots (zero console errors expected)

```sh
node scripts/shot.mjs / shots/<id>/zh.png --selector "#<id>"          # and /en/ -> en.png
node scripts/shot.mjs / shots/<id>/zh-mobile.png --selector "#<id>" --mobile   # and /en/
node scripts/shot.mjs / shots/<id>/zh-reduced.png --selector "#<id>" --reduced
# extra: --click "<css>" (repeatable), --wait <ms>, --scroll <px>, --width/--height, --full
```

shot.mjs serves the GitHub API from `scripts/fixtures/github-api/` (`--live-api` for the real one, 60 req/h). Look at the PNGs.

## Tests and QA you may run

- Tests: `src/sections/<id>/*.test.ts` (node:test + node:assert/strict, `.ts` imports with extension);
  run `node --test "src/sections/<id>/*.test.ts"` or `npm test`. `npx astro check` for types.
- `node scripts/lint-claims.mjs` (DESIGN.md §6 deny list; fix the copy, never the allow-list) and
  `node scripts/check-replay-strings.mjs --verbose` (your `appStrings` against upstream v0.5.6).
- The lead runs `check:html` and `check:size` after a build. Respect the §5 DOM budget (≤ 400
  elements per section, network ≤ 500) and the JS budgets.
