# DESIGN.md: Remote Control official site

Single source of truth for builders. Read it together with `ARCHITECTURE.md` (stack, routes, file
ownership) and `research/facts.md` (product truth). When they disagree: facts.md wins over this
file, and this file wins over the concept documents in `research/concept-*.md`. The concept
documents are background only; do not implement from them.

Base concept: **屏中屏 / Window Within** (combined judge score 140, against 139 for EXIT 0 and 137
for Signal Path). It is grafted with the path-selection engine and labs from Signal Path, and with
the Shard Lab, transcripts, source chips and truth tooling from EXIT 0. Every judge `must_fix`
item is resolved; section 7 lists where.

**v0.5.7 (2026-12-01).** Upstream released v0.5.7 after this spec was written against v0.5.6.
Section 8 lists every change per section; **where section 8 and section 3 differ, section 8
wins.** facts.md has been rebased to v0.5.7.

## 0. Rules every builder follows

1. **Copy.** Paste the `copy.ts` blocks from section 3 as they are. Do not add product claims. If
   a layout needs a string that is missing here, ask the lead, who adds it here and, if it is a
   claim, to facts.md first. Backticks inside copy strings mark inline code; render strings with
   `rich()` from `src/lib/i18n.ts`. `{name}` placeholders are filled with `fill()`.
2. **Illustrations are labelled.** Every HTML recreation of app UI carries the `Tag` component
   with `界面示意` / `Illustration`. Every simulated number carries `示意` / `illustrative`. Real
   screenshots carry no tag.
3. **No cross-section DOM.** A section never reads or moves another section's elements. There are
   no carries between sections. Continuity comes from the shared visual system (two screens,
   the icon cursor, sky = remote, cobalt = local).
4. **Client scripts** follow ARCHITECTURE.md: self-init, guard for missing elements, respect
   `prefers-reduced-motion`, and stop all work when off-screen or when `document.hidden`. Use the
   helpers in `src/lib/motion.ts` (section 4) instead of writing your own observers.
5. **Motion that starts by itself and lasts more than 5 s** has a visible pause button
   (WCAG 2.2.2). Interactive demos are keyboard-operable and announce results through one
   `aria-live="polite"` element per demo, throttled to one message per 2 s.
6. **Budgets** in section 5 are hard limits checked in CI.
7. **Protocol time is real time.** A timed event from the source (500 ms probe, 1.5 s stale,
   2.5 s UDP timeout, 30 s primary return, 10 s public-only pause) plays at its real duration,
   or a visible `×10` badge says it is sped up. Packet flight is slowed and labelled
   `模拟视图 · 包速放慢 100×` / `Simulated · packets slowed 100×`.
8. **No count-up numbers.** Numbers are set, then shown. A count-up reads as a measurement.

---

## 1. Art direction

### 1.1 The idea

The icon is two overlapping screens and a pointer: a sky-blue screen behind, a cobalt screen in
front, a white cursor between them. The site stages that picture with the product's own UI. The
hero's front screen holds the real lobby; the icon's cursor double-clicks a device and the other
PC's desktop arrives inside it. Three rules hold everywhere:

1. **Sky is remote, cobalt is local.** Anything that belongs to the other PC is tinted
   `--sky`; anything on the visitor's side is cobalt. Paths: direct green, relay amber, public
   assist dim and dotted ("address exchange only"), lost red. Packets are sky (pixels coming from
   the remote side).
2. **The cursor causes the reaction.** Scripted scenes are driven by the icon's cursor glyph. The
   scene reacts 60–90 ms after the press. When the visitor's pointer or focus enters a scene, the
   scripted cursor fades out and the scene jumps to its end state.
3. **The screens are the only light.** The page is a dark desk. Panels spill their own colour
   onto the ground below them. There are no decorative blobs, lens flares or parallax.

### 1.2 Palette (`src/styles/tokens.css`)

App tokens are copied from the upstream demo `:root`; icon colours from `icon.svg`. Contrast
ratios were computed with the WCAG formula against `--desk` unless stated.

```css
:root {
  color-scheme: dark;

  /* Grounds */
  --desk: #0b0c0f;                     /* page */
  --band: rgb(255 255 255 / .022);     /* alternating section band, laid over --desk */
  --chrome: #1b1c20;                   /* nav, window title bars */
  --layer: #222428;                    /* panels, lab surfaces */
  --card: #2a2c31;                     /* cards, device rows */
  --raised: #2d2f34;                   /* hover, popovers, pressed row */
  --border: #313338;                   /* 1px borders */
  --hair-1: rgb(255 255 255 / .04);
  --hair-2: rgb(255 255 255 / .08);
  --hair-3: rgb(255 255 255 / .14);
  --term-bg: #0c0c0c;                  /* Windows Terminal ground */
  --term-fg: #cccccc;                  /* 12.18:1 on --term-bg */

  /* Text */
  --text: #e6e7ea;                     /* 15.82:1; 11.30:1 on --card */
  --dim: #8f939b;                      /* 6.35:1; 4.53:1 on --card (AA floor), 5.52 on --chrome */
  --faint: #6b6f77;                    /* 3.88:1: decoration and text >= 24px only */
  --gone: #5a5e66;                     /* disabled */

  /* App accent */
  --accent: #3b7fe0;                   /* 4.93:1; focus rings, My Devices tier; never small text on --card */
  --accent-hover: #4b8be6;
  --accent-pressed: #3471c9;
  --link: #8db6f0;                     /* 9.39:1 */

  /* Icon colours = the two sides */
  --sky: #7db8ff;                      /* remote side, packets, primary CTA fill; 9.47:1 */
  --sky-hover: #96c6ff;
  --sky-pressed: #6aa9f5;
  --cobalt: #2563c9;                   /* local side; white on it 5.67:1 */
  --cobalt-deep: #153b80;
  --ink: #0b1a36;                      /* screen ink; CTA label on sky 8.37:1, on sky-hover 9.73:1 */

  /* States (app) */
  --green: #3fb950;                    /* online, direct, exit 0; 7.70:1, 5.50 on --card */
  --amber: #d29922;                    /* relay path, warnings (non-text) */
  --amber-text: #e3b34a;               /* amber text, stderr; 10.07:1 */
  --red: #e5534b;                      /* lost, dead (non-text) */
  --danger: #ff8a83;                   /* error text, exit 255; 8.58:1 */
  --violet: #b6a8ff;                   /* Trusted Devices tier only; 9.35:1 */
  --violet-bg: rgb(139 124 246 / .16);
  --accent-bg: rgb(59 127 224 / .16);  /* My Devices avatar ground (app) */

  /* Semantic aliases: use these in diagrams */
  --remote: var(--sky);
  --local: var(--cobalt);
  --path-direct: var(--green);
  --path-relay: var(--amber);
  --path-public: var(--dim);           /* always dotted */
  --path-lost: var(--red);
  --packet: var(--sky);
  --out-stdout: var(--term-fg);
  --out-stderr: var(--amber-text);
  --exit-ok: var(--green);
  --exit-err: var(--danger);
  --tier-temp: var(--dim);
  --tier-trusted: var(--violet);
  --tier-mine: var(--accent);
}
```

Buttons: primary = fill `--sky`, label `--ink`, hover `--sky-hover`, pressed `--sky-pressed`
(the download button is literally the remote screen's colour). Secondary = transparent, 1px
`--hair-3`, label `--text`, hover fill `--raised`. Ghost = label `--link`, no border, underline on
hover. In-app replicas keep the app's own button style (`.app-btn`: `--accent-bg` fill, `#d6e6ff`
label, radius 6) so recreated UI matches the screenshots.

### 1.3 Typography

Packages (lead installs; versions checked with `npm view` on 2026-12-01):

| Role | Package | File used | Size |
|---|---|---|---|
| Latin display + UI | `@fontsource-variable/mona-sans` 5.3.0, **wght axis only** (200–900) | `files/mona-sans-latin-wght-normal.woff2` | 39,788 B |
| Mono (transcripts, code, HUD, TUI) | `@fontsource-variable/cascadia-mono` 5.3.0 (wght 200–700) | `files/cascadia-mono-latin-wght-normal.woff2` + `files/cascadia-mono-symbols2-wght-normal.woff2` (U+2500–259F box drawing for the relay TUI, loaded by unicode-range only when used) | 28,812 B + 10,644 B |
| CJK | system fonts | none | 0 |

The wdth file of Mona Sans (98 KB) is not used. Register both families with Astro 7's Fonts API
(`fonts` in `astro.config.mjs`, `fontProviders.local()`, `optimizedFallbacks: true` so the swap
does not shift layout) and emit them with `<Font cssVariable="--font-mona" />` /
`<Font cssVariable="--font-cascadia" />` in `Base.astro`. Preload only the Mona Sans latin file,
and only on `/en/` (the zh H1 renders in system CJK fonts, so it has no font wait). If the Fonts
API gives trouble, import `@fontsource-variable/mona-sans/wght.css` and
`@fontsource-variable/cascadia-mono/wght.css` instead; then add `size-adjust` fallbacks generated
with `@capsizecss` (already in node_modules).

Stacks (the Astro variable resolves to the family plus its metric fallback):

```css
:root {
  --font-sans: var(--font-mona, "Mona Sans Variable"), "PingFang SC", "Hiragino Sans GB",
    "Microsoft YaHei UI", "Microsoft YaHei", "Noto Sans CJK SC", "Noto Sans SC",
    "Source Han Sans SC", system-ui, -apple-system, "Segoe UI", sans-serif;
  --font-mono: var(--font-cascadia, "Cascadia Mono Variable"), "Cascadia Mono", Consolas,
    "SFMono-Regular", Menlo, "Microsoft YaHei UI", "PingFang SC", monospace;
}
```

Latin letters and digits inside Chinese text render in Mona Sans; Han falls through to the
system font. Mono: `font-variant-ligatures: none`, `font-feature-settings: "calt" 0`, so `->`,
`!=` and `--` stay literal.

Fluid type scale (360 → 1600 px viewport). zh overrides apply on `:lang(zh)`.

| Token | en | zh | Line height en / zh | Weight, tracking |
|---|---|---|---|---|
| `--fs-display` (hero h1) | `clamp(2.75rem, 1.6rem + 5.2vw, 6.5rem)` (44→104 px) | `clamp(2.375rem, 1.5rem + 4vw, 5.25rem)` (38→84 px) | 0.98 / 1.12 | en 680, −0.035em; zh 700, 0 |
| `--fs-h2` | `clamp(2rem, 1.35rem + 2.9vw, 4rem)` (32→64) | `clamp(1.75rem, 1.2rem + 2.3vw, 3.25rem)` (28→52) | 1.04 / 1.22 | en 640, −0.025em; zh 700, 0 |
| `--fs-h3` | `clamp(1.25rem, 1.1rem + .6vw, 1.5rem)` (20→24) | same | 1.3 / 1.4 | 600; zh 700 |
| `--fs-stat` (proof numbers) | `clamp(2.5rem, 1.6rem + 3.6vw, 4.5rem)` (40→72) | same | 1 / 1 | 650, −0.03em, `tabular-nums` |
| `--fs-lead` | `clamp(1.0625rem, 1rem + .35vw, 1.25rem)` (17→20) | same | 1.5 / 1.75 | 400 |
| `--fs-body` | `1rem` | `1rem` | 1.6 / 1.75 | 400 |
| `--fs-small` | `.875rem` | `.875rem` | 1.55 / 1.65 | 400 |
| `--fs-label` | `.75rem` mono, uppercase, +0.08em | `.8125rem` sans, no uppercase, +0.02em | 1.3 | 500 |
| `--fs-code` | `clamp(.8125rem, .78rem + .15vw, .875rem)` (13→14) | same | 1.6 | 400; prompts 500 |

Rules: measure `max-width: 64ch` (en) / `36em` (zh) for prose. zh never uses negative tracking
and never uppercases. zh: `line-break: strict; text-autospace: normal` (progressive). All numbers
in UI use `font-variant-numeric: tabular-nums`. Headings use `text-wrap: balance`, paragraphs
`text-wrap: pretty`.

### 1.4 Spacing, grid, breakpoints

```css
:root {
  --space-1: 4px;  --space-2: 8px;  --space-3: 12px; --space-4: 16px; --space-5: 24px;
  --space-6: 32px; --space-7: 48px; --space-8: 64px; --space-9: 96px; --space-10: 128px;
  --gutter: clamp(20px, 1rem + 2vw, 48px);           /* page side padding */
  --section-pad: clamp(4.5rem, 2.5rem + 6vw, 10rem);  /* 72 → 136 px block padding */
  --container: 1280px;                                 /* content max width */
  --container-wide: 1440px;                            /* hero, labs */
  --nav-h: 56px;
}
```

Grid: 12 columns with 24 px gaps at ≥ 1024 px; 8 columns at 768–1023; 4 columns with 16 px gaps
below 768. Breakpoints (use `@media (width >= …)`): `sm 480`, `md 768`, `lg 1024`, `xl 1280`,
`xxl 1440`. "Desktop" in this document means ≥ 1024 px; "mobile" means < 768 px.

### 1.5 Radii, borders, shadows, glows

```css
:root {
  --r-1: 4px;    /* keycaps, small chips */
  --r-2: 6px;    /* buttons (app and consent popup use 6) */
  --r-3: 8px;    /* inputs, menus */
  --r-4: 10px;   /* cards and device rows (lobby) */
  --r-5: 14px;   /* lab panels, terminal windows */
  --r-6: 22px;   /* device frames and the hero screens (icon front screen rx 22) */
  --r-pill: 999px;

  --shadow-top: inset 0 1px 0 rgb(255 255 255 / .06);  /* app's top highlight */
  --shadow-panel: inset 0 1px 0 rgb(255 255 255 / .06), 0 1px 2px rgb(0 0 0 / .4),
                  0 40px 80px -20px rgb(0 0 0 / .55);
  --shadow-pop: 0 0 0 1px rgb(255 255 255 / .06), 0 12px 32px rgb(0 0 0 / .5);

  --glow-local: 0 0 0 1px rgb(37 99 201 / .35), 0 30px 120px -10px rgb(37 99 201 / .45);
  --glow-remote: 0 30px 140px -20px rgb(125 184 255 / .40);
  --glow-direct: 0 0 12px rgb(63 185 80 / .55);
  --glow-relay: 0 0 12px rgb(210 153 34 / .55);
  --spill-local: radial-gradient(60% 50% at 50% 0%, rgb(37 99 201 / .28), transparent 70%);
  --spill-remote: radial-gradient(60% 50% at 50% 0%, rgb(125 184 255 / .22), transparent 70%);
}
```

A "screen" (hero screens, device frames, lab panels) gets `--shadow-panel` plus a spill: an
`::after` element under the panel (`inset: auto 8% -18% 8%; height: 40%`) filled with
`--spill-local` or `--spill-remote` and `filter: blur(24px)`. Glows are CSS only; no WebGL bloom.

### 1.6 Grain, grids, background

- Page ground: `--desk`. Band sections lay `--band` over it plus 1px `--hair-1` top and bottom
  rules. Band sections: `resilience`, `connect`, `fleet`, `download`.
- Grain: `body::before`, `position: fixed; inset: 0; z-index: 0; pointer-events: none;
  opacity: .035; mix-blend-mode: overlay;` with an inline SVG turbulence data URI (no file):
  `url("data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='160' height='160'><filter id='n'><feTurbulence type='fractalNoise' baseFrequency='.9' numOctaves='2' stitchTiles='stitch'/></filter><rect width='100%' height='100%' filter='url(%23n)'/></svg>")`.
  Content sits at `z-index: 1`. Grain never sits above text or replicas.
- Dot grid (diagrams only): `--dot-grid: radial-gradient(circle at 1px 1px, rgb(255 255 255 / .06) 1px, transparent 1.2px) 0 0 / 24px 24px;`
  used behind the Path Lab, the Failover Lab and the Shard Lab. WebGL canvases are transparent so
  this CSS grid shows through.
- Pixel truth: the hero remote desktop shows its 16×16 macroblock lattice for 240 ms on arrival
  (section 3.1). Nothing else imitates video artefacts.

### 1.7 Motion

```css
:root {
  --ease-ui: cubic-bezier(.2, .8, .2, 1);       /* app --ease: hovers, menus, reveals */
  --ease-spring: cubic-bezier(.22, 1.2, .36, 1); /* app --spring: arrivals, chips, badges */
  --ease-inout: cubic-bezier(.65, 0, .35, 1);    /* scene changes */
  --ease-exit: cubic-bezier(.4, 0, 1, 1);        /* leaving */
  --dur-press: 100ms;   /* press feedback (app .12s) */
  --dur-hover: 160ms;   /* hover, state */
  --dur-state: 240ms;   /* chip and colour state changes */
  --dur-panel: 280ms;   /* menus, popovers, sheets */
  --dur-reveal: 600ms;  /* section reveal: opacity + 16px rise, once */
  --dur-arrive: 700ms;  /* a screen arriving inside another */
  --dur-scene: 900ms;   /* diagram scene change */
  --stagger: 60ms;
}
```

GSAP equivalents (exported from `motion.ts` as `EASE`): ui `power3.out`, spring `back.out(1.6)`,
inout `power2.inOut`, exit `power2.in`. Packets move `linear`. Cursor travel time follows Fitts:
`300 + 120 × log2(distance / targetWidth + 1)` ms on a slight arc with a 3 px overshoot
(implemented by `cursor.ts`).

Rules:
1. Cause, then effect: press first, reaction 60–90 ms later.
2. One major motion per viewport at a time.
3. Live data (fps tick, RTT numbers, probe pulses, packets) is the only motion that repeats, and
   it stops off-screen.
4. Reveal: elements with `data-reveal` fade in and rise 16 px over `--dur-reveal`, once, when 15%
   visible, staggered by `--stagger` within a group (`data-reveal-group`). Handled globally by
   `motion.ts`; sections only add the attribute.
5. Reduced motion (`prefers-reduced-motion: reduce`): every scene shows its end state, demos stay
   operable, state changes are instant or a ≤ 150 ms opacity fade, Lenis and smooth scrolling are
   off, no WebGL loops (the Path Lab uses its SVG mode).
6. Smooth scroll: Lenis (`lerp: 0.12`, anchors handled with a `-(var(--nav-h) + 16px)` offset)
   only on `(pointer: fine)` without reduced motion. Any inner scroll region (code blocks, TUI,
   transcripts) carries `data-lenis-prevent`.

### 1.8 Iconography

- Line icons on a 24 px grid, `stroke-width: 1.6`, round caps and joins, `fill: none`,
  `stroke: currentColor` (the app's `svg.ic` style). No emoji, no icon font.
- Lead provides `src/components/Icon.astro` (`<Icon name="…" size={20} />`, `aria-hidden` unless
  `label` is passed) with: `laptop desktop phone tablet monitors terminal agent relay public-node
  direct-path relay-path key code shard waveform clipboard lock shield download mirror docker
  github copy check external arrow-right play pause replay step warn info close pen keyboard
  trackpad menu`.
- The **cursor glyph** is the icon's own path `M0 0 L0 92 L24 70 L40 106 L58 98 L42 63 L74 63 Z`,
  white fill, `--ink` stroke 12 (in path units), round joins. It is the site's only filled glyph
  and is exported by `cursor.ts` as `CURSOR_SVG`.
- The app mark is `public/icon.svg` used as is; it is never redrawn or recoloured.
- GitHub mark: the official Octicon `mark-github` path. Docker: a plain outline, no brand fill.
- Third-party products (Claude Code, Codex, RustDesk, ToDesk, Sunlogin) appear as text only.

### 1.9 Shared component styles (`src/styles/global.css`, lead)

Classes builders use (do not restyle them inside sections; extend with section-scoped classes):

| Class | Spec |
|---|---|
| `.container` / `.container--wide` | `max-width: var(--container)` / `var(--container-wide)`, `margin-inline: auto`, `padding-inline: var(--gutter)` |
| `.section` | `padding-block: var(--section-pad); position: relative; scroll-margin-top: calc(var(--nav-h) + 16px)` |
| `.section--band` | adds `--band` ground and hairlines |
| `.label` | section label above H2: `--fs-label`, `--dim`, with a 6 px sky dot before it |
| `.h2`, `.h3`, `.lead`, `.prose`, `.small` | type tokens from 1.3; `.h2`, `.h3`, `.lead`, `.prose` in `--text`; `.small` in `--dim` |
| `.btn`, `.btn--primary`, `.btn--secondary`, `.btn--ghost`, `.btn--sm` | height 48 (sm 36), padding-inline 20 (sm 14), radius `--r-2`, weight 600, focus ring 2px `--sky` offset 2px; primary per 1.2 |
| `.app-btn` | app replica button (see 1.2) |
| `.chip` / `.chip[aria-pressed=true]` | 32 px pill, `--hair-2` border, `--dim` text; pressed: `--accent-bg` fill, `#d6e6ff` text, border `rgb(59 127 224 / .45)` (the demo's `.step-btn.active`) |
| `.card` | `--card` ground, 1px `--hair-1`, radius `--r-4`, `--shadow-top`, padding 20–24 |
| `.panel` | `--layer` ground, radius `--r-5`, `--shadow-panel` |
| `.win` | window chrome: 36 px `--chrome` title bar with title (`--fs-small`, `--dim`) and Windows-style `— □ ×` glyphs at the right; body below |
| `.term` | `.win` body: `--term-bg`, `--term-fg`, `--font-mono`, `--fs-code`, padding 16, `white-space: pre`, `overflow-x: auto`, `data-lenis-prevent`. Line classes `.t-in` (typed, prompt `>` in `--dim`), `.t-out`, `.t-err` (`--out-stderr`), `.t-note` (`--dim`, site-authored, never looks like output) |
| `.kbd` | keycap: `--font-mono` 12px, padding 2px 6px, radius `--r-1`, 1px `--hair-3`, inset bottom 1px `rgb(0 0 0 / .6)` |
| `.mono` | `--font-mono` |
| `.visually-hidden` | standard clip pattern |

---

## 2. Global elements (lead-owned)

### 2.1 Page contract

- `src/pages/index.astro` renders `<Page lang="zh" />`; `src/pages/en/index.astro` renders
  `<Page lang="en" />`; `src/pages/404.astro` is bilingual (2.5).
- `Page.astro` renders, in order: `Nav`, `<main id="main">` with the 12 sections of section 3,
  `MobileDownloadBar`, `Footer`.
- Section root contract: each `<Id>.astro` renders exactly one
  `<section id="{id}" class="section …" aria-labelledby="{id}-h">`. The hero's section holds the
  page's only `<h1 id="hero-h">`; every other section has one `<h2 id="{id}-h">`. Internal
  headings are `h3`.
- Every section receives `lang: Lang` and `release: Releases` (from `getReleases()`, fetched once
  in `Page.astro`).
- `<html lang>` = `zh-CN` / `en`; `<html class="no-js">` replaced by `js` in the inline head
  script (2.6), which also sets `data-os`.

### 2.2 Nav (`src/components/Nav.astro`)

- Sticky, height `--nav-h` (56), full width, `background: rgb(27 28 32 / .8)` (`--chrome` at
  80%) with `backdrop-filter: blur(12px) saturate(1.2)`, 1px `--hair-1` bottom rule that appears
  only after 8 px of scroll (class toggled by a passive scroll listener with rAF).
- Left: `icon.svg` at 24 px + wordmark `Remote Control` (Mona Sans 600, 15px) linking to the
  language home.
- Centre (≥ 1024 px): section links, 14px, `--dim`, hover `--text`, current section `--text` with
  a 2px `--sky` underline (IntersectionObserver on sections, rootMargin `-45% 0 -50% 0`).
- Right: language switch, GitHub stars badge, compact download button.
- 768–1023 px: links move into a menu button (`<details>` with a `<summary>` icon button
  `aria-label` 菜单 / Menu; the sheet drops below the bar, `--layer`, radius `--r-4`, links 48 px
  tall). Below 600 px the star badge hides.
- Skip link first in DOM: `跳到正文` / `Skip to content` → `#main`, visible on focus.

```ts
// src/lib/ui-copy.ts (lead) — nav, CTA, footer, 404 strings
export const nav = {
  zh: {
    skip: '跳到正文',
    home: 'Remote Control 首页',
    links: [
      { href: '#desktop', label: '远程桌面' },
      { href: '#agent', label: 'AI Agent' },
      { href: '#mobile', label: '手机' },
      { href: '#network', label: '网络' },
      { href: '#relay', label: '自建中转' },
      { href: '#download', label: '下载' },
    ],
    menu: '菜单',
    langSwitch: 'EN',
    langSwitchLabel: 'Switch to English',
    stars: 'GitHub',
    starsLabel: 'GitHub 仓库，{n} 个 Star',
    starsLabelNoCount: 'GitHub 仓库',
    download: '下载',
  },
  en: {
    skip: 'Skip to content',
    home: 'Remote Control home',
    links: [
      { href: '#desktop', label: 'Desktop' },
      { href: '#agent', label: 'AI agents' },
      { href: '#mobile', label: 'Mobile' },
      { href: '#network', label: 'Network' },
      { href: '#relay', label: 'Relay' },
      { href: '#download', label: 'Download' },
    ],
    menu: 'Menu',
    langSwitch: '中文',
    langSwitchLabel: '切换到中文',
    stars: 'GitHub',
    starsLabel: 'GitHub repository, {n} stars',
    starsLabelNoCount: 'GitHub repository',
    download: 'Download',
  },
} as const;
```

- Language switch: a plain link to the other home (`homePath(otherLang)`), keeping the current
  hash. It is the text `EN` on zh pages and `中文` on en pages, `hreflang` set, `lang` attribute on
  the link text.
- Stars badge: `[GitHub mark] GitHub  ★ 37` in a `.btn--sm .btn--secondary`; the count is
  `release.stars` at build time with `data-rc-stars`, refreshed by `release-client.ts`. If the
  count is `null`, render the badge without the count (never a hard-coded number).
- Compact download button: `.btn--sm .btn--primary`, label `下载` / `Download` with the OS icon
  (`laptop` for Windows, `phone` for Android, `tablet` for iOS), linking like the hero CTA: Windows
  → exe URL, Android → APK URL, iOS and other → `#download`. It is hidden while the hero CTA is
  in view (IntersectionObserver on `#hero [data-cta]`) and fades in over `--dur-state` after.

### 2.3 OS-aware download CTA (`src/components/DownloadCta.astro`)

Used by the hero (`size="lg"`), the mobile download bar (`size="sm"`) and nowhere else (the
download section has its own cards). All four variants are server-rendered, stacked in one grid
cell (`grid-area: 1 / 1`) so the box is as large as the largest variant; inactive variants get
`visibility: hidden` (removed from tab order and the accessibility tree). CSS picks the variant
from `html[data-os]`; with no JS (`html.no-js`) the Windows variant shows. There is no text swap
in JS, so there is no layout shift.

```ts
// in src/lib/ui-copy.ts
export const cta = {
  zh: {
    windows: { label: '下载 Windows 版', meta: 'v{version} · {size} · 单 exe，免安装', mirror: '国内镜像（CNB）' },
    android: { label: '下载 Android 版', meta: 'v{version} · {size} · Android 10+ · arm64 · 只做主控', mirror: '国内镜像（CNB）' },
    ios: { label: 'iOS 预发布版', meta: 'ios-v{version} · {size} · 未签名，需侧载', more: '查看安装步骤' },
    other: {
      note: '电脑端目前只支持 Windows 10/11。这台电脑可以用 Docker 运行自建中转，手机和平板可以做主控。',
      windows: '下载 Windows 版',
      relay: '部署中转',
    },
  },
  en: {
    windows: { label: 'Download for Windows', meta: 'v{version} · {size} · single exe, no installer', mirror: 'CNB mirror (China)' },
    android: { label: 'Download for Android', meta: 'v{version} · {size} · Android 10+ · arm64 · controller only', mirror: 'CNB mirror (China)' },
    ios: { label: 'iOS prerelease', meta: 'ios-v{version} · {size} · unsigned, sideload required', more: 'See install steps' },
    other: {
      note: 'The desktop app runs on Windows 10/11 only. This computer can run the private relay in Docker, and phones and tablets can be controllers.',
      windows: 'Download for Windows',
      relay: 'Deploy a relay',
    },
  },
} as const;
```

Targets: Windows → `release.windows.url`, mirror → `release.windows.cnbUrl`; Android →
`release.android.url`, mirror → `release.android.cnbUrl`; iOS → `#download-ios` (an IPA cannot be
installed by tapping a link, so the CTA scrolls to the sideload steps); other → primary
`release.windows.url`, secondary `#relay`. Meta values come from `release` (`formatSize`), carry
`data-rc-version` / `data-rc-size` and are refreshed client-side. The iOS IPA URL is always pinned
to its tag (`releases/download/ios-v0.4.2/remote-control.ipa`); GitHub's `latest` skips
prereleases.

### 2.4 Mobile download bar (`src/components/MobileDownloadBar.astro`)

Below 768 px only. After `#hero` leaves the viewport, a 56 px bar slides up from the bottom
(`--dur-panel`, `--ease-ui`; reduced motion: appears instantly), `--chrome` at 92% with blur,
safe-area padding. It holds `DownloadCta size="sm"` (label + size only) and hides again while
`#download` is in view. It never covers focused elements: `body` gets
`padding-bottom: calc(56px + env(safe-area-inset-bottom))` while the bar is shown.

### 2.5 Footer (`src/components/Footer.astro`) and 404

Layout: `--chrome` ground, 1px `--hair-1` top rule, padding `--space-9` block. Desktop: brand
column (cols 1–4) + four link columns (cols 5–12). Mobile: brand, then 2×2 link columns. Bottom
row: licence line left, language switch right, build stamp below in mono `--fs-small` `--dim`.
The last element is the icon's two screens drawn as 1.5px outlines at 40% opacity, 120 px wide,
with the cursor glyph. When the footer enters view, the cursor slides from 40 px up-left to its
rest position in the icon (`--dur-arrive`, `--ease-spring`). Reduced motion: at rest.

```ts
// in src/lib/ui-copy.ts
export const footer = {
  zh: {
    oneLiner: '单 exe、P2P 直连优先的 Windows 远程桌面、终端与 AI Agent 跨设备控制工具',
    cols: [
      { title: '产品', links: [
        { label: '远程桌面', href: '#desktop' }, { label: 'AI Agent 与命令行', href: '#agent' },
        { label: '手机与平板', href: '#mobile' }, { label: '网络', href: '#network' },
        { label: '自建中转', href: '#relay' }, { label: '在线试一试（网页交互预览）', href: 'DEMO' } ] },
      { title: '下载', links: [
        { label: 'GitHub Releases', href: 'RELEASES' }, { label: 'CNB 国内镜像', href: 'CNB' },
        { label: '中转镜像 ghcr.io', href: '#relay' } ] },
      { title: '文档', links: [
        { label: 'README', href: 'REPO' }, { label: 'Android 使用指南', href: 'ANDROID_GUIDE' },
        { label: '家用中转指南', href: 'HOME_RELAY' }, { label: '中转文档', href: 'RELAY_DOCS' } ] },
      { title: '社区', links: [
        { label: 'GitHub', href: 'REPO' }, { label: 'Issues', href: 'ISSUES' },
        { label: 'LINUX DO', href: 'https://linux.do' } ] },
    ],
    license: 'AGPL-3.0 开源 · 源代码 github.com/Peteroooooooo/remote-control',
    stamp: 'exit 0 · 构建于 {built} · v{win} · ios-v{ios} · 版本数据来自 GitHub API',
    stampFallback: 'exit 0 · 构建于 {built} · v{win} · ios-v{ios} · 版本数据来自 2026-12-01 的快照',
  },
  en: {
    oneLiner: 'Single-exe, P2P-first Windows remote desktop, terminal & AI Agent cross-device control tool',
    cols: [
      { title: 'Product', links: [
        { label: 'Remote desktop', href: '#desktop' }, { label: 'AI agents and CLI', href: '#agent' },
        { label: 'Phones and tablets', href: '#mobile' }, { label: 'Networking', href: '#network' },
        { label: 'Private relay', href: '#relay' }, { label: 'Online demo (interactive web preview)', href: 'DEMO' } ] },
      { title: 'Download', links: [
        { label: 'GitHub Releases', href: 'RELEASES' }, { label: 'CNB mirror (China)', href: 'CNB' },
        { label: 'Relay image on ghcr.io', href: '#relay' } ] },
      { title: 'Docs', links: [
        { label: 'README', href: 'REPO' }, { label: 'Android guide', href: 'ANDROID_GUIDE' },
        { label: 'Home relay guide', href: 'HOME_RELAY' }, { label: 'Relay docs', href: 'RELAY_DOCS' } ] },
      { title: 'Community', links: [
        { label: 'GitHub', href: 'REPO' }, { label: 'Issues', href: 'ISSUES' },
        { label: 'LINUX DO (Chinese community)', href: 'https://linux.do' } ] },
    ],
    license: 'Open source under AGPL-3.0 · Source github.com/Peteroooooooo/remote-control',
    stamp: 'exit 0 · built {built} · v{win} · ios-v{ios} · release data from the GitHub API',
    stampFallback: 'exit 0 · built {built} · v{win} · ios-v{ios} · release data from the 2026-12-01 snapshot',
  },
} as const;
```

Href tokens resolve in `Footer.astro`: `DEMO` → `demoPath(lang)`, `RELEASES` → `RELEASES_URL`,
`CNB` → `CNB_RELEASES_URL`, `REPO` → `REPO_URL`, `ISSUES` → `${REPO_URL}/issues`,
`ANDROID_GUIDE` → `${REPO_URL}/blob/main/docs/guides/android${lang === 'en' ? '.en' : ''}.md`,
`HOME_RELAY` → `…/docs/guides/home-relay(.en).md`, `RELAY_DOCS` →
`…/apps/rc-relay/README(.en).md`. The demo link in the footer is followed by the demo caveat in
`--fs-small` (`demoCaveat` in 2.7).

404 (`src/pages/404.astro`, bilingual, same Base, Nav without section links):

```ts
export const notFound = {
  code: 'exit 255',
  zh: { line: '连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）', body: '这个页面不存在。', home: '回到首页' },
  en: { line: 'Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)', body: 'This page does not exist.', home: 'Back to the home page' },
} as const;
```

Render as a `.win .term` card: `> remote-control exec this-page 'Get-Content'`, then the stderr
line in `--out-stderr`, then the `exit 255` chip in `--exit-err`; below it the body text and two
buttons (zh home, en home).

### 2.6 Head, inline script, meta

- Inline head script (`<script is:inline>`, ≤ 0.7 KB, before any CSS-dependent paint): replaces
  `no-js` with `js` on `<html>`, sets `document.documentElement.dataset.os` to `windows`,
  `android`, `ios` or `other` (mac, linux, ChromeOS and unknown map to `other`). Detection order:
  `navigator.userAgentData?.platform`, then UA; `Macintosh` with `navigator.maxTouchPoints > 1`
  is iPadOS → `ios`. Also sets `data-motion="reduce"` when the media query matches.
- Meta per language: `<title>` zh `Remote Control：单 exe 的 Windows 远程桌面、远程终端与 AI Agent 工具`,
  en `Remote Control: single-exe Windows remote desktop, remote terminal and AI agent tool`;
  description = facts §1 sub-line (zh/en verbatim). `link rel=alternate hreflang` zh-CN / en /
  x-default (zh). Canonical per language. `theme-color #0b0c0f`. Favicon `icon.svg`.
- OG image: `public/og.png` 1200×630, made by the lead with `scripts/shot.mjs` from a noindex page
  `src/pages/og.astro` (the hero composite at rest, no third-party icons). `og:locale` from
  `OG_LOCALE`.
- JSON-LD in `Base.astro`: `SoftwareApplication` with `name`, `operatingSystem`
  (`Windows 10, Windows 11; Android 10+ (controller); iOS 16+ (controller, prerelease)`),
  `applicationCategory: UtilitiesApplication`, `softwareVersion` from release, `downloadUrl`,
  `license: https://www.gnu.org/licenses/agpl-3.0.html`, `codeRepository`. The FAQ section emits
  its own `FAQPage` JSON-LD.

### 2.7 Cursor, hover, focus, shared strings

- Never replace the visitor's cursor. Interactive elements use `cursor: pointer`; draggables
  `grab` / `grabbing`; disabled `not-allowed`. Canvas paths that can be cut show `pointer` only
  while hovered within the hit radius.
- Hover: colour and border changes only (`--dur-hover`, `--ease-ui`); no lift, no scale on text.
  Cards: border `--hair-1` → `--hair-3`. Links: underline with `text-underline-offset: 3px`.
- Focus: `:focus-visible { outline: 2px solid var(--sky); outline-offset: 2px; }`; inside sky
  buttons the ring is `--ink` 2px inset plus the outer sky ring.
- The scripted cursor (`cursor.ts`) is `aria-hidden`, `pointer-events: none`, never takes focus.

```ts
// in src/lib/ui-copy.ts: strings shared by several sections
export const shared = {
  zh: {
    illustration: '界面示意',
    illustrative: '示意',
    simulated: '模拟视图 · 包速放慢 100×',
    speed10: '×10 快进（仅演示）',
    speed1: '×1 实时',
    pause: '暂停',
    play: '播放',
    replay: '重播',
    step: '下一步',
    reset: '重置',
    copy: '复制',
    copied: '已复制',
    source: '源码',
    prerelease: '预发布',
    demo: '在线试一试',
    demoCaveat: '网页交互预览：大厅界面的网页模拟，不连接任何电脑。',
  },
  en: {
    illustration: 'Illustration',
    illustrative: 'illustrative',
    simulated: 'Simulated · packets slowed 100×',
    speed10: '×10 speed (demo only)',
    speed1: '×1 real time',
    pause: 'Pause',
    play: 'Play',
    replay: 'Replay',
    step: 'Next step',
    reset: 'Reset',
    copy: 'Copy',
    copied: 'Copied',
    source: 'source',
    prerelease: 'Prerelease',
    demo: 'Try the online demo',
    demoCaveat: 'Interactive web preview: a web mock-up of the lobby that connects to no computer.',
  },
} as const;
```

### 2.8 Lead components (`src/components/`)

| Component | Props | Notes |
|---|---|---|
| `Nav.astro`, `Footer.astro`, `MobileDownloadBar.astro`, `DownloadCta.astro` | `lang`, `release` (CTA also `size: 'lg' \| 'sm'`) | 2.2–2.5 |
| `Icon.astro` | `name`, `size = 20`, `label?` | 1.8 |
| `Tag.astro` | `kind: 'illustration' \| 'illustrative' \| 'simulated' \| 'prerelease'`, `lang` | small mono pill, `--hair-2` border, `--dim` text; prerelease uses `--amber-text` |
| `SourceChip.astro` | `file`, `tag = SOURCE_TAG` (`'v0.5.7'`), `label?` | mono 12px pill `select.rs ↗`, links `srcUrl(file, tag)`, `--dim`, hover `--sky`; `aria-label` `源码：{file}` / `Source: {file}` |
| `CodeBlock.astro` | `code`, `lang?: 'powershell' \| 'yaml' \| 'bat' \| 'text'`, `title?`, `copy = true` | `.win .term` look, copy button top-right (`data-copy` handled globally), no syntax colouring except comments in `--dim` |
| `Keycap.astro` | `keys: string[]` | renders `.kbd` joined by `+` |
| `LobbyRow.astro` | `name`, `status`, `tier: 'mine' \| 'trusted' \| 'temp'`, `device: 'laptop' \| 'desktop'`, `online = true`, `action?`, `extra?` | 1:1 with the lobby device row in `lobby-devices.png`, sized in `em` (design 16 px) so it scales inside replicas: 4em tall, avatar 2.25em radius .5em (`--accent-bg` / `--violet-bg` / `--card`), green or amber status dot, name .875em 700, status .75em `--dim`, `.app-btn` action |
| `ConsentPopup.astro` | `lang`, `name`, `kind: 'trusted' \| 'temp-code' \| 'temp-lan'`, `seconds = 30` | static markup of the host consent popup (facts D18a), 440×164 design size scaled by container; behaviour is added by the section that uses it |
| `SectionHead.astro` | `id`, `label`, `title`, `lead?` | renders `.label`, `<h2 id="{id}-h">`, `.lead`; `data-reveal` on all three |

---

## 3. Sections

> **v0.5.7:** apply section 8 on top of every entry below; section 8 wins where they differ.

Order and ids (folder = `src/sections/<id>/`, component = PascalCase of the id):

| # | id | One line |
|---|---|---|
| 01 | `hero` | The icon's cursor double-clicks 笔记本 in a lobby replica, the laptop's desktop arrives in the front screen, then an agent runs `exec` and gets `exit 0`; OS-aware download |
| 02 | `desktop` | Picture menu replica with a refresh-rate probe and motion strip, the capture→present pipeline, a 4:2:0 vs 4:4:4 chroma loupe, clipboard, monitors, shortcuts, audio |
| 03 | `resilience` | Shard Lab: real Reed-Solomon over GF(2⁸) rebuilding real pixels, with the frame budget and `fec_pct` from source; BBR floor, Input Age Guard, RED, Wi-Fi mode |
| 04 | `agent` | Two-pane agent replay with OUTPUT/STDERR/EXIT stream lanes, the exit-code explorer with the consent popup, Skill install, man-page reference |
| 05 | `mobile` | Android PC Hub screenshot, iOS prerelease spec card with a Pencil strip, Touch Lab with the real gesture set |
| 06 | `connect` | Three ways two PCs meet (real lobby crops), device tiers, the consent popup to try, a live `rc1` encoder with typo test and the `rcr1` twin |
| 07 | `network` | Path Lab: a three.js topology driven by the `select.rs` port, click a path to cut it; the README connectivity matrix as scroll-driven scenarios; selection rules; doctor |
| 08 | `relay` | Compose file and ports, a keyboard-driven relay TUI replica, the Failover Lab strip chart with score table and event log |
| 09 | `fleet` | `.bat` builder, a 12-PC grid with one typo tile, the `set` table, background service, signed updates |
| 10 | `compare` | The README comparison table, verbatim, plus the iOS line |
| 11 | `download` | Cards for Windows, Android, iOS prerelease, relay and demo, with SHA-256 and the CNB mirror |
| 12 | `faq` | 15 short answers, a "still stuck" block, FAQPage JSON-LD |

Each section spec below has: purpose, layout, assets, copy, interaction and timing, client script,
reduced motion / no-JS, acceptance criteria, budget. Screenshot reviews use
`scripts/shot.mjs` at 1440×900 and `--mobile` (390×844), both languages, plus `--reduced`.

### 3.1 `hero`: Arrival

**Purpose.** Say what the product is in one line, show it working within 6 s, and offer the
download that matches the visitor's device.

**Layout, desktop (≥ 1024).** `.container--wide`, 12 columns, `min-height: min(100svh, 980px)`,
padding-top `calc(var(--nav-h) + 48px)`. Row 1: copy in cols 1–5, vertically centred; the
composite in cols 6–12, bleeding off the right edge (`overflow-x: clip` on the section). Row 2:
the proof strip across all 12 columns, 4 equal cells divided by 1px `--hair-1` rules. At
1440×900 the H1, sub-line, CTA and the whole front screen are above the fold.

**The composite** (all CSS, no WebGL). Geometry comes from the icon: a sky screen behind and up
to the right of a cobalt screen, the cursor between them.
- Front screen (local): width `--front-w: clamp(600px, 52vw, 880px)`; cobalt bezel 14 px with
  `linear-gradient(135deg, #2563c9, #153b80)` (the icon's front gradient), radius `--r-6`; a
  sky pill 28×16 px on the bezel's top-left (the icon's small tab); inner screen `--ink` ground,
  radius `--r-3`, aspect 920 : 600, width `--inner-w: calc(var(--front-w) - 28px)`.
  `--glow-local` and a `--spill-local` floor glow.
- Back screen (remote): sky body `#7db8ff`, radius `--r-6`, size 89% × 86% of the front, offset
  +22% of the front width to the right and −24% of its height upwards (the icon's offset, halved),
  behind the front. Its inner area (white at 45% over the sky, as in the icon) shows the remote
  desktop thumbnail blurred 6 px. `--glow-remote`.
- Lobby replica in the front inner screen: a 1:1 HTML rebuild of `lobby-devices.png` /
  `lobby-devices-en.png` at a design size of 920×600, all dimensions in `em` with
  `font-size: calc(var(--inner-w) / 57.5)` so it scales with the screen (920 px = 57.5 em at
  16 px). Use `LobbyRow` for the five device rows. Bottom 10 px of the screenshot are cropped.
- Remote desktop (the laptop's screen, illustration): same 920×600 em design and font-size
  rule. It is a sibling of the front screen, laid out exactly over the front inner rect; at rest
  a transform (translate + scale) places it on the back screen's inner rect and its `z-index`
  sits below the front screen; at the start of the arrival its `z-index` rises above the front
  screen and the transform animates to identity. Wallpaper
  `linear-gradient(160deg, #7db8ff 0%, #3b7fe0 55%, #153b80 100%)`; a Notepad-style window at
  left 14%, top 12%, 56% × 52% with the demo's notepad text (facts UI2); a 48/600-high taskbar
  `rgb(11 26 54 / .72)` with six plain rounded squares centred (no real app icons) and the clock
  `10:24` at the right; the control banner (facts A16) hidden above the top edge.
- Viewer badge: pill `直连 · 9 ms` / `Direct · 9 ms` with a green dot, top-right inside the front
  inner screen, hidden until docked.
- Agent terminal card: `.win .term`, width `min(480px, 40vw)`, overlapping the front screen's
  bottom-left corner by 64 px (left −48 px, bottom −56 px), hidden until beat 2.
- Cursor: `cursor.ts` actor, 22 px tall, starting at the icon's cursor position (80% of the
  front width, 8% above its top edge).
- Pause button: `.btn--sm .btn--ghost` with icon, bottom-right under the composite.
- `Tag kind="illustration"` bottom-left under the composite.

**Layout, tablet (768–1023).** Copy full width, composite below it centred (`--front-w: 640px`) with
the back screen visible; terminal card below the composite, full width of the composite.

**Layout, mobile (< 768).** Eyebrow, H1, sub-line, CTA (full width), demo link + caveat, meta.
Then the front screen at 100% container width (`--front-w: calc(100vw - 2 * var(--gutter))`,
bezel 8 px, so `--inner-w: calc(var(--front-w) - 16px)`), flat; the back screen becomes a sky inset glow on
the front screen's top-right corner (`box-shadow: 24px -24px 0 -8px rgb(125 184 255 / .35)`).
Terminal card below the screen, full width. Proof strip 2×2. On touch devices the cursor actor is
replaced by the app's tap feedback: a white ripple at the double-tap point (facts §3.7).

**Assets.** `public/icon.svg` (nav only). No raster images in the hero: the lobby and desktop are
HTML. `lobby-devices(.png|-en.png)` are reference only, for pixel-matching the replica.

**Copy (`src/sections/hero/copy.ts`).**

```ts
export const copy = {
  zh: {
    eyebrow: 'Windows 远程桌面 · 远程终端 · AI Agent',
    h1: '把另一台电脑放进这块屏幕',
    sub: '单个 exe，免安装、免账号。基于 Rust 与 iroh，默认打洞直连，同一局域网延迟 1~5 ms。装上 Skill 后，Claude Code 和 Codex 也能在你的其他 Windows 电脑上执行命令、传文件。',
    allPlatforms: '所有平台与国内镜像',
    meta: 'v{version} · {date} · AGPL-3.0',
    stats: [
      { value: '144 fps', label: '画面菜单最高档；自动帧率跟随主控端屏幕的刷新率' },
      { value: '1~5 ms', label: '同一局域网直连' },
      { value: '{size}', label: '一个 exe，免安装' }, // {size} = formatSize(release.windows.size) (section 8.1)
      { value: '0', label: '个账号。设备靠本地密钥和连接码识别' },
    ],
    lobby: {
      title: 'Remote Control',
      me: '主力机', meStatus: '本机 · 在线',
      navDevices: '设备', navDevicesCount: '4', navSettings: '设置',
      relaysTitle: '自建中转', relayA: 'relay-a', relayAState: '已连', relayB: 'relay-b', relayBState: '备用',
      heading: '设备', copyCode: '复制本机连接码', paste: '粘贴对方连接码，加入设备列表',
      groups: [
        { title: '我的设备', note: '连入本机免确认', tier: 'mine', rows: [
          { name: '笔记本', status: '在线 · 9 ms · 直连', device: 'laptop', action: '控制', target: true } ] },
        { title: '信任设备', note: '连入本机需确认', tier: 'trusted', rows: [
          { name: '台式机', status: '在线 · 3 ms · 直连', device: 'desktop', action: '控制' },
          { name: '公司电脑', status: '无法连接', device: 'desktop', online: false, action: '查看原因' } ] },
        { title: '临时设备', note: '关窗口后移除', tier: 'temp', rows: [
          { name: '书房笔记本', status: '在线 · 1 ms · 直连 · 局域网', device: 'laptop', extra: '+ 记住', action: '控制' } ] },
      ],
    },
    desktop: {
      notepadTitle: 'README.md — 记事本',
      notepadLines: ['- 画面优先走两端直连', '- 剪贴板在会话内自动同步', '- 装上后台服务后，锁屏、登录界面与 UAC 弹窗下照常控制'],
      clock: '10:24',
    },
    badge: '直连 · 9 ms',
    banner: '「主力机」正在控制',
    bannerAction: '断开',
    termTitle: 'Agent 终端 · 主力机',
    termCommand: String.raw`remote-control exec 笔记本 --cwd 'D:\proj' 'git status --short'`,
    termOut: [' M src/main.rs', '?? build.log'],
    exitChip: 'exit 0',
    pause: '暂停动画', resume: '继续', replay: '重播',
    live: { arrived: '已连接笔记本：直连，9 ms（示意）', done: '命令完成，退出码 0' },
  },
  en: {
    eyebrow: 'Windows remote desktop · remote terminal · AI agents',
    h1: 'Put your other PC on this screen',
    sub: 'One portable exe with no installer and no account. Built with Rust and iroh, it hole-punches a direct connection by default and takes 1–5 ms on the same LAN. With the Skill installed, Claude Code and Codex can run commands and copy files on your other Windows PCs.',
    allPlatforms: 'All platforms and mirrors',
    meta: 'v{version} · {date} · AGPL-3.0',
    stats: [
      { value: '144 fps', label: 'Top of the picture menu; Auto follows the viewer screen’s refresh rate' },
      { value: '1–5 ms', label: 'Direct on the same LAN' },
      { value: '{size}', label: 'One portable exe' }, // {size} = formatSize(release.windows.size) (section 8.1)
      { value: '0', label: 'accounts. Devices are identified by local keys and connection codes' },
    ],
    lobby: {
      title: 'Remote Control',
      me: 'Main PC', meStatus: 'This PC · Online',
      navDevices: 'Devices', navDevicesCount: '4', navSettings: 'Settings',
      relaysTitle: 'Private Relays', relayA: 'relay-a', relayAState: 'Active', relayB: 'relay-b', relayBState: 'Standby',
      heading: 'Devices', copyCode: 'Copy Connection Code', paste: 'Paste peer connection code to add device',
      groups: [
        { title: 'My Devices', note: 'Auto-accept incoming', tier: 'mine', rows: [
          { name: 'Laptop', status: 'Online · 9 ms · Direct', device: 'laptop', action: 'Control', target: true } ] },
        { title: 'Trusted Devices', note: 'Prompt on incoming', tier: 'trusted', rows: [
          { name: 'Desktop', status: 'Online · 3 ms · Direct', device: 'desktop', action: 'Control' },
          { name: 'Work PC', status: 'Unreachable', device: 'desktop', online: false, action: 'Details' } ] },
        { title: 'Temporary Devices', note: 'Removed when closed', tier: 'temp', rows: [
          { name: 'Study Laptop', status: 'Online · 1 ms · Direct · LAN', device: 'laptop', extra: '+ Remember', action: 'Control' } ] },
      ],
    },
    desktop: {
      notepadTitle: 'README.md — Notepad',
      notepadLines: ['- Video prefers direct P2P connection', '- Clipboard syncs automatically during the session', '- With Background Service installed, lock screen, sign-in & UAC prompts remain controllable'],
      clock: '10:24',
    },
    badge: 'Direct · 9 ms',
    banner: 'Main PC is controlling this PC',
    bannerAction: 'Disconnect',
    termTitle: 'Agent terminal · Main PC',
    termCommand: String.raw`remote-control exec laptop --cwd 'D:\proj' 'git status --short'`,
    termOut: [' M src/main.rs', '?? build.log'],
    exitChip: 'exit 0',
    pause: 'Pause animation', resume: 'Resume', replay: 'Replay',
    live: { arrived: 'Connected to Laptop: direct, 9 ms (illustrative)', done: 'Command finished, exit code 0' },
  },
} as const;
```

The CTA cluster is `<DownloadCta size="lg" />` (copy in 2.3) followed by a secondary
`.btn--secondary` link `shared.demo` → `demoPath(lang)` with `shared.demoCaveat` under it in
`.small`, and a ghost link `allPlatforms` → `#download`. The `{date}` in `meta` is
`formatDate(release.windows.publishedAt)`.

**Interaction and timing** (ms after start; start = hero ≥ 50% visible and 600 ms after
`load`, via `requestIdleCallback`; the sequence runs once per page view):

| t (ms) | Event |
|---|---|
| 0 | Cursor fades in at rest (150 ms). |
| 150 → ~850 | Cursor travels to the centre of the 笔记本 / Laptop row (Fitts time, arc, 3 px overshoot). |
| 900, 1060 | Two presses (90 ms each) = double-click. 60 ms after each press the row takes the pressed style (`--raised`). |
| 1200 | Cursor fades out (150 ms). The remote desktop leaves the back screen's inner rect and lands in the front inner rect (FLIP, transform + opacity only, `--dur-arrive`, `--ease-spring`); blur 6 px → 0. The back screen dims to 40%. |
| 1900 → 2140 | Macroblock reveal: a 2D canvas over the remote desktop is filled with 16×16 px blocks (CSS px of the panel) in sky / cobalt tones (±8% lightness noise), then cleared block by block in a hashed order over 240 ms. |
| 2140 | Viewer badge docks top-right (`--ease-spring`, 280 ms). `aria-live` says `live.arrived`. |
| 2300 | Control banner slides down from the remote desktop's top edge (220 ms) and its timer counts `00:01`, `00:02`. |
| 3700 | Banner folds into a 4 px red tab at the top edge (240 ms), as the app does. |
| 3000 | Terminal card enters (opacity + 12 px rise, 280 ms). |
| 3300 → ~5300 | The command types at 32 ms ± 12 ms per character, then Enter. |
| ~5400 | A sky dot travels from the remote desktop to the terminal card (400 ms, linear), then the two stdout lines print 60 ms apart. |
| ~5600 | `exit 0` chip pops (`--ease-spring`, 180 ms). `aria-live` says `live.done`. Pause button becomes Replay. |

Yield rule: if the visitor's pointer enters the composite, or focus moves into the hero, during
the sequence, the cursor fades (150 ms) and the timeline jumps to its end (`tl.progress(1)`).
Replay restarts from rest. Pause/Resume pauses the GSAP timeline and the typewriter.

**Client script (`hero.ts`).** Builds one GSAP timeline (`loadGsap()`), drives `createCursor()`,
the macroblock canvas (one `fillRect` pass, then clears), the typewriter and the banner timer;
listens for pointer/focus entry to yield; stops all work when the hero is hidden
(`onVisible`). No layout reads during the timeline except one `getBoundingClientRect()` pass
before it starts (FLIP first/last rects), repeated on resize while idle.

**Reduced motion / no JS.** SSR renders the rest pose (lobby visible, remote desktop in the back
screen, no badge, no terminal). With JS and `prefers-reduced-motion: reduce`, the script applies
the end state at once (remote desktop in front, badge, folded red tab, terminal with output and
`exit 0`), no cursor. The pause button is hidden in both cases. No-JS keeps the rest pose, which
is complete and readable.

**Acceptance criteria.**
- 1440×900 zh and en at t = 0: H1 in one or two lines, CTA with version and size, the lobby
  replica with all five rows and the sidebar relays legible (row names ≥ 11 px rendered), back
  screen visible top-right with a sky glow, `界面示意` tag visible.
- Same view after 7 s: the remote desktop fills the front screen with the notepad text legible,
  badge `直连 · 9 ms`, red tab at the top, terminal card with the command, two output lines and a
  green `exit 0` chip; no element overlaps the CTA.
- 390×844: H1, sub-line and CTA above the fold; composite below without horizontal scroll.
- Reduced motion screenshot equals the 7 s end state. No console errors; CLS < 0.02.
- `html[data-os=android]` shows the Android CTA with `只做主控`; `ios` shows `iOS 预发布版` linking
  to `#download-ios`; `other` shows the note and two buttons.

**Budget.** `hero.ts` ≤ 8 KB gz (GSAP core is shared, loaded on idle). DOM ≤ 260 nodes. No
images. LCP element = the H1.

### 3.2 `desktop`: the remote desktop

**Purpose.** Show picture quality through the product's real controls and its mechanisms.

**Layout, desktop.** `SectionHead`. Row A: picture-menu replica (cols 1–6) | "Auto" text, refresh
probe readout and the motion strip (cols 7–12). Row B: the pipeline, five nodes in a row joined by
a 1px sky line, each node a `.card` with step number, title, one line and a `SourceChip`; two
footnotes below. Row C: chroma loupe panel (cols 1–7) | loupe text (cols 8–12). Row D: four cards
(clipboard, monitors, lock screen and UAC, HDR), 4 columns. Row E: shortcuts card (cols 1–7) |
audio card (cols 8–12).

**Layout, mobile.** Single column in the same order. The menu chips scroll horizontally within
their row (`overflow-x: auto`, `data-lenis-prevent`). The pipeline becomes a vertical list with
the sky line on the left. The loupe becomes a split view (drag the divider; no hover loupe).
Cards stack.

**Assets.** None (all HTML/canvas). The loupe's source tile is drawn at runtime.

**Copy (`src/sections/desktop/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '远程桌面',
    title: '硬件编解码，最高 144 fps',
    lead: '被控端用显卡的硬件编码器把屏幕编成 H.264 或 HEVC，主控端用 Windows 自带的解码器在 GPU 上解码。分辨率、帧率和码率上限在画面菜单里设置，按设备保存。',
    menu: {
      rows: { res: '分辨率', fps: '帧率', rate: '码率', text: '文字', route: '线路' },
      res: ['自动', '原生', '1440p', '1080p', '720p'],
      fps: ['自动', '30', '60', '120', '144'],
      rate: ['自动', '5M', '10M', '20M', '40M', '80M'],
      text: ['标准', '清晰'],
      route: ['自动', '只走中转'],
      textNote: '两端都支持 4:4:4 时才显示这一行',
      routeNote: '配置了自建中转时提供',
      foot: '现在 {w}×{h} · {fps} 帧/秒 · 最高 {mbps} Mbps',
      footSharp: ' · 文字清晰',
      saved: '按设备保存',
    },
    autoTitle: '自动帧率',
    autoBody: '帧率选「自动」时，Remote Control 按主控端屏幕的刷新率决定帧率，最高 144 fps；分辨率选「自动」时按主控窗口所在的屏幕决定，被控端不会发送超过这块屏幕能显示的像素。',
    probe: '这个浏览器约以 {hz} Hz 刷新。',
    probePending: '正在测量这个浏览器的刷新率…',
    probeNote: '浏览器测得的刷新率可能低于屏幕本身，例如省电模式或后台标签页。',
    strip: '方块按 {fps} fps 更新位置，画在这个浏览器的刷新节奏上。',
    stripOver: '{fps} fps 超过了这个浏览器的刷新率，多出的帧在这里看不到。',
    pipelineTitle: '一帧画面经过的五步',
    pipeline: [
      { n: '01', title: '采集', body: '用户桌面走 Windows.Graphics.Capture，不含指针，避免双光标；锁屏、登录和 UAC 界面走 DXGI 桌面复制。', file: 'apps/remote-control/src/capture.rs' },
      { n: '02', title: '编码', body: 'H.264 或 HEVC，用显卡厂商的硬件编码器：NVIDIA NVENC、Intel Quick Sync（优先 oneVPL）、AMD AMF。', file: 'apps/remote-control/src/encode.rs' },
      { n: '03', title: '分片与 FEC', body: '每帧切成等长分片，加 Reed-Solomon 校验分片，丢包不用等重传。', file: 'crates/rc-stream/src/fec.rs', link: '#resilience' },
      { n: '04', title: '解码', body: 'Windows 自带的 Media Foundation 解码器跑在 GPU（D3D11）上，低延迟模式逐帧输出。', file: 'apps/remote-control/src/decode.rs' },
      { n: '05', title: '上屏', body: '全屏时用 flip-model 交换链直接上屏，跳过系统合成器。', file: 'apps/remote-control/src/present.rs' },
    ],
    pipelineLink: '丢包怎么处理',
    footPresent: '开发者在一台 120 Hz 笔记本上的一次实测（present.rs，2026-11-20）：全屏时从 Present 到上屏 11 ms，无丢帧；窗口模式 15 ms，丢帧 11%。',
    footGpu: '所在显卡的硬件编码器打不开时（例如一些双显卡笔记本），被控端先换这台电脑上另一块显卡的编码器，再退到 Windows 自带的 H.264 软件编码器。文字清晰（4:4:4）没有软件回退，仍需硬件 HEVC 编码。',
    loupeTitle: '文字清晰模式：4:4:4',
    loupeBody: '默认编码用 NV12（4:2:0）：每 2×2 个像素共用一份颜色，彩色小字的边缘会发糊。打开文字清晰模式后改用 HEVC Main 4:4:4，每个像素保留自己的颜色。两端都支持时，画面菜单才提供这一项。',
    loupeLeft: '4:2:0（NV12，默认）',
    loupeRight: '4:4:4（文字清晰）',
    loupeHint: '拖动分隔线，或把放大镜移到文字上。键盘：方向键移动分隔线。',
    loupeNote: '原理演示：只模拟色度抽样，不是 Remote Control 编码器的截图，也不模拟压缩。',
    loupeSample: ['fn main() {', '    let path = "直连 · 9 ms";', '    println!("{path}");', '}'],
    loupeWorst: '红字蓝底最容易糊',
    loupeSlider: '分隔线位置',
    cards: [
      { title: '剪贴板', body: '文字、图片、文件和文件夹双向同步。复制文件时只发清单，在资源管理器里粘贴时边读边拷，进度、取消和重名提示都是资源管理器自己的。', file: 'apps/remote-control/src/clipfiles.rs' },
      { title: '多显示器', body: '被控端的显示器从左到右、从上到下编号，随时切换。正在看的显示器被拔掉时，改推主显示器。', file: 'apps/remote-control/src/monitors.rs' },
      { title: '锁屏与 UAC', body: '装了后台服务后，锁屏、登录界面和 UAC 弹窗下也能控制，Ctrl+Alt+End 发送 Ctrl+Alt+Del。锁屏控制只对「我的设备」开放。', file: 'apps/remote-control/src/capture.rs' },
      { title: 'HDR 显示器', body: '被控端先把 HDR 画面色调映射为 SDR（sRGB），再编码。', file: 'apps/remote-control/src/hdr.rs' },
    ],
    shortcutsTitle: '主控窗口快捷键',
    shortcutsHint: '先点一下这张卡片，再按组合键试试。',
    shortcuts: [
      { keys: ['Ctrl', 'Alt', 'Shift', 'Q'], body: '关闭主控窗口' },
      { keys: ['Ctrl', 'Alt', 'Shift', 'Z'], body: '释放键盘和鼠标' },
      { keys: ['Ctrl', 'Alt', 'Shift', '← / → / 1…9'], body: '切换被控端显示器' },
      { keys: ['Ctrl', 'Alt', 'End'], body: '发送 Ctrl+Alt+Del（需被控端后台服务）' },
    ],
    shortcutsNote: 'Win、Alt+Tab、Ctrl+Esc 和 Alt+F4 直接发给被控端。',
    audioTitle: '远程声音',
    audioBody: '两档可选。Opus：48 kHz，每帧 20 ms，单声道 128 kbps、立体声 256 kbps。无损：24-bit PCM，采样率最高 192 kHz。开关、声道、Opus 或无损、静音被控端扬声器和音量按设备保存。',
    audioChips: ['Opus 48 kHz · 20 ms', '128 / 256 kbps', 'PCM 24-bit · ≤ 192 kHz', 'RED 冗余'],
    audioNote: '声音只在 Windows 主控端播放。Android 与 iOS 当前版本没有声音。',
    illustrativeRes: '（示意）',
  },
  en: {
    label: 'Remote desktop',
    title: 'Hardware encoding, up to 144 fps',
    lead: 'The host encodes its screen to H.264 or HEVC on the GPU’s hardware encoder, and the viewer decodes it on the GPU with Windows’ built-in decoders. Resolution, frame rate and bitrate cap are set in the picture menu and saved per device.',
    menu: {
      rows: { res: 'Resolution', fps: 'Frame rate', rate: 'Bitrate', text: 'Text', route: 'Route' },
      res: ['Auto', 'Native', '1440p', '1080p', '720p'],
      fps: ['Auto', '30', '60', '120', '144'],
      rate: ['Auto', '5M', '10M', '20M', '40M', '80M'],
      text: ['Standard', 'Sharp'],
      route: ['Auto', 'Relay only'],
      textNote: 'This row appears when both ends support 4:4:4',
      routeNote: 'Offered when a private relay is set up',
      foot: 'Now {w}×{h} · {fps} fps · max {mbps} Mbps',
      footSharp: ' · Sharp text',
      saved: 'Saved per device',
    },
    autoTitle: 'Auto frame rate',
    autoBody: 'On Auto, Remote Control takes the frame rate from the viewer screen’s refresh rate, up to 144 fps. Auto resolution follows the screen the viewer window is on, so the host never sends more pixels than that screen can show.',
    probe: 'This browser refreshes at about {hz} Hz.',
    probePending: 'Measuring this browser’s refresh rate…',
    probeNote: 'A browser can report less than the screen’s own rate, for example in power-saving mode or a background tab.',
    strip: 'The square moves at {fps} fps, drawn at this browser’s refresh rate.',
    stripOver: '{fps} fps is above this browser’s refresh rate, so the extra frames can’t be shown here.',
    pipelineTitle: 'Five steps for every frame',
    pipeline: [
      { n: '01', title: 'Capture', body: 'Windows.Graphics.Capture on the user desktop, without the pointer, so there is no double cursor; DXGI desktop duplication on lock, sign-in and UAC screens.', file: 'apps/remote-control/src/capture.rs' },
      { n: '02', title: 'Encode', body: 'H.264 or HEVC on the GPU vendor’s hardware encoder: NVIDIA NVENC, Intel Quick Sync (oneVPL first) or AMD AMF.', file: 'apps/remote-control/src/encode.rs' },
      { n: '03', title: 'Shards and FEC', body: 'Each frame is cut into equal shards plus Reed-Solomon parity, so a lost datagram costs no retransmit.', file: 'crates/rc-stream/src/fec.rs', link: '#resilience' },
      { n: '04', title: 'Decode', body: 'Windows’ built-in Media Foundation decoders run on the GPU (D3D11) in low-latency mode, one frame at a time.', file: 'apps/remote-control/src/decode.rs' },
      { n: '05', title: 'Present', body: 'In full screen a flip-model swap chain presents directly and skips the system compositor.', file: 'apps/remote-control/src/present.rs' },
    ],
    pipelineLink: 'How packet loss is handled',
    footPresent: 'One developer measurement on a 120 Hz laptop (present.rs, 2026-11-20): 11 ms from Present to screen with no dropped frames in full screen; 15 ms and 11% dropped frames windowed.',
    footGpu: 'If the hardware encoder of the GPU showing the screen can’t be opened (on some dual-GPU laptops, for example), the host uses another GPU’s encoder in the same PC, then Windows’ built-in H.264 software encoder. Sharp text (4:4:4) has no software fallback and still needs hardware HEVC.',
    loupeTitle: 'Sharp text: 4:4:4',
    loupeBody: 'By default the encoder takes NV12 (4:2:0): every 2×2 block of pixels shares one colour sample, so the edges of small coloured text blur. Sharp text switches to HEVC Main 4:4:4 and keeps every pixel’s colour. The picture menu offers it when both ends support it.',
    loupeLeft: '4:2:0 (NV12, default)',
    loupeRight: '4:4:4 (sharp text)',
    loupeHint: 'Drag the divider, or move the loupe over the text. Keyboard: arrow keys move the divider.',
    loupeNote: 'Principle demo: it simulates chroma subsampling only. It is not a capture of the app’s encoder and does not simulate compression.',
    loupeSample: ['fn main() {', '    let path = "Direct · 9 ms";', '    println!("{path}");', '}'],
    loupeWorst: 'Red on blue blurs the most',
    loupeSlider: 'Divider position',
    cards: [
      { title: 'Clipboard', body: 'Text, images, files and folders sync both ways. Copying files sends only a list; pasting in Explorer streams each file while Explorer copies it, with Explorer’s own progress, cancel and name-clash dialogs.', file: 'apps/remote-control/src/clipfiles.rs' },
      { title: 'Multiple monitors', body: 'The host’s displays are numbered left to right, then top to bottom, and you can switch at any time. If the display you are watching is unplugged, the primary display is streamed.', file: 'apps/remote-control/src/monitors.rs' },
      { title: 'Lock screen and UAC', body: 'With the background service installed you can control the lock screen, the sign-in screen and UAC prompts, and Ctrl+Alt+End sends Ctrl+Alt+Del. Lock-screen control is open to My Devices only.', file: 'apps/remote-control/src/capture.rs' },
      { title: 'HDR displays', body: 'The host tone-maps HDR to SDR (sRGB) before encoding.', file: 'apps/remote-control/src/hdr.rs' },
    ],
    shortcutsTitle: 'Viewer shortcuts',
    shortcutsHint: 'Click this card, then press a combination to try it.',
    shortcuts: [
      { keys: ['Ctrl', 'Alt', 'Shift', 'Q'], body: 'Close the viewer window' },
      { keys: ['Ctrl', 'Alt', 'Shift', 'Z'], body: 'Release keyboard and mouse' },
      { keys: ['Ctrl', 'Alt', 'Shift', '← / → / 1…9'], body: 'Switch the host display' },
      { keys: ['Ctrl', 'Alt', 'End'], body: 'Send Ctrl+Alt+Del (needs the host’s background service)' },
    ],
    shortcutsNote: 'Win, Alt+Tab, Ctrl+Esc and Alt+F4 go to the host.',
    audioTitle: 'Remote audio',
    audioBody: 'Two modes. Opus at 48 kHz in 20 ms frames, 128 kbps mono or 256 kbps stereo. Lossless 24-bit PCM at up to 192 kHz. On/off, channels, Opus or lossless, host speaker mute and volume are saved per device.',
    audioChips: ['Opus 48 kHz · 20 ms', '128 / 256 kbps', 'PCM 24-bit · ≤ 192 kHz', 'RED redundancy'],
    audioNote: 'Audio plays on the Windows viewer only. The current Android and iOS apps have no audio.',
    illustrativeRes: ' (illustrative)',
  },
} as const;
```

**Interaction and timing.**
- Picture menu: `role="radiogroup"` per row, chips are radio buttons (arrow keys move, Space
  selects), state change `--dur-state`. Defaults: all Auto, Text Standard, Route Auto (the Route
  row is `aria-disabled` with `routeNote`). The footer recomputes: Auto/Native/1440p → `2560×1440`,
  1080p → `1920×1080`, 720p → `1280×720` (Auto and Native show `illustrativeRes`); fps Auto →
  `min(measuredHz, 144)`; Mbps Auto → `20` with `illustrativeRes`; Sharp adds `footSharp`.
- Refresh probe: when the section is 25% visible, sample 120 `requestAnimationFrame` deltas, take
  the median, snap to the nearest of 30, 48, 50, 60, 75, 90, 100, 120, 144, 165, 240 if within 3%,
  otherwise round. Show `probe`. Re-measure on `visibilitychange` back to visible.
- Motion strip (canvas 2D, full panel width × 56 px): a 24×24 sky square crosses the strip in
  2 s at constant speed, but its drawn position updates only at the chosen fps (position =
  `floor(t × fps) / fps × speed`). Auto uses `min(hz, 144)`. It plays for 4 s after the section
  becomes visible and for 4 s after each fps change, then holds (so no pause button is needed).
  When the chosen fps is above the measured Hz, show `stripOver`.
- Pipeline: when 30% visible, a sky dot travels the joining line once (1.2 s linear); each node
  border turns `--hair-3` as the dot passes.
- Chroma loupe (raw WebGL2, no three.js): draw the source tile once into an offscreen canvas at
  device pixel ratio 1, 512×256 px: `--term-bg` ground, `loupeSample` in Cascadia Mono 14 px with
  colours keyword `#8db6f0`, string `#e3b34a`, macro `#b6a8ff`, plus one 18 px line `loupeWorst`
  in `#e5534b` on a `#2563c9` band. Shader: RGB → Y′CbCr (BT.709), for the 4:2:0 side average
  Cb/Cr over each 2×2 block, reconstruct with bilinear chroma, convert back; the 4:4:4 side
  passes through. Display at 2× CSS scale with nearest-neighbour. Split line follows drag; a
  160 px circular loupe at 4× nearest follows the pointer on fine pointers. Render on input only
  (no loop). The divider is a `role="slider"` with `aria-valuenow` 0–100, arrows ±5. Fallback
  when WebGL2 is missing: compute both halves once on the CPU into a 2D canvas.
- Shortcuts card: `tabindex="0"`; while it has focus, `keydown` lights the matching keycap row for
  600 ms (`--sky` border). It ignores combos the browser keeps (Win, Ctrl+Alt+Del) and calls
  `preventDefault` only for the four listed combos. Nothing listens globally.

**Client script (`desktop.ts`).** Menu state, probe, strip loop (via `rafLoop`), pipeline dot,
loupe (lazy: `nearViewport`), shortcuts. All loops stop off-screen.

**Reduced motion / no JS.** Menu renders with Auto selected and the footer at its SSR values
(`2560×1440 · 60 帧/秒 · 最高 20 Mbps（示意）`); probe text hidden without JS; motion strip
replaced by a static ruler of 12 ticks labelled with the chosen fps; pipeline static; loupe shows
the split at 50% (static image rendered once, still draggable with JS).

**Acceptance criteria.** Menu replica matches the app's chip labels (facts UI3) with `界面示意`;
the probe line shows a number on a 60 Hz machine (`约 60 Hz`); switching 30 → 144 visibly changes
the strip cadence; the 11 ms figure appears only in the footnote, never as a large number; the
loupe shows visible colour fringing on the red-on-blue line on the 4:2:0 side; audio card shows
the Windows-only note; mobile has no horizontal page scroll.

**Budget.** `desktop.ts` ≤ 6 KB gz + loupe chunk ≤ 4 KB gz. Canvas memory ≤ 2 MB.

### 3.3 `resilience`: frames that survive loss (band section)

**Purpose.** Explain FEC with a live, exact model, and list the other weak-network mechanisms.

**Layout, desktop.** `SectionHead`. The Shard Lab as one `.panel` over `--dot-grid`, inside
`.container--wide`: controls and readouts in cols 1–4, the canvas in cols 5–12 (aspect 16 : 9,
max height 520 px). Below the panel: five `.card`s in a 3 + 2 grid.

**Shard Lab canvas** (Canvas 2D). Three bands from top to bottom:
1. Sender: the current frame's shards as cells in rows of up to 32: data shards filled
   `--sky`, parity shards `--sky` outline with 45° hatching.
2. Link: shards fall from sender to receiver (linear, 400 ms, staggered by index × 6 ms); a lost
   shard turns `--red`, shows `×` and drops out of the lane with gravity; the comparison and
   resend cases draw a thin return lane right-to-left in `--dim` (`T_RESEND`).
3. Receiver: the image (a 160×90 px crop of `lobby-devices.png` / `-en.png`, the 笔记本 row region,
   drawn at 4× with `image-rendering: pixelated`) divided into k tiles in reading order, one tile
   per data shard. Tiles whose shard arrived draw from the received bytes; tiles rebuilt from
   parity flash `--sky` for 160 ms then draw from the reconstructed bytes; tiles of a frame that
   cannot be rebuilt stay hatched `--dim` until the resend arrives one simulated round trip later.

Counter line in mono under the canvas (`frameOk` / `frameResend` strings).

**Model (exact, from facts D8a–D8c).**
- Frame budget: `bytes = bitrate_bps / fps / 8`; `k = ceil(bytes / 1384)`. Bitrate chips 5 / 10 /
  20 / 40 Mbps (80 is left out so k + parity stays ≤ 255 for GF(2⁸)); fps chips 30 / 60 / 120 /
  144. Default 20 Mbps @ 60 fps → 41,667 B → k = 31.
- `fecPct = clamp(ceil(10 + 3 × lossPct + burst), 10, 50)`; `parity = max(minParity, ceil(k ×
  fecPct / 100))`, where `minParity = max(2, ceil(run))`, `run` = longest run of lost shards in a
  recent frame, capped at 8 and fading 0.1 per second of stream time; `burst += 10` (max 30) for
  every frame that fails despite parity, fading 2 per second of stream time. Stream time advances
  `1 / fps` per frame. Default 2% loss → fecPct 16 → 5 parity shards for k = 31.
- Loss chips 0 / 1 / 2 / 5 / 10 / 20 %. Pattern: random (each shard lost with probability p) or
  runs of 8 (a run starts at a shard with probability p / 8 and drops 8 consecutive shards).
- Decode: frame OK iff received ≥ k. Real systematic Reed-Solomon over GF(2⁸) (Cauchy matrix,
  log/exp tables) in `rs.ts`. The image bytes are split into k equal shards (zero-padded); parity
  is encoded once per (k, parity) pair and cached (the image does not change); each frame
  reconstructs only the lost data shards from the received parity. Assert in a unit test that the
  rebuilt bytes equal the original.
- Comparison model toggle (`对比模型（不是产品设置）`): parity 0, every lost shard needs a resend.
- Playback: 2 frames per second (labelled), pause, single-step, reset. Stats over the last 100
  frames.

**Copy (`src/sections/resilience/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '弱网',
    title: '每帧多带几片校验，丢包当场补回',
    lead: '每一帧被切成等长的分片，每片装进一个不超过 1400 字节的数据包，再加上 Reed-Solomon 校验分片。收到的分片数只要不少于数据分片数，整帧就能还原，不用等重传的往返。校验分片的比例跟着测得的丢包率走。',
    lab: {
      title: '分片实验室',
      rate: '码率上限', fps: '帧率', loss: '丢包率', pattern: '丢包方式',
      patternRandom: '随机', patternBurst: '连续 8 个（Wi-Fi 式突发）',
      compare: '对比模型：不加校验（不是产品设置）',
      play: '播放', pause: '暂停', step: '发送一帧', reset: '重置',
      budget: '平均每帧 {bytes} 字节 → {k} 个数据分片（每片 1,384 字节）',
      parity: '校验比例 {pct}% = 10% + 3 × 丢包 {loss}% + 突发补偿 {burst}，上限 50% → {p} 个校验分片（至少 {min} 个）',
      frameOk: '第 {n} 帧 · {k} 数据 + {p} 校验 · 丢 {lost} · 已还原，无需重传',
      frameResend: '第 {n} 帧 · {k} 数据 + {p} 校验 · 丢 {lost}，超过校验数 · 请求补发 {m} 片，多等一个往返',
      stats: '最近 {total} 帧：{ok} 帧到达即还原，{resend} 帧需要补发',
      slow: '慢放：每秒演示 2 帧',
      caption: '图像是大厅截图的一块，切成 {k} 格，每格对应一个数据分片；还原用的是在你的浏览器里运行的 Reed-Solomon（GF(2⁸)）。Remote Control 本身使用 reed-solomon-simd 3.1.0，任取 k 片即可还原，这一性质相同。模型把所选丢包率直接当作测得的丢包率。',
      rateNote: '画面菜单里还有 80 Mbps；这里演示到 40 Mbps。',
      burstNote: '突发补偿：每有一帧在有校验的情况下仍然丢失，校验比例加 10 个百分点（最多 30），之后每秒回落 2 个百分点。最少校验数也会按最近一次连续丢失的片数提高，最多 8 片。',
      legend: { data: '数据分片', parity: '校验分片', lost: '丢失', rebuilt: '由校验还原', resend: '补发' },
    },
    cards: [
      { title: '突发丢包加校验，不降码率', body: 'Wi-Fi 经常连续丢一串包。链路还能送达发出的数据时，突发丢包不算拥塞：降码率挡不住突发，所以提高校验比例。', file: 'crates/rc-stream/src/rate.rs' },
      { title: '拥塞控制', body: 'QUIC 用 BBR，并以所选视频码率作为窗口下限，静止画面之后的第一批画面不会被压住。', file: 'apps/remote-control/src/cc.rs' },
      { title: '输入时效保护', body: '卡顿后，排队超过约 2 秒的键鼠输入会被丢弃，不会补放。', file: 'apps/remote-control/src/input_guard.rs' },
      { title: '声音冗余（RED）', body: '弱网或切换线路时，每个声音数据包还带着前几帧的副本。', file: 'apps/remote-control/src/audio/red.rs' },
      { title: 'Wi-Fi 串流模式', body: '推流期间，Wi-Fi 网卡进入媒体串流模式，停止后台扫描和包间休眠（Moonlight 也这样做）。', file: 'apps/remote-control/src/wlan.rs' },
    ],
  },
  en: {
    label: 'Bad networks',
    title: 'Every frame carries parity, so lost packets are rebuilt on arrival',
    lead: 'Each frame is cut into equal shards, one per datagram of up to 1400 bytes, plus Reed-Solomon parity shards. As long as the shards received are at least as many as the data shards, the whole frame is rebuilt with no retransmit round trip. The parity share follows the measured loss.',
    lab: {
      title: 'Shard Lab',
      rate: 'Bitrate cap', fps: 'Frame rate', loss: 'Packet loss', pattern: 'Loss pattern',
      patternRandom: 'Random', patternBurst: 'Runs of 8 (Wi-Fi bursts)',
      compare: 'Comparison model: no parity (not a product setting)',
      play: 'Play', pause: 'Pause', step: 'Send one frame', reset: 'Reset',
      budget: 'Average frame {bytes} B → {k} data shards (1,384 B each)',
      parity: 'Parity {pct}% = 10% + 3 × {loss}% loss + {burst} burst allowance, capped at 50% → {p} parity shards (at least {min})',
      frameOk: 'frame {n} · {k} data + {p} parity · lost {lost} · rebuilt, no resend',
      frameResend: 'frame {n} · {k} data + {p} parity · lost {lost}, more than the parity · resend {m} shards, one extra round trip',
      stats: 'Last {total} frames: {ok} rebuilt on arrival, {resend} needed a resend',
      slow: 'Slowed down: 2 frames per second',
      caption: 'The image is a crop of the lobby screenshot cut into {k} tiles, one per data shard, and it is rebuilt by Reed-Solomon over GF(2⁸) running in your browser. Remote Control itself uses reed-solomon-simd 3.1.0, with the same any-k-of-n property. The model takes the chosen loss rate as the measured loss.',
      rateNote: 'The picture menu also has 80 Mbps; this lab goes up to 40 Mbps.',
      burstNote: 'Burst allowance: each frame lost despite parity adds 10 percentage points (up to 30), which then fade by 2 points per second. The minimum parity count also rises to the longest recent run of lost shards, up to 8.',
      legend: { data: 'data shard', parity: 'parity shard', lost: 'lost', rebuilt: 'rebuilt from parity', resend: 'resend' },
    },
    cards: [
      { title: 'Bursts raise parity, not cut bitrate', body: 'Wi-Fi often loses datagrams in runs. When the link still delivers what was offered, burst loss is not congestion: a lower bitrate does not stop the bursts, so the parity share goes up instead.', file: 'crates/rc-stream/src/rate.rs' },
      { title: 'Congestion control', body: 'QUIC runs BBR with a floor set by the chosen video bitrate, so the first frames after a still screen are not held back.', file: 'apps/remote-control/src/cc.rs' },
      { title: 'Input Age Guard', body: 'After a stall, keyboard and mouse input queued for more than about 2 s is dropped instead of replayed.', file: 'apps/remote-control/src/input_guard.rs' },
      { title: 'Audio redundancy (RED)', body: 'On lossy links and during path switches, each audio datagram also carries copies of earlier frames.', file: 'apps/remote-control/src/audio/red.rs' },
      { title: 'Wi-Fi streaming mode', body: 'While streaming, the Wi-Fi adapter enters media-streaming mode: no background scans and no dozing between packets (Moonlight does the same).', file: 'apps/remote-control/src/wlan.rs' },
    ],
  },
} as const;
```

**Interaction.** Chips are radio groups; toggles are `button[aria-pressed]`. The lab starts
playing when 40% visible, pauses off-screen. The summary `stats` line is the `aria-live` region,
updated every 4 s at most. Numbers format with `fmtNumber(n, lang)` (thousands separators).

**Client script (`resilience.ts` + `rs.ts` + `rs.test.ts`).** Load the crop with
`createImageBitmap` from the imported asset URL, `getImageData` once. Preallocate all buffers
(Uint8Array per shard, Float32Array for animation state). Draw with batched `fillRect` per
colour. 2 frames/s logic, canvas animation at display rate only while shards are in flight.

**Reduced motion / no JS.** No flying shards: each "send" (button or 2 s timer off) updates the
three bands instantly. No JS: a static SVG/HTML grid for the default (31 + 5 shards, two lost,
rebuilt) with the same counter text rendered at build.

**Acceptance criteria.** Default view shows `平均每帧 41,667 字节 → 31 个数据分片` and
`校验比例 16% … → 5 个校验分片`; at 20% random loss some frames show the resend line and hatched
tiles; switching to runs of 8 at 5% raises the minimum parity after a failed frame; the rebuilt
image is pixel-identical to the source (unit test); comparison toggle carries the "not a product
setting" label; five cards present.

**Budget.** `resilience.ts` ≤ 7 KB gz, `rs.ts` ≤ 2 KB gz. Encode cache ≤ 1 MB. ≤ 1.5 ms CPU per
animation frame on a mid laptop.

### 3.4 `agent`: AI agents and CLI

**Purpose.** The differentiator: Claude Code and Codex operate the visitor's other Windows PCs
through `devices`, `exec` and `cp`, with real output strings.

**Layout, desktop.** `SectionHead`. Control row: tab list `Claude Code | Codex` (changes only the
pane label; note `sameSkill`), then play/pause, replay, step, speed `1× / 2×`. Replay row: agent
pane `.win .term` (cols 1–7, height 440 px) and the laptop pane (cols 8–12): a small remote
desktop (same style as the hero's) showing the control banner when a command runs. Under both
panes, full width: the stream lanes, four horizontal lanes from the laptop (right) to Main PC
(left): `OUTPUT 20` (`--out-stdout`), `STDERR 21` (`--out-stderr`), `EXIT 22` (green/red chips),
and a faint `FILE 30 · DATA 31` lane used by `cp`. Then: three point cards; the exit-code
explorer (`.win .term` cols 1–7 | `ConsentPopup` / note cols 8–12); the install card; the
reference `<details>`.

**Layout, mobile.** Tabs switch panes: `Agent · 主力机` / `laptop`. The lanes collapse into a
three-chip strip `stdout · stderr · exit` above the pane, each chip flashing when a token arrives.
Long lines scroll horizontally inside the pane (`data-lenis-prevent`); the `devices` table never
wraps.

**Replay script** (device names `laptop`, `desktop`, `work-pc` and IDs are examples; IDs are
64-hex strings generated once and stored in `replay.ts`):

| Step | Pane content (verbatim where it is app output) |
|---|---|
| 1 | Prompt bubble (`.t-note`): `prompt` |
| 2 | `.t-note`: `readSkill`, then the Skill description in `--dim` (facts A15, English on both pages) |
| 3 | `> remote-control devices` → three stdout lines in `{name:<16} {status:<12} {id}` format: `laptop`/`online`, `desktop`/`online`, `work-pc`/`unreachable` |
| 4 | ``> remote-control exec laptop --cwd 'D:\proj' 'git status --short'`` → stdout ` M src/main.rs`, `?? build.log` → chip `exit 0`. Laptop pane: banner `「主力机」正在控制 00:01` / `Main PC is controlling this PC 00:01` slides down, folds after 1.5 s |
| 5 | ``> remote-control cp 'laptop:D:\proj\build.log' .\build.log`` → FILE/DATA lane pulses 600 ms → **stderr** `已复制 1 个文件，共 182.4 KB` / `Copied 1 file(s), 182.4 KB` → chip `exit 0` |
| 6 | Answer bubble (`.t-note`): `answer` |

Typing 32 ± 12 ms per character; output chunks 60 ms apart; total ≈ 14 s at 1×. Lane tokens are
small pills with the first 12 characters of the line, flying right → left in 500 ms linear.

**Exit-code explorer.** Three tabs (`role="tablist"`), each with a Run button:
1. `desktop` (Trusted Device): ``> remote-control exec desktop 'hostname'`` → stderr `A10` waiting
   string → the `ConsentPopup` (`name` = 主力机 / Main PC, `kind="trusted"`) becomes active with a
   real 30 s countdown. `允许` / `Allow` → stdout `DESKTOP`, chip `exit 0`. `拒绝` / `Deny`, Esc or
   countdown end → chip `exit 255` and the note `refusedNote`. Enter does nothing and shows
   `enterNote`. Clicks in the first 300 ms are ignored.
2. `laptop`: ``> remote-control exec laptop 'exit 3'`` → chip `exit 3`.
3. `work-pc`: ``> remote-control exec work-pc 'hostname'`` → `.t-note` `waiting15` with a `×10`
   badge (1.5 s) → stderr `remote-control: Could not connect to peer: no response (device may be
   powered off, offline, asleep, or unreachable)` (zh: `remote-control: 连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）`) → chip `exit 255`.

**Copy (`src/sections/agent/copy.ts`).** App strings are also listed in `appStrings` for the
source check (section 6).

```ts
export const copy = {
  zh: {
    label: 'AI Agent 与命令行',
    title: '让 Claude Code 和 Codex 操作你的其他 Windows 电脑',
    lead: '在「设置 → AI 集成 → 配置 AI Skills」点安装，Skill 会写入 `~/.claude/skills` 和 `~/.agents/skills`。之后 Claude Code 和 Codex 用 `devices` 查看设备，用 `exec` 在对方的 PowerShell 里执行命令，用 `cp` 传文件或文件夹，用的是大厅里已有的连接和设备权限。',
    tabs: ['Claude Code', 'Codex'],
    sameSkill: '两者读到的是同一个 Skill，回放内容相同。',
    paneAgent: 'Agent · 主力机',
    paneRemote: 'laptop · 远程屏幕',
    prompt: '看看笔记本上 D:\\proj 有没有没提交的改动，再把 build.log 拷回来。',
    readSkill: '读取 Skill：remote-control',
    answer: '笔记本上的 D:\\proj 有一处修改（src/main.rs）和一个未跟踪文件（build.log）。build.log 已拷到当前目录。',
    banner: '「主力机」正在控制',
    bannerAction: '断开',
    lanes: { out: 'stdout · OUTPUT 20', err: 'stderr · STDERR 21', exit: '退出码 · EXIT 22', file: 'FILE 30 · DATA 31' },
    lanesCaption: '终端走独立连接 `rc/term/1`，不需要开桌面画面。stdout 和 stderr 分两路回传，退出码单独一帧。',
    controls: { play: '播放', pause: '暂停', replay: '重播', step: '下一步', speed: '速度' },
    replayNote: '回放按 {tag} 的命令行输出格式编写；设备名、ID 和文件内容为示例。命令按 Skill 的写法用单引号。',
    points: [
      { title: '远程 PowerShell', body: '`exec` 在对方电脑的 PowerShell 里运行：装了 PowerShell 7 用 pwsh，否则用 Windows PowerShell 5.1，输出为 UTF-8。每次 `exec` 都是新的 PowerShell 进程，默认从对方用户的主目录开始。本地 stdin 是管道时，内容会转发给远程命令。' },
      { title: '权限跟着设备走', body: '「我的设备」直接执行。第一次连接「信任设备」时，对方屏幕会弹窗确认，最多等 30 秒；60 秒内的后续命令不再确认。对方装了后台服务时，命令以管理员权限运行。' },
      { title: '退出码就是远程命令的', body: '`exit N` 返回 N；最后一条命令失败时返回该程序的退出码（或 1）；否则返回 0。连不上、被拒绝等本地或连接错误返回 255，原因写到 stderr。' },
    ],
    explorer: {
      title: '退出码',
      tabs: ['信任设备：等对方允许', '远程命令自己的退出码', '设备离线'],
      run: '运行',
      waiting15: '（最多等 15 秒）',
      enterNote: '按回车不会放行。',
      refusedNote: '拒绝时返回 255，原因写到 stderr。',
      popupHint: '在弹窗里点「允许」或「拒绝」。',
    },
    installTitle: '安装 Skill',
    installSteps: ['打开「设置 → AI 集成 → 配置 AI Skills」。', '点「安装」，Skill 写入 `~/.claude/skills` 和 `~/.agents/skills`。', '在 Claude Code 或 Codex 里直接说要在哪台电脑上做什么。'],
    pathNote: 'exe 不会加入 PATH。命令行里请写完整路径，或在 exe 所在目录用 `.\\remote-control.exe`。',
    scope: 'Skill 支持 Claude Code 与 Codex，操作对象是运行 Remote Control 的 Windows 电脑。',
    refTitle: '命令参考',
    ref: {
      name: 'remote-control：Windows 远程桌面、远程终端与文件传输',
      synopsis: 'remote-control [<命令>] [参数…]\nremote-control <命令> --help',
      commands: [
        ['remote-control', '打开大厅窗口（不带命令时）'],
        ['devices', '列出设备及在线状态'],
        ['shell <设备>', '进入远程交互式 PowerShell'],
        ['exec <设备> "<命令>"', '在远程执行一条命令并返回结果'],
        ['cp <源> <目标>', '传文件或文件夹，远程一侧写成 设备:路径'],
        ['set <设置> <值> …', '改设置'],
        ['install-service / uninstall-service', '安装 / 卸载后台服务（需管理员）'],
        ['service-status', '查看后台服务是否在运行'],
        ['doctor', '诊断网络连通性、IPv6、防火墙与中转状态'],
        ['update', '检查并安装新版本'],
        ['id', '显示本机设备 ID'],
        ['host', '不开窗口，只在后台保持在线、等待被连'],
      ],
      exitTitle: '退出状态（exec）',
      exit: [['0', '成功'], ['N', '远程 `exit N`，或最后失败的程序的退出码（或 1）'], ['255', '本地或连接错误，原因写到 stderr']],
      filesTitle: '文件',
      files: [['%APPDATA%\\remote-control', '设备密钥与配置'], ['~/.claude/skills、~/.agents/skills', 'AI Skill']],
      examplesTitle: '示例（摘自 README）',
      examples: 'remote-control devices                          # 查看在线设备\nremote-control shell laptop                     # 进入远程交互式 PowerShell\nremote-control exec laptop "git status"         # 执行远程命令\nremote-control exec laptop --cwd D:\\proj "git status"\nremote-control cp .\\report.pdf laptop:Desktop   # 上传文件或文件夹（参数对调即为下载）',
      notesTitle: '说明',
      notes: ['exe 不在 PATH 里：写完整路径，或在所在目录用 `.\\remote-control.exe`。', '设备可以写名称（不分大小写，唯一的部分匹配也行）或设备 ID。', '`cp` 的远程一侧写成 `设备:路径`，参数对调就是下载；同名文件会被覆盖。'],
    },
  },
  en: {
    label: 'AI agents and CLI',
    title: 'Let Claude Code and Codex work on your other Windows PCs',
    lead: 'Click Install under Settings → AI Integration → AI Skills, and the Skill is written to `~/.claude/skills` and `~/.agents/skills`. Claude Code and Codex then list devices with `devices`, run commands in the other PC’s PowerShell with `exec`, and copy files or folders with `cp`, using the lobby’s existing connections and device permissions.',
    tabs: ['Claude Code', 'Codex'],
    sameSkill: 'Both read the same Skill, so the replay is the same.',
    paneAgent: 'Agent · Main PC',
    paneRemote: 'laptop · remote screen',
    prompt: 'Check whether D:\\proj on my laptop has uncommitted changes, then copy build.log back here.',
    readSkill: 'Reading Skill: remote-control',
    answer: 'D:\\proj on the laptop has one modified file (src/main.rs) and one untracked file (build.log). build.log is now in the current folder.',
    banner: 'Main PC is controlling this PC',
    bannerAction: 'Disconnect',
    lanes: { out: 'stdout · OUTPUT 20', err: 'stderr · STDERR 21', exit: 'exit code · EXIT 22', file: 'FILE 30 · DATA 31' },
    lanesCaption: 'The terminal uses its own connection, `rc/term/1`, with no desktop stream. stdout and stderr come back as separate streams, and the exit code arrives as its own frame.',
    controls: { play: 'Play', pause: 'Pause', replay: 'Replay', step: 'Next step', speed: 'Speed' },
    replayNote: 'The replay follows the {tag} CLI output format; device names, IDs and file contents are examples. Commands are single-quoted, as the Skill instructs.',
    points: [
      { title: 'Remote PowerShell', body: '`exec` runs in the other PC’s PowerShell: pwsh if PowerShell 7 is installed, Windows PowerShell 5.1 otherwise, with UTF-8 output. Each `exec` is a fresh PowerShell process that starts in the remote user’s home folder. When local stdin is a pipe, it is forwarded to the remote command.' },
      { title: 'Permissions follow the device', body: 'My Devices run commands right away. On the first connection to a Trusted Device, a prompt on the remote screen asks to allow it and waits up to 30 s; commands within the next 60 s don’t prompt again. If the target has the background service installed, commands run as administrator.' },
      { title: 'The exit code is the remote command’s', body: '`exit N` returns N; when the last command fails, the failing program’s code (or 1); otherwise 0. Local or connection errors, such as unreachable or refused, exit with 255 and write the reason to stderr.' },
    ],
    explorer: {
      title: 'Exit codes',
      tabs: ['Trusted Device: waits for approval', 'The remote command’s own code', 'Device offline'],
      run: 'Run',
      waiting15: '(waits up to 15 s)',
      enterNote: 'Enter does nothing here.',
      refusedNote: 'A refusal exits with 255 and writes the reason to stderr.',
      popupHint: 'Click Allow or Deny in the popup.',
    },
    installTitle: 'Install the Skill',
    installSteps: ['Open Settings → AI Integration → AI Skills.', 'Click Install. The Skill is written to `~/.claude/skills` and `~/.agents/skills`.', 'In Claude Code or Codex, say what to do and on which PC.'],
    pathNote: 'The exe is not added to PATH. Use its full path, or `.\\remote-control.exe` in its folder.',
    scope: 'The Skill supports Claude Code and Codex and works on Windows PCs running Remote Control.',
    refTitle: 'Command reference',
    ref: {
      name: 'remote-control: Windows remote desktop, remote terminal and file transfer',
      synopsis: 'remote-control [<command>] [arguments…]\nremote-control <command> --help',
      commands: [
        ['remote-control', 'Open the lobby window (no command)'],
        ['devices', 'List devices and whether they are online'],
        ['shell <device>', 'Interactive remote PowerShell'],
        ['exec <device> "<command>"', 'Run one command remotely and return its output'],
        ['cp <from> <to>', 'Copy files or folders; write the remote side as device:path'],
        ['set <setting> <value> …', 'Change settings'],
        ['install-service / uninstall-service', 'Install / remove the background service (admin)'],
        ['service-status', 'Show whether the background service is running'],
        ['doctor', 'Diagnose network connectivity, IPv6, firewall, and relay status'],
        ['update', 'Check for and install a new version'],
        ['id', 'Show this device’s ID'],
        ['host', 'Stay online without the window, waiting to be connected to'],
      ],
      exitTitle: 'Exit status (exec)',
      exit: [['0', 'Success'], ['N', 'Remote `exit N`, or the failing program’s code (or 1)'], ['255', 'Local or connection error; the reason is on stderr']],
      filesTitle: 'Files',
      files: [['%APPDATA%\\remote-control', 'Device key and settings'], ['~/.claude/skills, ~/.agents/skills', 'AI Skill']],
      examplesTitle: 'Examples (from the README)',
      examples: 'remote-control devices                          # List online devices\nremote-control shell laptop                     # Interactive remote PowerShell\nremote-control exec laptop "git status"         # Run a remote command\nremote-control exec laptop --cwd D:\\proj "git status"\nremote-control cp .\\report.pdf laptop:Desktop   # Upload file/folder (reverse args to download)',
      notesTitle: 'Notes',
      notes: ['The exe is not on PATH: use its full path, or `.\\remote-control.exe` in its folder.', 'A device is its name (case-insensitive; any unique partial match works) or its device ID.', 'Write the remote side of `cp` as `device:path`; swap the arguments to download. Same-name files are overwritten.'],
    },
  },
} as const;

// Verbatim app output used by replay.ts; checked against the tagged source (section 6).
export const appStrings = [
  { shown: 'Copied 1 file(s), 182.4 KB', source: 'Copied {files} file(s), {}', file: 'apps/remote-control/src/term.rs' },
  { shown: '已复制 1 个文件，共 182.4 KB', source: '已复制 {files} 个文件，共 {}', file: 'apps/remote-control/src/term.rs' },
  { shown: 'Waiting for the remote user to click "Allow Control" in the popup...', source: 'Waiting for the remote user to click "Allow Control" in the popup...', file: 'apps/remote-control/src/term.rs' },
  { shown: '等对方在弹窗里点【允许控制】……', source: '等对方在弹窗里点【允许控制】……', file: 'apps/remote-control/src/term.rs' },
  { shown: 'Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)', source: 'Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)', file: 'apps/remote-control/src/term.rs' },
  { shown: '连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）', source: '连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）', file: 'apps/remote-control/src/term.rs' },
  { shown: 'remote-control: ', source: 'eprintln!("remote-control: {e:#}")', file: 'apps/remote-control/src/main.rs' },
  { shown: '{name:<16} {status:<12} {id}', source: 'println!("{name:<16} {status:<12} {id}")', file: 'apps/remote-control/src/cli.rs' },
  { shown: 'is controlling this PC', source: '{name} is controlling this PC', file: 'apps/remote-control/src/ctlbar.rs' },
  { shown: '正在控制', source: '「{name}」正在控制', file: 'apps/remote-control/src/ctlbar.rs' },
  { shown: 'Run commands on, inspect, fix, and copy files to or from the user\'s other Windows computers', source: "Run commands on, inspect, fix, and copy files to or from the user's other Windows computers", file: 'apps/remote-control/src/term.rs' },
] as const;
```

**Client script (`agent.ts`, `replay.ts`).** `replay.ts` exports the script as
`[tMs, kind, text, pane?]` events (`kind` = `i` typed, `o` stdout, `e` stderr, `x` exit,
`n` note, `ui` banner/lanes) per language, generated from `copy` + `appStrings` so text lives in
one place. One scheduler (`rafLoop`-driven clock, not a `setTimeout` chain) advances the script;
pause freezes the clock. The pane is `role="log"` with `aria-live="off"`; a visually hidden
`aria-live="polite"` line announces one summary per step (e.g. `devices：3 台设备` /
`devices: 3 devices`). Autoplay when ≥ 50% visible, once; Space toggles play when the control row
has focus; → steps.

**Reduced motion / no JS.** The full transcript renders statically (all steps, chips, banner in
its folded state) as SSR HTML; lanes show static legends; explorer tabs work instantly (popup
still functional, countdown shown as static text `30 秒后自动拒绝`).

**Acceptance criteria.** The `devices` lines align in columns; the `cp` line is amber (stderr);
`exit 0` chips are green, `exit 255` red; the replay note and `sameSkill` are visible; the
consent popup shows `「主力机」请求控制本机`, `信任设备`, `允许` / `拒绝`, a countdown; Enter shows
`按回车不会放行。`; the README examples in the reference use double quotes and the replay uses single
quotes; no third-party logos.

**Budget.** `agent.ts` + `replay.ts` ≤ 9 KB gz including both languages' script data.

### 3.5 `mobile`: phones and tablets as controllers

**Purpose.** Show the Android PC Hub and the iOS prerelease as controllers, let the visitor try the
real gesture set, and state the limits in line.

**Layout, desktop.** `SectionHead`. Row A: Android column (cols 1–7): a landscape device frame
(`--chrome` bezel 10 px, radius 28 px, `--glow-remote` behind it) holding `android-hub.jpg`;
caption; bullet list; requirement line; buttons. iOS column (cols 8–12): a typographic spec
`.card` with an amber `Tag kind="prerelease"`, spec rows, the Pencil strip, requirement line,
button. Row B: the shared limits line, full width, `.small`. Row C: Touch Lab `.panel` full
width: pad in cols 1–8, side panel (mode switch, event log, hints, ripple legend, gesture tables in
`<details>`) in cols 9–12.

**Layout, mobile.** `SectionHead`, then the Touch Lab first (pad full container width, height
`min(60svh, 420px)`, so the page can still be scrolled by swiping outside it), event log under it,
then Android, iOS, limits.

**Assets.** `android-hub.jpg` through `astro:assets` `<Picture>` (AVIF + WebP, widths 640 and
1280, `loading="lazy"`, `decoding="async"`, explicit width/height 1280×573). Do not crop it into
the hero or the OG image (it contains third-party app icons).

**Copy (`src/sections/mobile/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '手机与平板',
    title: '用手机控制电脑',
    lead: 'Android 和 iOS 应用只做主控，用来控制运行 remote-control.exe 的 Windows 电脑；手机和平板本身不能被控。同一局域网的电脑会自动出现；跨网络时粘贴 `rc1…` 连接码，或粘贴 `rcr1…` 中转码，连上同一中转下的所有电脑。',
    android: {
      title: 'Android',
      alt: 'Android 电脑导播台：左边是电脑桌面的实时预览，右边是正在运行的窗口卡片，底部是应用 Dock，顶栏显示 PETER、直连 · 6 ms 和两块 1440p 显示器。',
      caption: '电脑导播台：点一次窗口卡片切到前台，再点一次全屏。',
      bullets: [
        '触控板与直触两种模式；单指长按 0.35 秒右键；双指平行滑动滚动，放大后也能用',
        '左下角移动轮盘，右下角滚动轮盘',
        '完整电脑键盘：Esc、Tab、F1~F12、方向键；Ctrl / Alt / Shift / Win 点一下只对下一个键生效，双击锁定',
        '手写笔和橡皮擦都会传给电脑（直触模式）',
        '顶栏显示直连或中转和延迟',
        '切到后台后，前台服务保活 3 分钟；3 分钟内切回秒续连，超时自动断开',
        'MediaCodec 硬解，零拷贝显示',
      ],
      req: 'Android 10 及以上 · 仅 64 位 ARM（arm64）· App 界面为中文',
      download: '下载 APK',
      guide: '使用指南',
    },
    ios: {
      title: 'iOS / iPadOS',
      tag: '预发布 · ios-v{version}',
      rows: [
        '与 Android 同一套 Rust 网络引擎；界面用 SwiftUI + UIKit；VideoToolbox 硬解 H.264 / HEVC',
        '导播台：实时预览、带缩略图的窗口卡片、按应用置顶的 Dock、显示器切换',
        'iPad：硬件键盘按键直达电脑；妙控键盘触控板或鼠标驱动电脑指针；Apple Pencil 带压感和倾斜，双击切换橡皮擦',
        'iOS 26 起使用 Liquid Glass 界面；支持 VoiceOver、减弱动态效果、按钮形状',
        '切到后台约 30 秒后被系统挂起，电脑端暂停画面；3 分钟内回来续上会话',
        '首次启动需允许「本地网络」权限，否则只能用连接码',
      ],
      req: 'iOS / iPadOS 16.0 及以上 · iPhone 与 iPad · 未签名 IPA，需用 Apple ID 签名后侧载（免费账号的签名 7 天有效）· App 界面为中文',
      steps: '查看安装步骤',
      pencilTitle: '笔数据',
      pencilHint: '用笔在这里画一笔：这些就是 App 会发给电脑的笔数据。没有笔时显示一条示意笔迹。',
      pencilReadout: '压感 {p} · 倾斜 X {tx}° · Y {ty}°',
      pencilNone: '没有检测到笔',
    },
    limits: '两款 App 当前版本都没有声音，也没有终端、AI Skill 和剪贴板同步；这些功能在 Windows 主控端上。',
    lab: {
      title: '试一下手势',
      modes: ['触控板', '直触'],
      modeLabel: '触控模式',
      padLabel: '手势演示区',
      hintTouch: '手机上直接用手指操作。',
      hintMouse: '用鼠标：单击 = 轻点，按住 0.35 秒 = 长按，滚轮 = 双指滑动，Ctrl + 滚轮 = 双指缩放。',
      hintKeys: '键盘：方向键移动指针，Enter 左键，Shift+F10 右键，PageUp / PageDown 滚动，+ / − 缩放。',
      legend: '白色波纹 = 左键单击 · 黄色波纹 = 右键 / 长按到位',
      zoom: '{z}×',
      zoomReset: '点一下恢复原大小',
      keybar: ['Esc', 'Tab', 'Ctrl', 'Alt', 'Shift', 'Win', 'F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12', '←', '↑', '↓', '→'],
      menu: ['复制', '粘贴', '全选'],
      window: '记事本',
      log: {
        tap: '左键单击 @ {x},{y}',
        double: '左键双击 @ {x},{y}',
        right: '右键单击 @ {x},{y}',
        dragStart: '按住左键开始拖动',
        dragEnd: '松开左键',
        scroll: '滚动 Δy {dy}',
        zoom: '缩放画布 {z}×',
        keybar: '打开 / 收起键盘快捷栏',
        key: '按键 {k}',
        modOnce: '{k} 只对下一个键生效',
        modLock: '{k} 已锁定',
        pen: '笔 · 压感 {p}',
        eraser: '橡皮擦',
      },
      tables: '手势对照表（摘自 Android 使用指南）',
      trackpadTitle: '触控板模式：手机屏幕像笔记本触控板，移动光标，适合精确点击和拖动窗口',
      directTitle: '直触模式：手指点哪里就是哪里，像触屏笔记本，适合点大按钮和浏览',
      trackpad: [
        ['单指滑动', '移动光标（松手即停，无惯性甩尾）'],
        ['单指轻点', '左键单击'],
        ['快点两下并松开', '左键双击'],
        ['点一下后立刻按住拖', '按住左键拖动（不会误触发双击）'],
        ['单指长按 0.35 秒后松开', '右键单击（专职右键，不兼拖拽）'],
        ['双指轻点', '右键单击'],
        ['双指平行滑动（无论是否放大）', '滚动电脑页面'],
        ['双指张开 / 捏合', '缩放手机画布'],
        ['三指轻点', '打开 / 收起键盘快捷栏'],
      ],
      direct: [
        ['单指轻点', '在手指位置左键单击'],
        ['单指按住直接拖', '立即按住左键拖动（无需长按等待，拖到边缘自动滚动视野）'],
        ['单指长按 0.35 秒后松开 / 双指轻点', '右键单击（双指轻点作用在两指中点）'],
        ['双指平行滑动（无论是否放大）', '滚动电脑页面（自动对齐两指中点所在窗口）'],
        ['双指张开 / 捏合', '缩放手机画布'],
        ['三指轻点', '打开 / 收起键盘快捷栏'],
      ],
    },
  },
  en: {
    label: 'Phones and tablets',
    title: 'Control your PCs from a phone',
    lead: 'The Android and iOS apps are controllers for Windows PCs running remote-control.exe; the phone or tablet itself cannot be controlled. PCs on the same LAN appear on their own. Across networks, paste an `rc1…` connection code, or an `rcr1…` relay code to reach every PC on that relay.',
    android: {
      title: 'Android',
      alt: 'Android PC Hub: a live preview of the PC desktop on the left, cards for running windows on the right, an app dock at the bottom, and a top bar showing PETER, Direct · 6 ms and two 1440p displays.',
      caption: 'PC Hub: tap a window card once to bring it to the front, again for full screen.',
      bullets: [
        'Trackpad and direct-touch modes; hold one finger 0.35 s to right-click; two-finger slide scrolls, even when zoomed',
        'Pan wheel bottom left, scroll wheel bottom right',
        'Full PC keyboard: Esc, Tab, F1–F12, arrows; tap Ctrl / Alt / Shift / Win for the next key only, double-tap to hold',
        'Stylus pen and eraser go to the PC (direct-touch mode)',
        'The top bar shows Direct or Relay and the latency',
        'A foreground service keeps the session for 3 min in the background; come back within 3 min to resume, later it disconnects',
        'MediaCodec hardware decoding with zero-copy display',
      ],
      req: 'Android 10 or later · 64-bit ARM (arm64) only · app UI in Chinese',
      download: 'Download APK',
      guide: 'Guide',
    },
    ios: {
      title: 'iOS / iPadOS',
      tag: 'Prerelease · ios-v{version}',
      rows: [
        'The same Rust network engine as Android; SwiftUI + UIKit; VideoToolbox decodes H.264 / HEVC',
        'Hub: live preview, window cards with thumbnails, a dock that brings one app’s windows forward, monitor switch',
        'iPad: hardware keyboard keys go straight to the PC; a Magic Keyboard trackpad or mouse drives the PC pointer; Apple Pencil sends pressure and tilt, and a double-tap toggles the eraser',
        'Liquid Glass UI on iOS 26 and later; VoiceOver, Reduce Motion and Button Shapes',
        'iOS suspends the app about 30 s after it leaves the screen, and the PC pauses the picture; come back within 3 min to resume',
        'Allow Local Network access on first launch; without it only codes work',
      ],
      req: 'iOS / iPadOS 16.0 or later · iPhone and iPad · unsigned IPA: sign it with an Apple ID and sideload it (a free account’s signature lasts 7 days) · app UI in Chinese',
      steps: 'See install steps',
      pencilTitle: 'Pen data',
      pencilHint: 'Draw here with a pen: these are the pen values the app sends to the PC. Without a pen, a sample stroke is shown.',
      pencilReadout: 'pressure {p} · tilt X {tx}° · Y {ty}°',
      pencilNone: 'No pen detected',
    },
    limits: 'Neither app has audio, a terminal, the AI Skill or clipboard sync in the current releases; those are on the Windows viewer.',
    lab: {
      title: 'Try the gestures',
      modes: ['Trackpad', 'Direct touch'],
      modeLabel: 'Touch mode',
      padLabel: 'Gesture demo area',
      hintTouch: 'On a phone, use your fingers.',
      hintMouse: 'With a mouse: click = tap, hold 0.35 s = long press, wheel = two-finger slide, Ctrl + wheel = pinch.',
      hintKeys: 'Keyboard: arrows move the pointer, Enter left-clicks, Shift+F10 right-clicks, PageUp / PageDown scroll, + / − zoom.',
      legend: 'White ripple = left click · Yellow ripple = right click / long press reached',
      zoom: '{z}×',
      zoomReset: 'Tap to reset',
      keybar: ['Esc', 'Tab', 'Ctrl', 'Alt', 'Shift', 'Win', 'F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12', '←', '↑', '↓', '→'],
      menu: ['Copy', 'Paste', 'Select all'],
      window: 'Notepad',
      log: {
        tap: 'left click @ {x},{y}',
        double: 'left double-click @ {x},{y}',
        right: 'right click @ {x},{y}',
        dragStart: 'left button down, dragging',
        dragEnd: 'left button up',
        scroll: 'scroll Δy {dy}',
        zoom: 'canvas zoom {z}×',
        keybar: 'shortcut bar shown / hidden',
        key: 'key {k}',
        modOnce: '{k} for the next key only',
        modLock: '{k} held',
        pen: 'pen · pressure {p}',
        eraser: 'eraser',
      },
      tables: 'Gesture tables (from the Android guide)',
      trackpadTitle: 'Trackpad mode: the phone screen works like a laptop trackpad and moves a cursor; for precise clicks and dragging windows',
      directTitle: 'Direct-touch mode: the finger lands where it touches, like a touchscreen laptop; for large buttons and browsing',
      trackpad: [
        ['One-finger slide', 'Move the cursor (stops on lift, no inertial glide)'],
        ['One-finger tap', 'Left click'],
        ['Double-tap and lift', 'Left double-click'],
        ['Tap, then immediately press and drag', 'Left-button drag (no accidental double-click)'],
        ['One-finger hold 0.35 s, then lift', 'Right click (never drags)'],
        ['Two-finger tap', 'Right click'],
        ['Two-finger parallel slide (even when zoomed)', 'Scroll the PC page'],
        ['Two-finger spread / pinch', 'Zoom the local canvas'],
        ['Three-finger tap', 'Show / hide the keyboard shortcut bar'],
      ],
      direct: [
        ['One-finger tap', 'Left click at finger position'],
        ['One-finger press and drag', 'Immediate left-button drag (no hold delay; auto-pans near edges)'],
        ['Hold 0.35 s then lift / Two-finger tap', 'Right click (two-finger tap at the midpoint)'],
        ['Two-finger parallel slide (even when zoomed)', 'Scroll the PC page (window at the midpoint)'],
        ['Two-finger spread / pinch', 'Zoom the local canvas'],
        ['Three-finger tap', 'Show / hide the keyboard shortcut bar'],
      ],
    },
  },
} as const;
```

Buttons: Android `download` → `release.android.url` (`data-rc-href="android"`), `guide` →
`ANDROID_GUIDE`; iOS `steps` → `#download-ios`. The iOS tag shows `release.ios.version`.

**Touch Lab.**
- Pad: 16 : 10 surface, radius `--r-5`, 1px `--hair-2`, holding a mini PC desktop (the hero's
  remote desktop style at small scale): a Notepad window (`window` title, eight lines of the demo
  notepad text repeated so it can scroll), a taskbar. In trackpad mode a cursor (the icon glyph at
  16 px) sits in the pad; in direct mode the cursor hides and actions land under the finger.
- Pointer Events with one state machine per mode following the tables above. Fact thresholds:
  long press 350 ms. Page-defined thresholds (not product claims): tap slop 10 px, double-tap
  window 300 ms, two-finger parallel when both deltas share direction within 30°.
- Reactions: left click focuses the window (sky border); double-click on the title maximises it;
  right click opens a three-item context menu (`menu`, labelled `界面示意`); drag on the title
  moves the window (direct mode: immediate; trackpad: tap-then-press); two-finger slide scrolls
  the Notepad text; pinch zooms the pad canvas (0.5×–3×) and shows the `{z}×` chip (tap = reset);
  three-finger tap toggles the key bar; key bar keys log `key`; modifiers: tap = next key only,
  double-tap = locked (underline), tap again = release.
- Ripples: white (left click) and yellow (right click / long press reached), 240 ms scale + fade.
- Pen (`pointerType === 'pen'`, direct mode): draws ink on the Notepad window with width from
  `pressure`; `buttons & 32` (eraser) erases; the readout under the pad shows pressure and tilt.
- `touch-action: none` on the pad only. Mouse and keyboard fallbacks per `hintMouse` / `hintKeys`
  (pad is focusable, `role="group"`, `aria-describedby` the hints; the log is `aria-live`).
- Event log: last 6 entries, mono, newest on top.

**Pencil strip (iOS card).** 60 px tall canvas strip. With a pen, `PointerEvent.pressure`,
`tiltX`, `tiltY` drive stroke width and angle, and the readout updates live. Without a pen, a
pre-drawn sample stroke and `pencilNone` are shown, with `Tag kind="illustration"`.

**Client script (`mobile.ts`).** State machines, ripples (DOM transforms), pen ink (one canvas),
no rAF while idle.

**Reduced motion / no JS.** Ripples become 150 ms opacity flashes; window moves are instant.
No JS: the pad shows its static desktop, the gesture tables are open (`<details open>`).

**Acceptance criteria.** Android screenshot crisp at 1440 (AVIF/WebP), alt text present; iOS card
has no drawn phone UI and shows `预发布 · ios-v0.4.2`; limits line visible; on a 390 px viewport
the pad leaves ≥ 16 px margins and page scroll works outside it; a mouse long press of 0.35 s
shows a yellow ripple and the context menu.

**Budget.** `mobile.ts` ≤ 8 KB gz. Image ≤ 90 KB (AVIF at 1280).

### 3.6 `connect`: connecting and trust (band section)

**Purpose.** How two PCs meet, why no account is needed, who may connect, and what a connection
code holds.

**Layout, desktop.** `SectionHead`. Row A: three step cards, each with a real screenshot crop on
top. Row B: tiers table (cols 1–7) | consent card with the `ConsentPopup` (cols 8–12). Row C: the
`rc1` code panel, full width, with the `rcr1` twin under it. Row D: keys card (cols 1–6).

**Layout, mobile.** Steps stack; tiers become three stacked cards (one per tier); consent card;
code panel: the code wraps (`overflow-wrap: anywhere`, 13 px mono), the byte strip wraps in rows of
8 cells and collapses the 32 key bytes to `4 cells + …28 B`; field captions appear under the strip
on tap.

**Assets.** `lobby-devices.png` (zh) / `lobby-devices-en.png` (en) via `<Image>` (920×610), shown
as crops. Crop rectangles in screenshot pixels (x, y, w, h): step 1 Temporary Devices group
`(266, 440, 624, 100)`; step 2 heading row with Copy Connection Code and the paste field
`(266, 52, 624, 94)`; step 3 My Devices group `(266, 160, 624, 94)`. Implement as a box with
`aspect-ratio: w / h; overflow: hidden` and the image absolutely positioned at
`width: 920 / w × 100%`, `left: −x / w × 100%`, `top: −y / h × 100%`.

**Copy (`src/sections/connect/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '连接与信任',
    title: '免账号：靠密钥和一次性连接码',
    lead: '每台电脑有一把自己的设备密钥，保存在 `%APPDATA%\\remote-control`。两台电脑第一次见面时，用局域网发现，或用一个 1 小时内单次有效的连接码；之后由「临时设备 / 信任设备 / 我的设备」三级决定连入时要不要确认。',
    steps: [
      { title: '同一局域网', body: '对方电脑会出现在「临时设备」里。点「控制」，对方允许后连接。电脑每 2 秒在 UDP 47821 端口广播一次，互相发现。', alt: '大厅里的临时设备：书房笔记本，在线 · 1 ms · 直连 · 局域网，旁边是「记住」和「控制」按钮。' },
      { title: '跨网络', body: '在一台电脑上点「复制本机连接码」发给对方，对方粘贴进输入框，或直接按 Ctrl+V。连接码 1 小时内有效，只能用一次。', alt: '大厅顶部：「复制本机连接码」按钮和「粘贴对方连接码，加入设备列表」输入框。' },
      { title: '记住设备', body: '点「记住」，两台电脑互存为信任设备。在 ··· 菜单里设为「我的设备」后，双击即可连接，不再确认。', alt: '大厅里的我的设备：笔记本，在线 · 9 ms · 直连，旁边是「控制」按钮。' },
    ],
    tiersTitle: '三级设备',
    tiers: {
      head: ['', '临时设备', '信任设备', '我的设备'],
      rows: [
        ['连入本机', '每次需要对方允许', '弹窗确认', '免确认'],
        ['保存', '关窗口后移除', '「记住」后两边互存', '在 ··· 菜单里设置'],
        ['AI Agent（exec / cp）', '—', '第一次连接时弹窗确认，60 秒内不再确认', '直接执行'],
        ['锁屏控制', '—', '—', '可以（需被控端后台服务）'],
      ],
    },
    consentTitle: '被控端的确认弹窗',
    consentBody: '弹窗出现后 300 毫秒内的点击会被忽略，按回车也不会放行，避免误触。按 Esc、关掉弹窗或 30 秒倒计时结束，都算拒绝。',
    consentTry: '打开示意弹窗',
    consentReadout: { enter: '按回车不会放行。', esc: '已拒绝（Esc）。', timeout: '已拒绝（倒计时结束）。', deny: '已拒绝。', allow: '已允许。', early: '弹窗刚出现，这次点击被忽略。' },
    consentName: '主力机',
    code: {
      title: '连接码里有什么',
      body: '`rc1` 后面是一段 Base58 文本，不含 0、O、I、l，所以双击就能整段选中。里面依次是：版本号、对方的 32 字节公钥、8 字节一次性令牌、去哪里找它（全部自建中转地址，最多 8 个，接收方同时尝试；或公共节点编号）、最多 3 个直连地址，最后是 4 字节 BLAKE3 校验。',
      fields: { version: '版本 · 1 B', key: '公钥 · 32 B', token: '一次性令牌 · 8 B', find: '去哪里找 · 1 + N B', addrs: '直连地址 · 1 B 个数 + 每个 7 或 19 B', check: 'BLAKE3 校验 · 4 B' },
      fieldNotes: {
        version: '当前是 2；版本 1 只能带一个中转地址，仍可读取。',
        key: '对方用来见新设备的公钥。',
        token: '发码的一方只在内存里保留；用过一次就作废。',
        find: '全部自建中转地址（最多 8 个，首选在前），或公共节点编号。',
        addrs: '最多 3 个。每个是 1 字节类型、4 字节 IPv4 或 16 字节 IPv6、2 字节端口，接收方直接尝试。',
        check: '对前缀和内容算 BLAKE3，取前 4 字节；错一个字符就对不上。',
      },
      togglesTitle: '改一下内容，重新编码',
      relays: '自建中转',
      noRelay: '不用自建中转（公共节点 1 号）',
      addrsTitle: '直连地址（最多 3 个）',
      mix: 'Base58 把整段内容当作一个大数来转换，所以改动任何一处，整段码几乎都会变。',
      typoTitle: '改一个字符试试',
      typoLabel: '连接码',
      ok: '校验通过。',
      checksum: '校验失败：有错字或缺了一段。',
      notBase58: '不是 Base58：0、O、I、l 不在字符表里。',
      prefix: '前缀不对：连接码以 rc1 开头。',
      restore: '恢复原码',
      dblclick: '双击上面的码试试：整段会一起选中。',
      lifetime: '1 小时内单次有效',
      demo: '演示数据：随机密钥和文档保留地址，不能用于连接。本站没有粘贴真实连接码的输入框：真实的码里有一次性令牌和你的 IP 地址。',
      relayTitle: '中转码 rcr1…',
      relayBody: '中转地址（最多 4 个，可以同时写 IPv4 与 IPv6）加 16 字节分组密钥。出示这个码的电脑会成为这个中转的成员，直到在中转上删掉这个码，所以它只该粘贴进 Remote Control 的设置。',
      relayFields: { version: '版本 · 1 B', count: '地址个数 · 1 B', urls: '中转地址', key: '分组密钥 · 16 B', check: 'BLAKE3 校验 · 4 B' },
    },
    keysTitle: '密钥',
    keysBody: '设备密钥是 Ed25519（iroh），每台电脑一把。会话窗口用临时密钥，并出示一份由设备密钥签名、12 小时有效的 `rcd1…` 设备证明。',
  },
  en: {
    label: 'Connecting and trust',
    title: 'No account: keys and one-time connection codes',
    lead: 'Each PC has its own device key, stored in `%APPDATA%\\remote-control`. Two PCs meet the first time through LAN discovery or a connection code that works once within 1 hour. After that, the device tier (Temporary, Trusted or My Devices) decides whether an incoming connection needs approval.',
    steps: [
      { title: 'Same LAN', body: 'The other PC shows up under Temporary Devices. Click Control, and you connect once the other side allows it. PCs find each other with a broadcast on UDP port 47821 every 2 s.', alt: 'Temporary Devices in the lobby: Study Laptop, Online · 1 ms · Direct · LAN, with Remember and Control buttons.' },
      { title: 'Across networks', body: 'On one PC, click Copy Connection Code and send it to the other, which pastes it into the box or just presses Ctrl+V. The code works once within 1 hour.', alt: 'Top of the lobby: the Copy Connection Code button and the box Paste peer connection code to add device.' },
      { title: 'Remember the device', body: 'Click Remember, and the two PCs keep each other as Trusted Devices. Set one as My Devices in the ··· menu, and a double-click connects without a prompt.', alt: 'My Devices in the lobby: Laptop, Online · 9 ms · Direct, with a Control button.' },
    ],
    tiersTitle: 'Three device tiers',
    tiers: {
      head: ['', 'Temporary Devices', 'Trusted Devices', 'My Devices'],
      rows: [
        ['Incoming connection', 'The other side allows it each time', 'Prompt to confirm', 'No prompt'],
        ['Kept', 'Removed when the window closes', 'Both sides keep it after Remember', 'Set in the ··· menu'],
        ['AI agents (exec / cp)', '—', 'Prompt on the first connection, none within 60 s', 'Run right away'],
        ['Lock-screen control', '—', '—', 'Yes (needs the host’s background service)'],
      ],
    },
    consentTitle: 'The host’s consent popup',
    consentBody: 'Clicks in the first 300 ms after the popup appears are ignored, and Enter does not accept it, so it can’t be allowed by accident. Esc, closing it, or the end of the 30 s countdown all refuse.',
    consentTry: 'Open the sample popup',
    consentReadout: { enter: 'Enter does nothing here.', esc: 'Refused (Esc).', timeout: 'Refused (countdown ended).', deny: 'Refused.', allow: 'Allowed.', early: 'The popup just appeared, so this click was ignored.' },
    consentName: 'Main PC',
    code: {
      title: 'What’s in a connection code',
      body: 'After `rc1` comes Base58 text without 0, O, I or l, so a double-click selects all of it. In order it holds a version byte, the peer’s 32-byte public key, an 8-byte one-time token, where to find the peer (every private relay URL, up to 8, which the receiver tries at once, or a public relay number), up to 3 direct addresses, and a 4-byte BLAKE3 checksum.',
      fields: { version: 'version · 1 B', key: 'public key · 32 B', token: 'one-time token · 8 B', find: 'where to find · 1 + N B', addrs: 'direct addresses · 1 B count + 7 or 19 B each', check: 'BLAKE3 checksum · 4 B' },
      fieldNotes: {
        version: 'Currently 2. Version 1 carried a single relay URL and is still read.',
        key: 'The key the peer meets new devices with.',
        token: 'Kept only in the sender’s memory; void after one use.',
        find: 'Every private relay URL (up to 8, primary first), or a public relay number.',
        addrs: 'Up to 3. Each is a 1-byte type, a 4-byte IPv4 or 16-byte IPv6 address and a 2-byte port, tried directly by the receiver.',
        check: 'First 4 bytes of BLAKE3 over the prefix and the content; one wrong character fails it.',
      },
      togglesTitle: 'Change the content and re-encode',
      relays: 'Private relays',
      noRelay: 'No private relay (public relay 1)',
      addrsTitle: 'Direct addresses (up to 3)',
      mix: 'Base58 converts the whole content as one big number, so changing anything changes almost the whole code.',
      typoTitle: 'Change one character',
      typoLabel: 'Connection code',
      ok: 'Checksum OK.',
      checksum: 'Checksum failed: a typo or a missing piece.',
      notBase58: 'Not Base58: 0, O, I and l are not in the alphabet.',
      prefix: 'Wrong prefix: connection codes start with rc1.',
      restore: 'Restore the code',
      dblclick: 'Double-click the code above: the whole code is selected at once.',
      lifetime: 'Single use, valid for 1 hour',
      demo: 'Demo data: a random key and documentation addresses; it can’t connect to anything. This site has no field for a real code, because a real code carries a one-time token and your IP addresses.',
      relayTitle: 'Relay code rcr1…',
      relayBody: 'Relay URLs (up to 4, IPv4 and IPv6 together) plus a 16-byte group key. Any PC that presents it becomes a member of that relay until the code is deleted on the relay, so paste it only into Remote Control’s settings.',
      relayFields: { version: 'version · 1 B', count: 'URL count · 1 B', urls: 'relay URLs', key: 'group key · 16 B', check: 'BLAKE3 checksum · 4 B' },
    },
    keysTitle: 'Keys',
    keysBody: 'The device key is Ed25519 (iroh), one per PC. Session windows use an ephemeral key and present an `rcd1…` device proof that the device key signed, valid for 12 hours.',
  },
} as const;
```

**Consent card.** `consentTry` opens the `ConsentPopup` (kind `temp-lan`, name `consentName`)
inside the card and moves focus to it. Real behaviour: a 300 ms cooldown ignores clicks (shows
`early`); Enter shows `enter`; Esc → `esc`; `拒绝`/close → `deny`; `允许` → `allow`; the 30 s
countdown runs in real time with the amber bar shrinking, then `timeout`. Focus returns to the
button when the popup closes. Label `界面示意`.

**Code panel (live encoder).**
- Payload built exactly per facts N17 with `@noble/hashes/blake3` (`blake3(prefix ‖ payload)`,
  first 4 bytes) and a 30-line Base58 encoder (alphabet from N18). Random 32-byte key and 8-byte
  token from `crypto.getRandomValues` at load (not a real Ed25519 key; labelled demo).
- Controls: relay chips `relay-a https://203.0.113.7:7843/`, `relay-b https://[2001:db8::7]:7843/`
  and `noRelay` (find tag `2`, number `1`); address chips `192.168.1.20:51420`,
  `198.51.100.23:51420`, `[2001:db8::20]:51420` (max 3, default first two). Each change re-encodes
  (< 1 ms) and the code text crossfades (`--dur-state`; instant under reduced motion).
- Byte strip: one hex cell per byte, grouped by field, coloured: version `--faint` border, key
  `--accent`, token `--amber-text`, find `--sky`, addresses `--green`, checksum `--link`. Hover or
  focus a group (each group is a `button`) highlights it and shows `fieldNotes`.
- Typo test: a text input prefilled with the code. On input, decode with the same rules: wrong
  prefix → `prefix`; any char outside the alphabet → `notBase58`; checksum mismatch → `checksum`;
  else `ok`. `restore` button. Result in `aria-live`.
- The code is shown in a `<code>` element without `user-select` overrides: a normal double-click
  selects the whole code because Base58 has no punctuation. `dblclick` caption under it.
- `rcr1` twin: same encoder, payload `1, count, (len, url)…, 16-byte random key`, using the
  selected relays (or relay-a if none), with its own byte strip (key bytes `--amber-text`).
- Unit test `codes.test.ts`: encode → decode round trip; every single-character substitution in the
  alphabet fails the check; a `0` fails as not Base58.

**Client script (`connect.ts`, `codes.ts`).** `codes.ts` loads lazily near the viewport (it pulls
BLAKE3).

**Reduced motion / no JS.** A build-time sample code (fixed bytes, computed at build in Node with
the same `codes.ts`) and its byte strip render statically; the popup renders static, open, with
`30 秒后自动拒绝`.

**Acceptance criteria.** Three crops show the real screenshot (no replica); the tiers table never
says Trusted Devices prompt "once ever"; the consent popup text matches facts D18a; editing one
character shows `校验失败`, typing `0` shows `不是 Base58`; the demo label is visible next to the code;
there is no input that invites pasting a real code (the only input is the prefilled typo test,
labelled as demo).

**Budget.** `connect.ts` ≤ 4 KB gz; `codes.ts` + BLAKE3 ≤ 8 KB gz (lazy).

### 3.7 `network`: direct first

**Purpose.** NAT traversal and path selection, driven by a port of the product's selector, with
the honest limits from the README matrix.

**Layout, desktop (≥ 1024 and `(pointer: fine)`).** `SectionHead`. Then a two-column
scrollytelling block: left (cols 1–5) the seven README matrix rows as cards; right (cols 6–12) the
**Path Lab**, `position: sticky; top: calc(var(--nav-h) + 24px)`, height ≤ `calc(100svh − 120px)`.
As each row card crosses the viewport middle (IntersectionObserver, rootMargin `-45% 0 -45% 0`),
the lab loads that row's scenario, unless the visitor used a lab control in the last 8 s (then a
small `following` note with a `resume` button appears). Every card also has a `showInLab` button.
After the block: the selection-rules strip (4 cells) and the doctor card (checks | transcript).

**Layout, below 1024 or coarse pointer.** No sticky. The Path Lab comes first (portrait topology
below 768), then the seven cards, each with `showInLab` (scrolls to the lab and loads the
scenario). No auto-advance.

**Path Lab (signature piece; three.js, the site's only three.js scene).**
- Panel: `.panel` over `--dot-grid`, header with `labTitle`, `Tag kind="simulated"`, the `×1 / ×10`
  toggle and a pause button. Body: canvas (alpha, transparent) over the build-time SVG poster.
  Footer: pickers for each end (`This PC` / `Other PC`, radio chips), toggles `sameLan` and
  `relays`, the HUD `LobbyRow` (`笔记本` / `Laptop`, status from the sim), the result line, and a
  mono event log (last 5 events).
- Topology (`src/lib/pathsim/topology.ts`, lead): This PC (cobalt, left; bottom in portrait), the
  laptop (sky, right; top in portrait), NAT boxes beside each end (only in NAT scenarios), the
  public iroh node above centre, relay-a and relay-b behind centre (only when `relays` is on), a
  firewall wall at This PC (UDP-blocked case), a tunnel for the virtual-LAN case.
- Paths: `lan`, `punch` (through both NATs), `ipv6`, `vlan`, `relayA`, `relayB`, `public` (dotted,
  `--path-public`, label `publicLabel`). Colour by kind and state: direct green, relay amber,
  public dim dotted, stale amber blinking (3 blinks in 450 ms), dead red then fading (600 ms),
  failed hole-punch drawn as a red dashed ghost.
- Packets: video shards flow from the laptop to This PC along the path carrying data (sky rounded
  squares), sparse input dots flow back (white). Probe rings pulse along every open path every
  500 ms (the real interval). Flight time = `oneWayDelay × 100` so a relay is visibly slower.
- Click or tap a path to cut it (hit radius 12 px, 22 px on touch); click again to restore. One
  DOM `<button aria-pressed>` per visible path sits over its midpoint for keyboard and screen
  readers (`cutLabel` / `restoreLabel`). The canvas is `aria-hidden`.
- Behaviour comes from `PathSim` (section 4.4) with real timings: a cut path goes stale after
  1.5 s; the data moves at the next 1 s reselect; a cut direct path (`punch`, `ipv6`, `lan`,
  `vlan`) re-opens at the next 5 s hole-punch retry and takes the data back by the
  "direct when close" rule; a cut relay stays down until restored; `relays` off in the symmetric
  case leaves only the public path: the picture pauses and the session ends after 10 s (banner
  countdown in the HUD); `UDP blocked` removes direct paths and moves relays to TCP after 2.5 s.
- Path RTTs are illustrative (shown with `示意`): lan 2 ms, ipv6 18, punch 22, vlan 24, relayA 38
  (TCP 44), relayB 52 (TCP 58), public 160. relay-a is the primary relay.
- Rendering (follow these; they are the measured-safe choices): `WebGLRenderer({ antialias:
  false, alpha: true, powerPreference: 'low-power' })`, DPR `min(devicePixelRatio, 2)` (1.5 on
  touch), orthographic isometric camera (static; labels are DOM positioned once per resize from
  `project()`); nodes as `ExtrudeGeometry` rounded rects in the icon's proportions with unlit
  `MeshBasicMaterial` vertex-colour gradients (no lights); paths sampled to 128 points and packed
  into one `RGBA32F DataTexture`; lines as instanced screen-space ribbons in one draw call;
  packets as one `InstancedBufferGeometry` quad with a ring buffer of 600 instances (attributes
  `pathIndex, birth, flight, kind`), positioned in the vertex shader from the path texture, so
  the CPU only writes new spawns (`addUpdateRange`); a second draw of the same buffer at 3× size
  and 12% alpha is the halo. ≤ 5 draw calls. No ground shader: the CSS dot grid shows through.
- Frame-time governor: median frame time over 60 frames; above 18 ms lower DPR by 0.25 (floor 1)
  and halve spawns; above 24 ms after that, stop WebGL and switch to SVG mode (the sim keeps
  running; the poster's paths take state classes).
- Load: `nearViewport(lab, () => import('./pathlab-gl'))` only if WebGL2, no reduced motion, no
  `saveData`, and `deviceMemory` ≥ 4 or unknown. Otherwise, and before the chunk arrives, the SVG
  poster is the lab: same geometry, paths recoloured by the sim through CSS classes, no packets.
  The canvas fades in over the poster (400 ms) after its first frame. The render loop runs only
  while the lab is visible and the tab is shown.

**Scenario resolution** (`scenarioFor(a, b, { sameLan, relays })` in `pathsim/scenarios.ts`),
first match wins: `sameLan` → row 1; either `udp` → row 7; either `public` → row 3; both `ipv6` →
row 2; both `vlan` → row 5; both `home` → row 4; both `sym` → row 6; anything else → `unlisted`
(the lab shows the `unlisted` line and draws only the public path as "address exchange", no
data). Row → paths: 1 `{lan, public}`, 2 `{ipv6, public}`, 3 `{punch, public}`, 4 `{punch, public}`,
5 `{vlan, public}`, 6 `{public}` + failed punch ghost, 7 `{public}` over TCP; `relays` adds
`{relayA (primary), relayB}` to every row. Initial state: row 4 with `relays` on. Card buttons
for rows 1–5 keep the current `relays` toggle; rows 6 and 7 switch it on (the visitor can switch
it off to see the public-only pause).

**Copy (`src/sections/network/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '网络',
    title: '先打洞直连，打不通再走你的中转',
    lead: '连接基于 iroh（QUIC）。默认由 iroh 的免费公共节点帮两端交换地址、协助打洞；这些节点不转发画面和键鼠。如果只剩经过公共节点的线路，画面暂停，10 秒后结束会话。公网辅助连接可以在「设置 → 网络与发现」里关闭。',
    labTitle: '路径实验室',
    hint: '点一条线路，把它切断。',
    pickers: { a: '这台电脑', b: '对方电脑' },
    nets: { home: '家用宽带', public: '有公网 IP', ipv6: '有 IPv6', sym: '严格公司或校园网（对称 NAT）', vlan: '虚拟局域网（EasyTier / Tailscale）', udp: '防火墙屏蔽 UDP' },
    sameLan: '两台在同一局域网',
    relays: '已配置自建中转（relay-a 为首选，relay-b）',
    paths: { lan: '直连（局域网）', punch: '直连（打洞）', ipv6: 'IPv6 直连', vlan: '直连（虚拟网卡）', relayA: 'relay-a', relayB: 'relay-b', public: 'iroh 公共节点' },
    publicLabel: '只交换地址',
    cutLabel: '切断「{path}」',
    restoreLabel: '恢复「{path}」',
    hud: { name: '笔记本', direct: '在线 · {ms} ms · 直连', relay: '在线 · {ms} ms · 经自建中转', paused: '画面暂停 · {s} 秒后结束会话', ended: '会话已结束', none: '没有可用线路' },
    results: {
      lan: '局域网直连（1~5 ms）。',
      ipv6: '两端都有 IPv6：IPv6 直连。',
      public: '一端有公网 IP：直连。',
      home: '家用宽带 ↔ 家用宽带：NAT 打洞直连。',
      vlan: '经虚拟网卡直连。',
      sym: '两端都是严格的对称 NAT：打洞会失败，需要自建中转。',
      udp: '防火墙屏蔽了所有 UDP：需要自建中转，会自动走 TCP。',
      unlisted: 'README 未列出这种组合。运行 `remote-control doctor` 查看两端的 NAT 类型。',
      publicOnly: '没有自建中转时只剩公共节点这条线路：画面暂停，10 秒后结束会话。',
    },
    events: {
      cut: 't+{t} s  切断 {path}',
      restore: 't+{t} s  恢复 {path}',
      stale: 't+{t} s  {path} 1.5 秒没有收到包，判定失效',
      switch: 't+{t} s  数据改走 {path}（每秒重新选路一次）',
      punch: 't+{t} s  打洞重试（每 5 秒一次）',
      back: 't+{t} s  {path} 恢复；得分接近时优先直连，切回',
      udpDead: 't+{t} s  UDP 2.5 秒没有回包，{path} 改走 TCP',
      paused: 't+{t} s  只剩公共节点线路：画面暂停',
      ended: 't+{t} s  暂停满 10 秒，会话结束',
    },
    following: '已暂停跟随页面滚动',
    resume: '继续跟随',
    showInLab: '在实验室里看',
    pause: '暂停模拟', play: '继续模拟',
    caption: '选路函数逐行移植自 {tag} 的 select.rs，并通过了源码里的 7 组选路测试和丢包衰减测试。线路延迟为示意值。',
    matrixTitle: '什么网络能直连',
    matrixCaption: '表格摘自项目 README。第 4、6 行的映射表是一般 NAT 行为的原理示意，地址为文档保留地址。',
    rows: [
      { env: '同一局域网 / Wi-Fi', way: '局域网直连（1~5 ms）', note: '电脑每 2 秒在 UDP 47821 端口广播一次，互相发现。' },
      { env: '两端均有 IPv6', way: 'IPv6 直连', note: '两端的地址都能从外网直接到达，不需要打洞。' },
      { env: '任一端有公网 IP', way: '直连', note: '另一端直接连向有公网地址的一端。' },
      { env: '普通家用宽带 ↔ 普通家用宽带', way: 'NAT 打洞直连', note: '公共节点告诉两端对方的公网地址，两端同时向对方发包；各自的 NAT 记下这次映射后，对方的包就能进来。', table: 'cone' },
      { env: 'EasyTier / Tailscale 等虚拟局域网', way: '经虚拟网卡直连', note: '两台电脑在虚拟网卡上互相可见，按局域网的方式直连。' },
      { env: '两端均为严格公司 / 校园网（对称 NAT）', way: '需自建中转', note: '对称 NAT 给每个目标分配不同的外网端口，公共节点看到的端口和对方要连的端口对不上，打洞失败。', table: 'symmetric' },
      { env: '防火墙屏蔽所有 UDP', way: '需自建中转（自动走 TCP）', note: '打洞和 QUIC 都依赖 UDP；自建中转在 UDP 不通时改走 TCP。' },
    ],
    nat: {
      head: ['内网地址', '发往', '外网映射'],
      cone: [['192.168.1.20:53012', '公共节点', '198.51.100.23:41822'], ['192.168.1.20:53012', '对方电脑', '198.51.100.23:41822']],
      symmetric: [['192.168.1.20:53012', '公共节点', '198.51.100.23:41822'], ['192.168.1.20:53012', '对方电脑', '198.51.100.23:52310']],
      coneNote: '圆锥 NAT：发往任何目标都用同一个外网端口，公共节点看到的地址就是对方能连的地址。',
      symNote: '对称 NAT：每个目标一个新端口，公共节点交换出去的地址已经失效。',
      illustration: '原理示意',
    },
    rulesTitle: '选路规则',
    rules: [
      { body: '每条线路按往返时间打分，最近 4 秒里每 1% 丢包按往返时间多 10% 计入。', file: 'crates/rc-proto/src/select.rs' },
      { body: '只有明显更好的线路才会接管：得分低 10% 且至少 5 ms，选择不会来回跳。得分接近时优先直连。', file: 'crates/rc-proto/src/select.rs' },
      { body: '会话期间每 500 ms 探测一次所有线路。一条线路 1.5 秒收不到包就判定失效，约 2 秒内换到别的线路，不需要重连。打洞每 5 秒重试一次，直连恢复后按同样的规则切回。', file: 'vendor/iroh/PATCHES.md' },
      { body: '还有别的线路可用时，公共节点从不承载数据。', file: 'crates/rc-proto/src/select.rs' },
    ],
    doctor: {
      title: '网络诊断',
      body: '打不通时先跑一次诊断：「设置 → 网络诊断」，或命令行 `remote-control doctor`。它检查 NAT 类型（圆锥 / 对称）、IPv6 直连或 NAT66、Windows 防火墙、代理或 TUN 网卡干扰、公共节点的 UDP 可达性、局域网发现，以及自建中转的延迟和失败原因（超时、DNS、证书、端口拒绝、不可达）。报告可以脱敏复制；关闭公网辅助连接时，诊断不会联系公共节点。Android 和 iOS 端也有网络检测。',
      checks: ['NAT 类型', 'IPv6 直连 / NAT66', 'Windows 防火墙', '代理或 TUN 网卡', '公共节点 UDP 可达', '局域网发现', '自建中转延迟'],
      fixesTitle: '一键修复',
      fixes: ['开启公网辅助连接', '一键开启 IPv6', '一键放行防火墙', '配置自建中转'],
      transcriptTitle: 'PowerShell — remote-control doctor（节选）',
    },
  },
  en: {
    label: 'Networking',
    title: 'Direct first, your own relay when that fails',
    lead: 'Connections run on iroh (QUIC). By default, free public iroh nodes exchange the two ends’ addresses to help hole-punching; they never carry video or input. If a path through a public node is all that’s left, the picture pauses and the session ends after 10 s. Public Relay Assist can be turned off under Settings → Network & Discovery.',
    labTitle: 'Path Lab',
    hint: 'Click a path to cut it.',
    pickers: { a: 'This PC', b: 'Other PC' },
    nets: { home: 'Home broadband', public: 'Public IP', ipv6: 'IPv6', sym: 'Strict corporate or campus (symmetric NAT)', vlan: 'Virtual LAN (EasyTier / Tailscale)', udp: 'Firewall blocks UDP' },
    sameLan: 'Both on the same LAN',
    relays: 'Private relays set up (relay-a primary, relay-b)',
    paths: { lan: 'Direct (LAN)', punch: 'Direct (hole-punched)', ipv6: 'Direct IPv6', vlan: 'Direct (virtual adapter)', relayA: 'relay-a', relayB: 'relay-b', public: 'public iroh node' },
    publicLabel: 'addresses only',
    cutLabel: 'Cut {path}',
    restoreLabel: 'Restore {path}',
    hud: { name: 'Laptop', direct: 'Online · {ms} ms · Direct', relay: 'Online · {ms} ms · Private Relay', paused: 'Picture paused · session ends in {s} s', ended: 'Session ended', none: 'No usable path' },
    results: {
      lan: 'Direct LAN (1–5 ms).',
      ipv6: 'Both ends have IPv6: direct IPv6.',
      public: 'One end has a public IP: direct.',
      home: 'Home broadband ↔ home broadband: direct NAT hole-punching.',
      vlan: 'Direct over the virtual adapter.',
      sym: 'Both ends are on strict symmetric NAT: hole-punching fails, so you need a private relay.',
      udp: 'A firewall blocks all UDP: you need a private relay, which switches to TCP automatically.',
      unlisted: 'The README doesn’t list this combination. Run `remote-control doctor` to see each side’s NAT type.',
      publicOnly: 'Without a private relay, only the path through a public node is left: the picture pauses and the session ends after 10 s.',
    },
    events: {
      cut: 't+{t} s  cut {path}',
      restore: 't+{t} s  restore {path}',
      stale: 't+{t} s  {path}: nothing received for 1.5 s, stale',
      switch: 't+{t} s  data moves to {path} (reselect runs every second)',
      punch: 't+{t} s  hole-punch retry (every 5 s)',
      back: 't+{t} s  {path} is back; direct wins when scores are close, switching back',
      udpDead: 't+{t} s  no UDP reply for 2.5 s, {path} moves to TCP',
      paused: 't+{t} s  only a public-node path is left: picture paused',
      ended: 't+{t} s  paused for 10 s, session ended',
    },
    following: 'Stopped following the page',
    resume: 'Follow again',
    showInLab: 'Show in the lab',
    pause: 'Pause simulation', play: 'Resume simulation',
    caption: 'The path choice is a line-by-line port of select.rs at {tag} and passes the source’s seven path-choice tests and its loss-decay test. Path latencies are illustrative.',
    matrixTitle: 'Which networks connect directly',
    matrixCaption: 'Rows from the project README. The mapping tables in rows 4 and 6 illustrate general NAT behaviour, with documentation addresses.',
    rows: [
      { env: 'Same LAN / Wi-Fi', way: 'Direct LAN (1–5 ms)', note: 'PCs find each other with a broadcast on UDP port 47821 every 2 s.' },
      { env: 'Both ends have IPv6', way: 'Direct IPv6', note: 'Both addresses can be reached from outside, so no hole-punching is needed.' },
      { env: 'Either end has a public IP', way: 'Direct', note: 'The other end connects straight to the public address.' },
      { env: 'Home broadband ↔ Home broadband', way: 'Direct NAT hole-punching', note: 'The public node tells each end the other’s public address and both send packets at once; once each NAT has recorded the mapping, the other side’s packets get in.', table: 'cone' },
      { env: 'EasyTier / Tailscale / virtual LAN', way: 'Direct over virtual adapter', note: 'The two PCs see each other on the virtual adapter and connect as on a LAN.' },
      { env: 'Both ends on strict corporate / campus symmetric NAT', way: 'Requires private relay', note: 'A symmetric NAT gives each destination a different external port, so the port the public node saw is not the one the peer must reach, and hole-punching fails.', table: 'symmetric' },
      { env: 'Firewall blocks all UDP', way: 'Requires private relay (via TCP)', note: 'Hole-punching and QUIC both need UDP; a private relay switches to TCP when UDP is blocked.' },
    ],
    nat: {
      head: ['Internal address', 'To', 'External mapping'],
      cone: [['192.168.1.20:53012', 'public node', '198.51.100.23:41822'], ['192.168.1.20:53012', 'other PC', '198.51.100.23:41822']],
      symmetric: [['192.168.1.20:53012', 'public node', '198.51.100.23:41822'], ['192.168.1.20:53012', 'other PC', '198.51.100.23:52310']],
      coneNote: 'Cone NAT: one external port for every destination, so the address the public node saw is the one the peer can reach.',
      symNote: 'Symmetric NAT: a new port for each destination, so the address passed on is already stale.',
      illustration: 'Illustration of the principle',
    },
    rulesTitle: 'Path selection',
    rules: [
      { body: 'Each path is scored by round trip, with each 1% of loss over the last 4 s counted as 10% more round trip.', file: 'crates/rc-proto/src/select.rs' },
      { body: 'A path takes over only when clearly better, by 10% of the score and at least 5 ms, so the choice doesn’t flap. When scores are close, a direct path wins.', file: 'crates/rc-proto/src/select.rs' },
      { body: 'During a session every path is probed every 500 ms. A path that receives nothing for 1.5 s counts as stale and is replaced within about 2 s, with no reconnect. Hole-punching retries every 5 s, and a recovered direct path takes over again by the same rules.', file: 'vendor/iroh/PATCHES.md' },
      { body: 'A public node never carries data while any other path is open.', file: 'crates/rc-proto/src/select.rs' },
    ],
    doctor: {
      title: 'Network Diagnostics',
      body: 'When a connection fails, run Settings → Network Diagnostics or `remote-control doctor`. It checks NAT type (cone or symmetric), direct IPv6 or NAT66, Windows Firewall, proxy or TUN interference, the public node over UDP, LAN discovery, and private relay latency with the reason when it fails (timeout, DNS, TLS, refused, unreachable). The report copies sanitized, and with Public Relay Assist off the check never contacts public nodes. Android and iOS have a network check too.',
      checks: ['NAT type', 'IPv6 direct / NAT66', 'Windows Firewall', 'Proxy or TUN adapter', 'Public node over UDP', 'LAN discovery', 'Private relay latency'],
      fixesTitle: 'One-click fixes',
      fixes: ['Enable Public Assist', 'Enable IPv6', 'Allow in Firewall', 'Configure Private Relay'],
      transcriptTitle: 'PowerShell — remote-control doctor (excerpt)',
    },
  },
} as const;

// Doctor transcript lines, verbatim formats from doctor.rs (facts 7.5); values illustrative.
export const doctorTranscript = {
  zh: [
    { k: 'i', t: String.raw`.\remote-control.exe doctor` },
    { k: 'o', t: '正在检测网络环境，请稍候（约 3~5 秒）…' },
    { k: 'o', t: 'Remote Control {version} — 网络诊断报告 (3412 ms)' },
    { k: 'warn', t: '[WARN] 网络基本可用，有 1 项限制或优化建议' },
    { k: 'o', t: '  圆锥 NAT · IPv6 可直连 · 公网辅助 46 ms' },
    { k: 'o', t: '' },
    { k: 'warn', t: '[WARN] 检测到代理 TUN / VPN 虚拟网卡' },
    { k: 'o', t: '       默认路由正经过虚拟网卡：Mihomo' },
    { k: 'o', t: '       建议: 本程序默认绕过系统代理，但 TUN / VPN 网卡可能接管 UDP 穿透与中转流量。请在代理软件中将 remote-control.exe 设为直连（Clash/Mihomo 可点击下方复制规则；v2rayN 请在「设置 → 路由设置」添加进程直连）。若你已配好进程直连且下方直连/中转结果正常，可忽略此提示。' },
    { k: 'ok', t: '[OK]   圆锥型 NAT（具备 P2P 穿透条件）' },
    { k: 'o', t: '       外网映射：198.51.100.23:41822' },
    { k: 'ok', t: '[OK]   Windows 防火墙已放行' },
    { k: 'ok', t: '[OK]   局域网环境正常' },
    { k: 'o', t: '       局域网发现已开启，网络配置文件为专用/域网络' },
    { k: 'n', t: '…' },
  ],
  en: [
    { k: 'i', t: String.raw`.\remote-control.exe doctor` },
    { k: 'o', t: 'Checking network environment (3–5 s)…' },
    { k: 'o', t: 'Remote Control {version} — Network Diagnostics (3412 ms)' },
    { k: 'warn', t: '[WARN] Mostly good, with 1 item(s) to note' },
    { k: 'o', t: '  Cone NAT · IPv6 Direct · Public assist 46 ms' },
    { k: 'o', t: '' },
    { k: 'warn', t: '[WARN] Proxy TUN / VPN virtual adapter detected' },
    { k: 'o', t: '       Default route goes through virtual adapter: Mihomo' },
    { k: 'o', t: '       Fix: Remote Control ignores system HTTP proxies, but TUN/VPN adapters may hijack UDP hole-punching and relay traffic. Exclude remote-control.exe in your proxy app. If you already configured process bypass and the results below look good, you can ignore this.' },
    { k: 'ok', t: '[OK]   Cone NAT (eligible for P2P hole-punching)' },
    { k: 'o', t: '       Mapped external address: 198.51.100.23:41822' },
    { k: 'ok', t: '[OK]   Windows Firewall allows this app' },
    { k: 'ok', t: '[OK]   LAN environment OK' },
    { k: 'o', t: '       LAN discovery enabled; network profile is Private/Domain' },
    { k: 'n', t: '…' },
  ],
} as const;
```

The transcript's `{version}` is filled with `release.windows.version` at build (`fill()`). Add the
title strings to `appStrings` (source file `apps/remote-control/src/doctor.rs`) for the source
check.

**Doctor card.** Left (cols 1–5): body, the seven `checks` resolving top to bottom when the card
is 40% visible (each row: spinner 120 ms → check or warn icon; the proxy row ends as warn, others
check), then the four `fixes` as static chips. Right (cols 6–12): the transcript in a `.win .term`
(`[OK]` green, `[WARN]` amber text, long lines wrap with a 7-space hanging indent on mobile).

**Client script (`network.ts`, `pathlab-gl.ts`).** `network.ts`: pickers, toggles, sticky IO
driver, SVG mode rendering, HUD, event log, doctor animation; it owns one `PathSim` and advances
it in a `rafLoop` (fixed 10 ms internal steps, `×10` runs ten times as many steps). `pathlab-gl.ts`
(lazy chunk with three.js) subscribes to the sim state and draws.

**Reduced motion / no JS.** No WebGL and no packets. The SVG poster shows the scenario's final
state; state changes are instant; the sim advances in discrete 500 ms steps with the event log as
the narrative; cutting a path works. No JS: the poster for row 4 (hole-punched direct carrying
data) with the result line, the seven cards and tables, rules, doctor transcript; pickers hidden.

**Acceptance criteria.**
- Default state: row 4 scenario, direct (hole-punched) path green with sky packets, public node
  dotted with `只交换地址`, HUD `在线 · 22 ms · 直连` with `示意`.
- Cutting the direct path with relays on: amber blink within 1.5 s, data on relay-a within 2.5 s,
  HUD `经自建中转`, then back to direct after the next 5 s retry; the event log shows the times.
- Row 6 with relays off: HUD counts down `画面暂停 · … 秒后结束会话` from 10 to `会话已结束`.
- No copy anywhere says direct "always" wins or that the lab picks the lowest-latency path.
- `node --test` passes the six ported Rust tests and the scenario tests (section 4.4).
- At 390 px the portrait topology fits without horizontal scroll and paths remain tappable.

**Budget.** `network.ts` ≤ 10 KB gz; `pathsim` ≤ 6 KB gz (shared with relay); `pathlab-gl.ts` ≤
8 KB gz plus three.js ≤ 140 KB gz (lazy, measured 134 KB for this feature set). GPU ≤ 3 ms per
frame on Intel UHD 620 at 1440×900; CPU ≤ 1.5 ms per frame.

### 3.8 `relay`: private relay and failover

**Purpose.** For networks that can't hole-punch: one Docker image in three steps, the admin TUI,
and failover between relays shown by the same engine as the Path Lab.

**Layout, desktop.** `SectionHead`. Row A: steps and the compose `CodeBlock` with port chips
(cols 1–5) | TUI replica (cols 6–12). Row B: members and guests card (cols 1–6) | zero-config card
(cols 7–12). Row C: the Failover Lab `.panel` (`.container--wide`): lobby sidebar replica, path
chip and controls (cols 1–4) | strip chart, score table and event log (cols 5–12). Row D: home
relay card.

**Layout, mobile.** Steps, compose (horizontal scroll inside the block only), ports, TUI replica
(horizontal scroll inside its frame, keys bar as tappable buttons), cards, then the lab: controls,
chart (30 s window, 220 px tall), the carrying path's row of the score table with an expand
toggle, log.

**Assets.** None required. `relay-tui.png` is the reference for the replica (do not show both).

**Copy (`src/sections/relay/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '自建中转',
    title: '一个 Docker 镜像，跑在你自己的服务器上',
    lead: '两端都在严格的公司或校园网，或者防火墙屏蔽了所有 UDP 时，需要自建中转。rc-relay 仅转发自有设备的端到端加密流量；镜像支持 linux/amd64 和 linux/arm64，家里的树莓派也能跑。',
    steps: [
      '服务器放行 7843/TCP、7843/UDP 和 7842/UDP。',
      '用下面的 docker-compose 启动。默认自动探测公网 IP 并生成自签证书，地址和证书指纹都写进中转码。',
      '从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui` 复制中转码 `rcr1…`，粘贴到每台电脑的「设置 → 自建中转」。',
    ],
    ports: [
      { port: '7843/TCP', note: 'HTTPS 中转与控制' },
      { port: '7843/UDP', note: 'UDP 数据通道（与 HTTPS 同端口）' },
      { port: '7842/UDP', note: 'QUIC 地址探测、辅助打洞' },
    ],
    composeTitle: 'docker-compose.yml',
    dynamicTitle: '动态 IP 或域名',
    dynamicBody: '加上 `RC_RELAY_PUBLIC`。用 Cloudflare 时，这条 DNS 记录要设为仅 DNS（灰云）。',
    tlsBody: '也可以挂自己的 TLS 证书；`cert_mode = "Reloading"` 时续期不用重启。',
    tuiTitle: '终端管理界面',
    tuiBody: '`docker exec -it rc-relay ui` 管理中转码分组和在线设备。移除设备或踢出访客，1 秒内生效。`rc-relay ui --demo` 用模拟数据预览。',
    tuiHint: '点进下面的界面，用 ↑↓、Tab 和 n c r d u 操作。',
    tuiKicked: '已踢出访客：1 秒内生效。',
    tuiCopied: '中转码已复制（演示，未写入剪贴板）。',
    tuiNote: '界面示意 · 模拟数据，与 rc-relay ui --demo 相同',
    membersTitle: '成员与访客',
    membersBody: '成员：粘贴了同一个中转码的电脑，彼此可以经中转连接；可以建多个中转码分组，分组之间互相隔离。访客：成员上报的「我的设备」「信任设备」和当前的「临时设备」，只能与对应的成员互转。连接码经中转核销后，可与对应成员临时转发 10 分钟。',
    zeroTitle: '零配置',
    zeroBody: '首次启动时自动探测公网 IP、生成自签证书，并把地址和证书指纹编码进中转码，电脑端粘贴即用。',
    lab: {
      title: '多个中转，自动切换',
      body: '配置多个中转时，电脑同时连着全部中转，连接码里带上所有地址；没有会话时中转保持静默，不占带宽。首选中转断开或丢包达到 20% 时，约 2.5~3 秒切到备用，恢复稳定 30 秒后切回。UDP 快速通道 2.5 秒收不到回包就改走 TCP。',
      sidebar: '自建中转',
      states: { primary: '已连接（首选）', temp: '临时接管（首选不可用）', fail: '连接失败', idle: '备用 · 首选不可用时接管' },
      loss: 'relay-a 丢包率',
      unplug: '拔掉 relay-a', plug: '插回 relay-a',
      blockUdp: '屏蔽 UDP', unblockUdp: '恢复 UDP',
      punch: '打洞成功（加一条直连）', unpunch: '去掉直连',
      chipRelay: '经自建中转 · {ms} ms', chipDirect: '直连 · {ms} ms',
      table: { path: '线路', rtt: '往返', loss: '4 秒丢包', score: '得分 = 往返 × (1 + 10 × 丢包)', carrying: '承载数据', transport: '通道' },
      stall: '画面停顿',
      events: {
        lossFail: 't+{t} s  relay-a 最近 4 秒丢包 ≥ 20%，首选判定失效，切到 {to}',
        stale: 't+{t} s  {path} 1.5 秒没有收到包，切到 {to}',
        back: 't+{t} s  relay-a 30 秒内没再失效，首选取回数据',
        udpDead: 't+{t} s  UDP 2.5 秒无回包，{path} 改走 TCP',
        udpBack: 't+{t} s  UDP 恢复，{path} 回到 UDP',
        direct: 't+{t} s  直连打通；得分接近时优先直连，切到直连',
        unplug: 't+{t} s  拔掉 relay-a',
        plug: 't+{t} s  插回 relay-a',
      },
      caption: '切换期间画面会短暂停顿，会话不重连。图中的切换时间由 select.rs 的 TypeScript 移植按源码常量算出，可能与 README 的约数略有出入。',
      retryNote: 'relay-a 不承载数据时只有每 500 ms 一次探测，4 秒内不到 20 个包，丢包率按 0 计；所以丢包一直不消失时，它每过 30 秒会再取回一次数据。这是源码的行为。',
      reset: '重置',
    },
    homeTitle: '放在家里',
    homeBody: '也可以跑在家里的树莓派、Linux 开发板或小服务器上。家里有公网 IPv4 时对所有网络有效；只有 IPv6 时，只能给同样有 IPv6 的外网设备中转：手机 4G/5G 几乎都有，校园网多数有，公司网绝大多数没有。',
    homeGuide: '家用中转指南',
    sourceBuild: '也可以源码编译，用 systemd 部署：`cargo build --release -p rc-relay`，服务文件见 `deploy/rc-relay.service`。',
    docs: '中转文档',
  },
  en: {
    label: 'Private relay',
    title: 'One Docker image on your own server',
    lead: 'When both ends sit behind strict corporate or campus networks, or a firewall blocks all UDP, you need a private relay. rc-relay forwards end-to-end encrypted traffic exclusively for your devices. The image runs on linux/amd64 and linux/arm64, including a Raspberry Pi at home.',
    steps: [
      'Open 7843/TCP, 7843/UDP and 7842/UDP on the server.',
      'Start it with the docker-compose file below. By default it detects the public IP and creates a self-signed certificate; the address and the certificate fingerprint go into the relay code.',
      'Copy the relay code `rcr1…` from `docker logs rc-relay` or `docker exec -it rc-relay ui`, and paste it into Settings → Private Relays on each PC.',
    ],
    ports: [
      { port: '7843/TCP', note: 'HTTPS relay and control' },
      { port: '7843/UDP', note: 'UDP data path (same port as HTTPS)' },
      { port: '7842/UDP', note: 'QUIC address discovery, hole-punch assist' },
    ],
    composeTitle: 'docker-compose.yml',
    dynamicTitle: 'Dynamic IP or a domain name',
    dynamicBody: 'Add `RC_RELAY_PUBLIC`. On Cloudflare, set that DNS record to DNS only (grey cloud).',
    tlsBody: 'You can also mount your own TLS certificate; with `cert_mode = "Reloading"` renewals need no restart.',
    tuiTitle: 'Terminal admin UI',
    tuiBody: '`docker exec -it rc-relay ui` manages relay-code groups and online devices. Removing a device or kicking a guest takes effect within 1 s. `rc-relay ui --demo` previews it with mock data.',
    tuiHint: 'Click into the UI below and use ↑↓, Tab and n c r d u.',
    tuiKicked: 'Guest kicked: takes effect within 1 s.',
    tuiCopied: 'Relay code copied (demo; nothing was written to your clipboard).',
    tuiNote: 'Illustration · mock data, as in rc-relay ui --demo',
    membersTitle: 'Members and guests',
    membersBody: 'Members are PCs that pasted the same relay code; they can reach each other through the relay. You can create several relay-code groups, isolated from each other. Guests are a member’s My Devices, Trusted Devices and current Temporary Devices, and they relay only with that member. A connection code consumed through the relay allows 10 min of temporary relaying with that member.',
    zeroTitle: 'Zero configuration',
    zeroBody: 'On first start it detects the public IPs, creates a self-signed certificate and encodes the address and certificate fingerprint into the relay code, so a PC only has to paste it.',
    lab: {
      title: 'Several relays, automatic failover',
      body: 'With several relays configured, each PC stays connected to all of them and lists every address in its connection codes; relays stay idle and use no bandwidth while no session is active. If the primary relay breaks or loses 20% of packets, traffic moves to a backup in about 2.5–3 s and returns after the primary has been stable for 30 s. If the UDP fast path gets no reply for 2.5 s, traffic switches to TCP.',
      sidebar: 'Private Relays',
      states: { primary: 'Connected (Primary)', temp: 'Failover active (Primary unavailable)', fail: 'Connection failed', idle: 'Standby · Takes over if primary is unavailable' },
      loss: 'relay-a packet loss',
      unplug: 'Unplug relay-a', plug: 'Plug relay-a back in',
      blockUdp: 'Block UDP', unblockUdp: 'Unblock UDP',
      punch: 'Hole punch succeeds (add a direct path)', unpunch: 'Remove the direct path',
      chipRelay: 'Private Relay · {ms} ms', chipDirect: 'Direct · {ms} ms',
      table: { path: 'Path', rtt: 'RTT', loss: 'Loss (4 s)', score: 'Score = RTT × (1 + 10 × loss)', carrying: 'Carrying data', transport: 'Transport' },
      stall: 'picture stalls',
      events: {
        lossFail: 't+{t} s  relay-a loss over the last 4 s ≥ 20%: primary failed, data moves to {to}',
        stale: 't+{t} s  {path}: nothing received for 1.5 s, data moves to {to}',
        back: 't+{t} s  relay-a has not failed for 30 s: the primary takes the data back',
        udpDead: 't+{t} s  no UDP reply for 2.5 s, {path} moves to TCP',
        udpBack: 't+{t} s  UDP is back, {path} returns to UDP',
        direct: 't+{t} s  direct path open; direct wins when scores are close, data moves to it',
        unplug: 't+{t} s  relay-a unplugged',
        plug: 't+{t} s  relay-a plugged back in',
      },
      caption: 'The picture stalls briefly during a switch; the session does not reconnect. Switch times in the chart are computed from the source constants by a TypeScript port of select.rs and can differ slightly from the README’s rounded figures.',
      retryNote: 'While relay-a carries no data it only gets a probe every 500 ms, fewer than 20 packets in 4 s, so its loss counts as 0. If the loss never goes away, it takes the data back every 30 s and fails again. That is what the source does.',
      reset: 'Reset',
    },
    homeTitle: 'At home',
    homeBody: 'It also runs on a Raspberry Pi, a Linux board or a small home server. With a public IPv4 address at home it serves every network. With IPv6 only, it can relay only for outside devices that also have IPv6: mobile 4G/5G almost always does, campus networks mostly do, and corporate networks mostly don’t.',
    homeGuide: 'Home relay guide',
    sourceBuild: 'It also builds from source and runs under systemd: `cargo build --release -p rc-relay`, with the unit in `deploy/rc-relay.service`.',
    docs: 'Relay docs',
  },
} as const;

export const compose = `services:
  rc-relay:
    image: ghcr.io/peteroooooooo/rc-relay:latest
    container_name: rc-relay
    restart: unless-stopped
    network_mode: host
    volumes:
      - rc-relay:/var/lib/rc-relay

volumes:
  rc-relay:
`;

export const composeDynamic = `    environment:
      RC_RELAY_PUBLIC: "relay.example.com"
`;
```

**TUI replica.** A DOM text grid in Cascadia Mono (box drawing from the `symbols2` subset), laid
out after `relay-tui.png`, 84 columns, `--term-bg` ground: header
`rc-relay  Self-hosted Relay · Demo      ● Running · 203.0.113.7:7843 · [2001:db8::7]:7843 · up 3d`;
left panel `Codes`: `Code 1  2 PCs` (selected), `Parents  1 PC`, `Code 3  0 PCs`; right panel
`Devices · Code 1`: `● DESKTOP  8a88e3dd74  Online`, `└ ● Friend Laptop  Trusted  ca93ac1705  Online`,
`└ ○ Study PC  My PC  6e7a1cdd29  2h ago`, `○ laptop  8139770ea8  3d ago`; footer
`Relay Code · Code 1` / `rcr1mHPqGH4raM4pBX…QLspESgGQ6   Press c to copy / expand (shared by group)`;
key bar `↑↓ Nav  Tab Panel  n New  c Copy  r Rename  d Delete  q Quit`. Colours as the screenshot:
`--sky` borders for the focused panel, green `Online`, `Trusted` in `--accent`, `My PC` in
`--link`. Keyboard (when focused; `tabindex="0"`, `role="application"` is not used, the grid is a
`role="group"` with instructions): ↑↓ move selection, Tab switches panel, `n` adds `Code 4  0 PCs`,
`c` shows `tuiCopied` (no clipboard write), `r` opens an inline rename field on the selected code,
`d` on a guest (Friend Laptop or Study PC) removes the row and shows `tuiKicked`, `d` on a code
deletes it, `u` undoes the last delete, `q` blurs the grid. Keys bar items are buttons for touch.
English only (the real TUI is English). `Tag` with `tuiNote`.

**Failover Lab.**
- Scenario: two strict campus networks; paths `relayA` (primary, 38 ms, UDP), `relayB` (52 ms,
  UDP), `public` (160 ms, dotted, never carries while another is open); `punch` (22 ms) added by
  the toggle. Data starts on relay-a.
- Controls: loss slider 0–50% step 5 (`input type=range`, labelled `loss`), `unplug` toggle,
  `blockUdp` toggle, `punch` toggle, `×1 / ×10`, pause, `reset`.
- Sidebar replica (app style, `Tag` illustration): `sidebar` title; rows relay-a and relay-b with
  dot and state from `states`: carrying primary → `primary`; backup carrying while primary failed
  → `temp`; unplugged → `fail`; standby → `idle`.
- Strip chart (Canvas 2D, 60 s window desktop / 30 s mobile, log-scale y 10–1000 ms): one line
  per path in its path colour (relay-a solid amber, relay-b dashed amber, direct green, public
  dotted dim); the carrying path's line 2 px, others 1 px at 50%; a background band in the
  carrying path's colour at 10% alpha; a red hatched band labelled `stall` while the carrying path
  is stale and before the switch; vertical dotted event markers with mono labels. Redraw at 30 fps
  while running and visible; preallocated `Float32Array` ring buffers, no per-frame allocation.
- Score table (HTML `<table>`): path, RTT, 4 s loss, score, carrying (✓), transport (UDP / TCP),
  updated at 4 Hz.
- Event log: mono, `aria-live="polite"` (throttled), last 6 entries, times from the engine
  (`t+2.7 s …`).
- `retryNote` appears under the chart the first time the primary takes data back while its loss is
  still above 20%.

**Client script (`relay.ts`).** TUI state machine; one `PathSim` (shared engine, its own instance)
stepped in a `rafLoop`; chart; table; log; copy buttons via the global `data-copy`.

**Reduced motion / no JS.** The chart redraws in discrete 500 ms steps without scrolling
animation; all controls work. No JS: the TUI replica renders static (selected Code 1), the lab
shows a pre-rendered SVG of the chart for "30% loss on relay-a" with markers at the engine-computed
times (generated at build from the same engine) and its event log.

**Acceptance criteria.** Ports always appear as the three of R7 (never `7842/UDP` alone); compose
block is verbatim facts §3.5 with a working copy button; TUI replica matches the screenshot's
layout and responds to `d` on Friend Laptop; dragging relay-a to 30% moves data to relay-b at a
time between 2.7 and 3.7 s shown in the log, with a visible stall band; unplugging switches
within 2.5 s; `×10` shows its badge; no text says the picture "never stops" during failover.

**Budget.** `relay.ts` ≤ 9 KB gz (pathsim shared).

### 3.9 `fleet`: deploy to a room of PCs (band section)

**Purpose.** For whoever sets up many PCs: batch config with `set`, the background service, and
quiet signed updates.

**Layout, desktop.** `SectionHead`. Row A: `.bat` builder form (cols 1–5) | generated file
`CodeBlock` with copy and download, plus the `%~dp0` and rule notes (cols 6–12). Row B: the fleet
grid panel (4 × 3 tiles, cols 1–7) | `set` table (cols 8–12). Row C: background service card
(cols 1–6) | updates card with the four-step chain (cols 7–12).

**Layout, mobile.** Form, file, notes, grid (3 × 4 small tiles), table (scrolls horizontally inside
its wrapper), cards.

**Copy (`src/sections/fleet/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '批量部署',
    title: '一个 .bat，部署一屋子电脑',
    lead: '`remote-control set` 改的就是设置页里的各项，适合写进 .bat 或交给批量下发工具。所有电脑用同一个中转码即可，中转面板里每台单独列出；电脑名不好认时加 `name 财务-01`。',
    builder: {
      title: '生成 部署.bat',
      fileName: '部署.bat',
      relay: '中转码',
      relayValue: 'rcr1…',
      relayNote: '中转码里有分组密钥。下载后在本地文件里把 rcr1… 换成你的中转码，不要粘贴到网页里。',
      keys: { public: '公网辅助连接', lan: '局域网发现', boot: '开机自启（需后台服务）', lock: '允许锁屏控制（需后台服务）', awake: '接通电源时阻止睡眠（需后台服务）', 'host-only': '只被控' },
      states: ['不改', 'on', 'off'],
      language: '语言',
      languageStates: ['不改', 'auto', 'zh', 'en'],
      name: '设备名称',
      namePlaceholder: 'Finance-01',
      nameNote: '生成器只接受英文字母、数字、点、下划线和连字符，免得 .bat 的编码出问题。留空表示不改，写 "" 表示用计算机名。同一个名称会写到每台电脑上；要逐台命名，就在各台电脑上单独运行 `remote-control set name 财务-01`。',
      nameInvalid: '只能用英文字母、数字、点、下划线和连字符。',
      service: '安装后台服务（锁屏、登录界面和 UAC 弹窗时也能连）',
      copy: '复制',
      download: '下载 部署.bat',
      dp0: '`%~dp0` 是 .bat 所在的文件夹，解压到哪里都能找到 exe。安装后台服务的那一行需要右键「以管理员身份运行」，并且要用这台电脑平时登录的账号。不需要后台服务就去掉这一行，直接双击即可。',
      pack: '打包：把 .bat 放在 remote-control.exe 旁边，压缩成 zip，每台电脑解压后双击。',
      rule: '只改写出的项，其余不变；软件开着时立即生效。任何一项写错，所有项都不改，并返回非 0 退出码。',
      hostOnly: '「只被控」会隐藏粘贴连接码、控制、终端和 AI 集成；它只能用命令开关。',
      empty: '至少选一项设置，或勾选安装后台服务。',
    },
    fleet: {
      title: '同一个 .bat，12 台电脑',
      run: '模拟运行',
      reset: '重置',
      pc: '财务-{n}',
      joined: '已加入中转',
      pending: '等待运行',
      typoCmd: String.raw`"%~dp0remote-control.exe" set relay rcr1… public of host-only on`,
      typoErr: 'Error: `public` is on or off, not `of`',
      typoExit: 'exit 1',
      typoNote: '这台的 .bat 把 off 写成了 of：所有项都没改，命令返回非 0（这里是 1）。',
      note: '示意：12 台电脑运行同一个 .bat，其中一台的文件有错字。',
    },
    setTitle: '`set` 能改的 9 项',
    setHead: ['设置', '值', '对应界面里的'],
    setRows: [
      ['relay', '中转码 rcr1…', '自建中转'],
      ['public', 'on / off', '公网辅助连接'],
      ['lan', 'on / off', '局域网发现'],
      ['name', '名称，写 "" 表示用计算机名', '设备名称'],
      ['language', 'auto / zh / en', '语言'],
      ['boot', 'on / off', '开机自启（需后台服务）'],
      ['lock', 'on / off', '允许锁屏控制（需后台服务）'],
      ['awake', 'on / off', '接通电源时阻止睡眠（需后台服务）'],
      ['host-only', 'on / off', '只被控（界面里没有，只能用命令改）'],
    ],
    setExamples: 'remote-control set relay rcr1… public off host-only on   # 加入自建中转、关闭公网辅助、只被控\nremote-control set relay rcr1A… relay rcr1B…             # 多个中转\nremote-control install-service                           # 安装后台服务（需管理员）',
    serviceTitle: '后台服务',
    serviceBody: '在「设置 → 后台服务 → 安装」启用（需管理员）。开机自启，关掉窗口后仍在线；锁屏、登录界面和 UAC 弹窗下也能控制（锁屏只对「我的设备」）。接通电源时阻止睡眠，屏幕照常变暗，主控连上时点亮屏幕，不改系统电源设置。服务直接运行当前的 exe，配置和密钥在 `%APPDATA%\\remote-control`；托盘右键「退出」会停止服务并下线。',
    hostCmd: '不想开窗口时，`remote-control host` 只在后台保持在线、等待被连。',
    updatesTitle: '更新：手动、签名、校验',
    updatesBody: '平时不弹提示。在「设置 → 检查更新」或命令行 `remote-control update` 手动更新（`--check` 只检查，`-y` 免确认）。Android 在齿轮菜单里「检查更新」；iOS 侧载版不能自己安装新 IPA，检查更新会在 Safari 打开 Release 页。',
    chain: [
      { title: 'latest.json', body: 'Ed25519 签名，签名覆盖版本号和 SHA-256' },
      { title: 'CNB 与 GitHub', body: '同时请求两份清单，先返回的有效清单胜出' },
      { title: '只接受 HTTPS', body: '下载地址必须是 HTTPS' },
      { title: 'SHA-256', body: '下载后校验，不一致就不安装' },
    ],
  },
  en: {
    label: 'Fleet deploy',
    title: 'One .bat for a room full of PCs',
    lead: '`remote-control set` changes the options on the Settings page, so it fits in a .bat file or a deployment tool. Every PC can use the same relay code, and the relay lists each one separately; add `name Finance-01` when computer names are hard to tell apart.',
    builder: {
      title: 'Build deploy.bat',
      fileName: 'deploy.bat',
      relay: 'Relay code',
      relayValue: 'rcr1…',
      relayNote: 'A relay code contains a group key. After downloading, replace rcr1… with your relay code in the local file; don’t paste it into a web page.',
      keys: { public: 'Public Relay Assist', lan: 'LAN Discovery', boot: 'Start with Windows (background service)', lock: 'Allow Lock Screen Control (background service)', awake: 'Keep Awake on AC Power (background service)', 'host-only': 'Host Only' },
      states: ['Unchanged', 'on', 'off'],
      language: 'Language',
      languageStates: ['Unchanged', 'auto', 'zh', 'en'],
      name: 'Device name',
      namePlaceholder: 'Finance-01',
      nameNote: 'The builder accepts only letters, digits, dots, underscores and hyphens, to keep the .bat encoding simple. Leave it empty to keep the name, or write "" for the computer name. The same name goes to every PC; to name PCs one by one, run `remote-control set name Finance-01` on each.',
      nameInvalid: 'Use only letters, digits, dots, underscores and hyphens.',
      service: 'Install the background service (reachable on the lock and sign-in screens and UAC prompts)',
      copy: 'Copy',
      download: 'Download deploy.bat',
      dp0: '`%~dp0` is the folder the .bat is in, so it finds the exe wherever the zip is extracted. The line that installs the background service needs Run as administrator, from the account that normally uses the PC. Without the service, remove that line and just double-click.',
      pack: 'Packaging: put the .bat next to remote-control.exe, zip them, and have each PC extract and double-click it.',
      rule: 'Only the settings you list change; a running lobby or service applies them at once. If any value is wrong, nothing changes and the command exits non-zero.',
      hostOnly: 'Host Only hides pasting codes, Control, Terminal and AI Integration; it can only be switched from the command line.',
      empty: 'Pick at least one setting, or tick the background service.',
    },
    fleet: {
      title: 'One .bat, 12 PCs',
      run: 'Simulate a run',
      reset: 'Reset',
      pc: 'Finance-{n}',
      joined: 'joined the relay',
      pending: 'waiting',
      typoCmd: String.raw`"%~dp0remote-control.exe" set relay rcr1… public of host-only on`,
      typoErr: 'Error: `public` is on or off, not `of`',
      typoExit: 'exit 1',
      typoNote: 'This PC’s .bat says of instead of off: nothing changed, and the command exited non-zero (1 here).',
      note: 'Illustration: 12 PCs run the same .bat, and one copy has a typo.',
    },
    setTitle: 'The 9 settings `set` can change',
    setHead: ['Setting', 'Value', 'In the window'],
    setRows: [
      ['relay', 'relay code rcr1…', 'Private Relays'],
      ['public', 'on / off', 'Public Relay Assist'],
      ['lan', 'on / off', 'LAN Discovery'],
      ['name', 'a name; "" for the computer name', 'Device Name'],
      ['language', 'auto / zh / en', 'Language'],
      ['boot', 'on / off', 'Start with Windows (background service)'],
      ['lock', 'on / off', 'Allow Lock Screen Control (background service)'],
      ['awake', 'on / off', 'Keep Awake on AC Power (background service)'],
      ['host-only', 'on / off', 'Host Only (not in the window; command line only)'],
    ],
    setExamples: 'remote-control set relay rcr1… public off host-only on   # Join a private relay, turn off public assist, host only\nremote-control set relay rcr1A… relay rcr1B…             # Multiple relays\nremote-control install-service                           # Install the background service (admin)',
    serviceTitle: 'Background service',
    serviceBody: 'Turn it on under Settings → Background Service → Install (admin). It starts with Windows and stays online after the window closes, and you can control the lock screen, the sign-in screen and UAC prompts (the lock screen for My Devices only). On AC power it keeps the PC from sleeping (the screen still dims) and wakes the screen when a viewer connects, without changing power settings. The service runs the current exe; settings and keys live in `%APPDATA%\\remote-control`; Exit in the tray menu stops it and goes offline.',
    hostCmd: 'To stay online without the window, `remote-control host` waits in the background to be connected to.',
    updatesTitle: 'Updates: manual, signed, checked',
    updatesBody: 'No popups. Update by hand under Settings → Check for updates or with `remote-control update` (`--check` only checks, `-y` skips the prompt). On Android, use Check for updates in the gear menu; a sideloaded iOS build can’t install a new IPA itself, so its check opens the Release page in Safari.',
    chain: [
      { title: 'latest.json', body: 'Ed25519 signature over the version and SHA-256' },
      { title: 'CNB and GitHub', body: 'Both manifests are requested at once; the first valid one wins' },
      { title: 'HTTPS only', body: 'Download URLs must be HTTPS' },
      { title: 'SHA-256', body: 'Checked after download; a mismatch is not installed' },
    ],
  },
} as const;

export const appStrings = [
  { shown: 'Error: `public` is on or off, not `of`', source: '`{key}` is on or off, not `{value}`', file: 'apps/remote-control/src/cli.rs' },
] as const;
```

**Builder.** One native control per `set` key: a fixed, read-only relay field showing `rcr1…`
with an include checkbox (default on); radio groups `states` for public, lan, boot, lock, awake,
host-only (defaults: public off, host-only on, others Unchanged, which reproduces the README
example); language select (default Unchanged); name input with pattern `^[A-Za-z0-9._-]{0,32}$`
or the literal `""` (invalid → `nameInvalid`, file not updated); service checkbox (default on).
Output, CRLF line endings, exactly the facts §3.6 syntax:

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on
"%~dp0remote-control.exe" install-service
pause
```

Pairs appear in the order relay, public, lan, name, language, boot, lock, awake, host-only; the
`set` line is omitted when no key is chosen, the service line when unticked; with neither, show
`empty` and disable copy/download. The changed token flashes `--accent-bg` for 120 ms. Download
is a client-side `Blob` (`text/plain`, file name `fileName`). When host-only is on, show
`hostOnly` under the file.

**Fleet grid.** 12 tiles (`pc` with `n` = `01`…`12`), each a small monitor glyph and a state line.
`run` lights the tiles in order (120 ms stagger, green dot, `joined`); tile 07 instead gets a red
border, shows `typoCmd` (mono, truncated with a tooltip), `typoErr` in `--out-stderr` and a red
`typoExit` chip, and keeps `pending` styling; `typoNote` appears under the grid. `note` and
`Tag kind="illustration"` on the panel. Reduced motion: all tiles switch at once.

**Client script (`fleet.ts`).** Builder state → text; Blob download; grid run. No loops.

**Acceptance criteria.** With defaults the file equals the facts §3.6 block; the relay field can't
be edited; the typo tile shows the exact cli.rs error string and `exit 1`; the `set` table has
the 9 rows; the updates chain shows four steps; no mention of automatic updates.

**Budget.** `fleet.ts` ≤ 4 KB gz.

### 3.10 `compare`: the README table

**Purpose.** Honest positioning in the README's own words.

**Layout, desktop.** `SectionHead` (no lead). A real `<table>` in `.container`: first column
(row labels) 20%, three product columns. The Remote Control column has a 2px `--sky` top border,
`--card` ground and `--shadow-top`; the other columns sit on `--layer`. Row hover/focus-within dims
other rows to 60% (`--dur-hover`). Caption below.

**Layout, mobile.** One card per row label (5 cards): the Remote Control answer first, highlighted
with the sky top border, then RustDesk, then ToDesk / 向日葵 (Sunlogin in en). No horizontal
scroll.

**Copy (`src/sections/compare/copy.ts`).** Text is verbatim from facts §3.2; only `ios` and
`caption` are added.

```ts
export const copy = {
  zh: {
    label: '对比',
    title: '和同类工具对比',
    head: ['', 'Remote Control', 'RustDesk', 'ToDesk / 向日葵'],
    rows: [
      ['AI Agent / CLI', '原生内置 `devices` / `shell` / `exec` / `cp` 与 Skill', '无内置远程终端 / AI Skill', '无内置远程终端 / AI Skill'],
      ['账号', '不需要，本地密钥 + 连接码', '不需要，ID + 密码', '主控 / 无人值守需注册登录'],
      ['形态', '单 `.exe` 免装即用（可选装后台服务）', '安装包 / 便携版（可选装后台服务）', '安装包 / 绿色版'],
      ['连接与中转', '优先直连，公共节点仅协助打洞不转画面；打不通时走自建中转', '优先直连，打不通时走免费公共中转或自建 `hbbs`+`hbbr`', '厂商服务器调度与中转，免费版有限制'],
      ['平台', 'Windows 10/11 被控与主控；Android 10+ 主控', '全平台（桌面 + 移动）', '全平台（桌面 + 移动）'],
    ],
    ios: 'iOS / iPadOS 16+ 主控（预发布）',
    caption: '表格摘自项目 README；「平台」一行里的 iOS 为本站补充。',
  },
  en: {
    label: 'Comparison',
    title: 'Compared with similar tools',
    head: ['', 'Remote Control', 'RustDesk', 'ToDesk / Sunlogin'],
    rows: [
      ['AI Agent / CLI', 'Native `devices` / `shell` / `exec` / `cp` and Skill', 'No built-in remote shell / AI Skill', 'No built-in remote shell / AI Skill'],
      ['Account', 'None; local keys + connection codes', 'None; ID + password', 'Account required for controller / unattended access'],
      ['Distribution', 'Single portable `.exe` (optional background service)', 'Installer / portable (optional background service)', 'Installer / portable'],
      ['Connection & Relay', 'Direct P2P first; public nodes never relay video; self-host relay if P2P fails', 'Direct P2P first; falls back to free public relays or self-hosted `hbbs+hbbr`', 'Vendor-routed relays; free tier has limits'],
      ['Platform', 'Windows 10/11 (host and controller); Android 10+ (controller)', 'Cross-platform (desktop + mobile)', 'Cross-platform (desktop + mobile)'],
    ],
    ios: 'iOS / iPadOS 16+ controller (prerelease)',
    caption: 'Adapted from the project README; the iOS line in the Platform row was added by this site.',
  },
} as const;
```

The `ios` line renders as a second line inside the Remote Control Platform cell with a
`Tag kind="prerelease"`.

**Acceptance criteria.** Text identical to the README table; no ticks, crosses, scores or extra
rows; caption visible. **Budget.** 0 KB JS.

### 3.11 `download`: every platform and mirror (band section)

**Purpose.** Every download, verifiable, with the visitor's platform first.

**Layout, desktop.** `SectionHead`. A 3-column grid of cards: Windows, Android, iOS. A second row:
relay card (cols 1–8) and demo card (cols 9–12). Links row at the bottom. The card matching
`html[data-os]` gets a 1px `--sky` border, `--glow-remote` at 40% and the `detected` label, and
moves first (CSS `order: -1`). The iOS card has `id="download-ios"`.

**Layout, mobile.** Single column, detected card first. The iOS steps are always visible (an
ordered list, not a `<details>`), so the iOS CTA lands on them.

**Data.** All values from `release` (build time, refreshed by `release-client.ts` through
`data-rc-*` attributes). Size via `formatSize`, date via `formatDate`, hash via `shortHash` with the
full value in `data-copy`. CNB buttons only on Windows and Android (no IPA on CNB).

**Copy (`src/sections/download/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '下载',
    title: '所有平台与镜像',
    lead: '版本、大小和校验值在构建时从 GitHub Releases 读取。国内访问 GitHub 慢时，Windows 和 Android 版可以从 CNB 镜像下载。',
    detected: '适合这台设备',
    meta: 'v{version} · {date} · {size}',
    metaIos: 'ios-v{version} · {date} · {size}',
    sha: 'SHA-256',
    copyHash: '复制完整校验值',
    windows: {
      title: 'Windows', role: '被控端 + 主控端', file: 'remote-control.exe',
      req: ['Windows 10 / 11', '单个 exe，免安装，不会加入 PATH', '优先用显卡硬件编码；打不开时换另一块显卡，再退到 Windows 自带的 H.264 软件编码'],
      github: '从 GitHub 下载', cnb: '国内镜像（CNB）',
      verify: String.raw`Get-FileHash .\remote-control.exe -Algorithm SHA256`,
    },
    android: {
      title: 'Android', role: '主控端', file: 'remote-control.apk',
      req: ['Android 10 及以上', '仅 arm64-v8a', 'App 界面为中文'],
      github: '从 GitHub 下载', cnb: '国内镜像（CNB）', guide: '使用指南',
      verify: String.raw`Get-FileHash .\remote-control.apk -Algorithm SHA256`,
    },
    ios: {
      title: 'iOS / iPadOS', role: '主控端 · 预发布', file: 'remote-control.ipa',
      req: ['iOS / iPadOS 16.0 及以上', 'iPhone 与 iPad', '未签名 IPA，需侧载'],
      stepsTitle: '安装步骤',
      steps: [
        '下载 IPA。',
        '在 Windows 或 macOS 上用 Sideloadly 或 AltStore，以免费 Apple ID 签名，并通过 USB 安装到设备。',
        '在设备上开启开发者模式，并信任开发者证书。',
        '免费 Apple ID 的签名 7 天有效，到期后重新签名；付费开发者账号没有 7 天限制。',
      ],
      note: '不在 App Store 或 TestFlight 上架，IPA 只在 GitHub 提供。App 里的「检查更新」会在 Safari 打开 Release 页。',
      github: '下载 IPA（GitHub）', release: 'Release 页',
      verify: String.raw`Get-FileHash .\remote-control.ipa -Algorithm SHA256`,
    },
    relay: {
      title: '自建中转', role: 'Linux 服务器 · Docker', image: 'ghcr.io/peteroooooooo/rc-relay:latest',
      req: ['linux/amd64 · linux/arm64', '放行 7843/TCP、7843/UDP 和 7842/UDP'],
      steps: '部署步骤', docs: '中转文档', home: '家用中转指南', copyImage: '复制镜像名',
    },
    demo: { title: '先试一下', button: '在线试一试' },
    links: { all: '所有版本（GitHub Releases）', cnb: 'CNB 镜像发布页', source: '源代码（AGPL-3.0）', ios: 'ios-v{version} 发布页' },
    stale: '本页的版本信息已更新为 GitHub 上的最新版本。',
  },
  en: {
    label: 'Download',
    title: 'Every platform and mirror',
    lead: 'Versions, sizes and checksums are read from GitHub Releases at build time. Where GitHub is slow, the Windows and Android builds are also on the CNB mirror.',
    detected: 'For this device',
    meta: 'v{version} · {date} · {size}',
    metaIos: 'ios-v{version} · {date} · {size}',
    sha: 'SHA-256',
    copyHash: 'Copy the full checksum',
    windows: {
      title: 'Windows', role: 'Host + controller', file: 'remote-control.exe',
      req: ['Windows 10 / 11', 'One portable exe, no installer, not added to PATH', 'Hardware encoding first; falls back to another GPU, then to Windows’ H.264 software encoder'],
      github: 'Download from GitHub', cnb: 'CNB mirror (China)',
      verify: String.raw`Get-FileHash .\remote-control.exe -Algorithm SHA256`,
    },
    android: {
      title: 'Android', role: 'Controller', file: 'remote-control.apk',
      req: ['Android 10 or later', 'arm64-v8a only', 'App UI in Chinese'],
      github: 'Download from GitHub', cnb: 'CNB mirror (China)', guide: 'Guide',
      verify: String.raw`Get-FileHash .\remote-control.apk -Algorithm SHA256`,
    },
    ios: {
      title: 'iOS / iPadOS', role: 'Controller · prerelease', file: 'remote-control.ipa',
      req: ['iOS / iPadOS 16.0 or later', 'iPhone and iPad', 'Unsigned IPA, sideload required'],
      stepsTitle: 'Install steps',
      steps: [
        'Download the IPA.',
        'On Windows or macOS, sign it with a free Apple ID in Sideloadly or AltStore and install it on the device over USB.',
        'On the device, turn on Developer Mode and trust the developer certificate.',
        'A free Apple ID signature lasts 7 days; re-sign it when it expires. A paid developer account removes the 7-day limit.',
      ],
      note: 'Not on the App Store or TestFlight; the IPA is on GitHub only. Check for updates in the app opens the Release page in Safari.',
      github: 'Download IPA (GitHub)', release: 'Release page',
      verify: String.raw`Get-FileHash .\remote-control.ipa -Algorithm SHA256`,
    },
    relay: {
      title: 'Private relay', role: 'Linux server · Docker', image: 'ghcr.io/peteroooooooo/rc-relay:latest',
      req: ['linux/amd64 · linux/arm64', 'Open 7843/TCP, 7843/UDP and 7842/UDP'],
      steps: 'Setup steps', docs: 'Relay docs', home: 'Home relay guide', copyImage: 'Copy the image name',
    },
    demo: { title: 'Try it first', button: 'Try the online demo' },
    links: { all: 'All releases (GitHub Releases)', cnb: 'CNB mirror releases', source: 'Source code (AGPL-3.0)', ios: 'ios-v{version} release page' },
    stale: 'The version details on this page were updated to the latest release on GitHub.',
  },
} as const;
```

Demo card body = `shared.demoCaveat`. Relay `steps` → `#relay`; docs and home guide per 2.5 href
tokens; Android `guide` → `ANDROID_GUIDE`; iOS release link →
`${REPO_URL}/releases/tag/${release.ios.tag}`.

**Client script.** None of its own; `release-client.ts` refreshes values, and the global copy
handler copies hashes and the image name. If the runtime refresh finds a newer version than the
build, `release-client.ts` shows `stale` once in `.small`.

**Acceptance criteria.** Three platform cards show file name, version, date, size in decimal MB
(23.2 / 7.4 / 5.6 with the v0.5.7 snapshot), a truncated SHA-256 (`360e9dee…414cdcd`) with a working copy button, and the
verify command; the iOS card shows the four steps and no App Store or TestFlight badge; the IPA
link is pinned to `ios-v0.4.2`; the detected card is first; the relay card lists the three ports.
**Budget.** 0 KB section JS.

### 3.12 `faq`

**Layout.** `SectionHead`. Desktop: questions as native `<details>` in cols 1–8 (each with
`id="faq-{id}"`, deep-linkable; opening via hash on load), the "still stuck" card in cols 9–12,
sticky. Mobile: one column, card last. `<details>` height animates with
`interpolate-size: allow-keywords` where supported (240 ms), instant elsewhere.

**Copy (`src/sections/faq/copy.ts`).**

```ts
export const copy = {
  zh: {
    label: '常见问题',
    title: '下载前常问的问题',
    items: [
      { id: 'macos', q: '支持 macOS 或 Linux 吗？', a: '不支持做被控端或主控端。电脑端只有 Windows 10/11 版本，Linux 只用来运行自建中转。手机和平板可以用 Android 或 iOS 应用做主控。' },
      { id: 'phone', q: '手机能控制电脑吗？手机能被控制吗？', a: 'Android 和 iOS 应用可以控制 Windows 电脑。手机和平板本身不能被控。' },
      { id: 'public', q: '公共节点会看到我的画面吗？', a: '看不到。iroh 公共节点只交换地址、协助打洞，画面和键鼠不经过它们。这项可以在「设置 → 网络与发现 → 公网辅助连接」关闭。' },
      { id: 'relay', q: '什么时候需要自建中转？', a: '两端都在严格的公司或校园网（对称 NAT），或者防火墙屏蔽了所有 UDP 时。先在两端运行 `remote-control doctor` 看看情况。' },
      { id: 'ports', q: '中转服务器要开哪些端口？', a: '7843/TCP、7843/UDP 和 7842/UDP。' },
      { id: 'code', q: '连接码会过期吗？', a: '会。连接码 1 小时内有效，只能用一次。本机的设备 ID 用 `remote-control id` 查看。' },
      { id: 'appstore', q: 'iOS 版在 App Store 上吗？', a: '不在，也不在 TestFlight。iOS 版是未签名的预发布 IPA，需要用 Apple ID 签名后侧载；免费账号的签名 7 天有效。' },
      { id: 'audio', q: '手机上有声音吗？', a: 'Android 应用能播放电脑的声音，可以分别调传回音量和对方扬声器音量。iOS 预发布版还没有声音。' },
      { id: 'gpu', q: '被控电脑需要独立显卡吗？', a: '不需要。被控端优先用显卡的硬件编码器：NVIDIA NVENC、Intel Quick Sync（核显也有）或 AMD AMF。所在显卡的编码器打不开时，换这台电脑上另一块显卡的编码器，再不行就用 Windows 自带的 H.264 软件编码器。文字清晰（4:4:4）需要硬件 HEVC 编码。' },
      { id: 'update', q: '会自动更新吗？', a: '不会。在「设置 → 检查更新」或运行 `remote-control update` 手动更新。更新清单有 Ed25519 签名，下载后校验 SHA-256。' },
      { id: 'path', q: '命令行里为什么找不到 remote-control？', a: 'exe 不会加入 PATH。写完整路径，或在 exe 所在目录用 `.\\remote-control.exe`。' },
      { id: 'games', q: '适合用来玩游戏吗？', a: '它没有手柄透传，HDR 画面会先转成 SDR 再编码。' },
      { id: 'lock', q: '电脑锁屏时能连吗？', a: '能，需要被控端装后台服务，并且只对「我的设备」开放。' },
      { id: 'agents', q: 'AI Skill 支持哪些 Agent？', a: 'Claude Code 和 Codex。它们操作的是运行 Remote Control 的 Windows 电脑。' },
      { id: 'license', q: '用什么许可证？', a: 'AGPL-3.0。' },
    ],
    stuck: {
      title: '还没解决',
      body: '运行 `remote-control doctor`，复制脱敏后的报告，到 GitHub Issues 提问，或者去 LINUX DO 社区交流。',
      issues: 'GitHub Issues',
      community: 'LINUX DO',
    },
  },
  en: {
    label: 'FAQ',
    title: 'Questions people ask before downloading',
    items: [
      { id: 'macos', q: 'Does it run on macOS or Linux?', a: 'Not as a host or a controller. The desktop app runs on Windows 10/11 only, and Linux runs only the private relay. Phones and tablets can be controllers with the Android or iOS app.' },
      { id: 'phone', q: 'Can a phone control a PC, or be controlled?', a: 'The Android and iOS apps control Windows PCs. Phones and tablets themselves can’t be controlled.' },
      { id: 'public', q: 'Do public nodes see my screen?', a: 'No. Public iroh nodes only exchange addresses to help hole-punching; video and input never pass through them. You can turn this off under Settings → Network & Discovery → Public Relay Assist.' },
      { id: 'relay', q: 'When do I need a private relay?', a: 'When both ends are on strict corporate or campus networks (symmetric NAT), or a firewall blocks all UDP. Run `remote-control doctor` on both ends first.' },
      { id: 'ports', q: 'Which ports does the relay server need?', a: '7843/TCP, 7843/UDP and 7842/UDP.' },
      { id: 'code', q: 'Do connection codes expire?', a: 'Yes. A connection code works once within 1 hour. `remote-control id` shows this PC’s device ID.' },
      { id: 'appstore', q: 'Is the iOS app on the App Store?', a: 'No, and not on TestFlight either. The iOS app is an unsigned prerelease IPA that you sign with an Apple ID and sideload; a free account’s signature lasts 7 days.' },
      { id: 'audio', q: 'Is there audio on phones?', a: 'On Android, yes: the app plays the PC’s sound, with separate sliders for its own volume and the host speakers. The iOS prerelease has no audio yet.' },
      { id: 'gpu', q: 'Does the host need a discrete GPU?', a: 'No. The host prefers the GPU’s hardware encoder: NVIDIA NVENC, Intel Quick Sync (integrated graphics have it) or AMD AMF. If that encoder can’t be opened, it uses another GPU’s encoder in the same PC, then Windows’ built-in H.264 software encoder. Sharp text (4:4:4) needs hardware HEVC.' },
      { id: 'update', q: 'Does it update automatically?', a: 'No. Update by hand under Settings → Check for updates or with `remote-control update`. The manifest is Ed25519-signed, and the download is SHA-256-checked.' },
      { id: 'path', q: 'Why can’t my shell find remote-control?', a: 'The exe is not added to PATH. Use its full path, or `.\\remote-control.exe` in its folder.' },
      { id: 'games', q: 'Is it meant for gaming?', a: 'It has no gamepad passthrough, and HDR is tone-mapped to SDR before encoding.' },
      { id: 'lock', q: 'Can I connect when the PC is locked?', a: 'Yes, if the host has the background service installed, and only for My Devices.' },
      { id: 'agents', q: 'Which agents does the Skill support?', a: 'Claude Code and Codex. They work on Windows PCs running Remote Control.' },
      { id: 'license', q: 'What license is it under?', a: 'AGPL-3.0.' },
    ],
    stuck: {
      title: 'Still stuck',
      body: 'Run `remote-control doctor`, copy the sanitized report, and open a GitHub issue, or ask in the LINUX DO community.',
      issues: 'GitHub Issues',
      community: 'LINUX DO',
    },
  },
} as const;
```

**JSON-LD.** `Faq.astro` emits one `<script type="application/ld+json">` `FAQPage` per language
from `items` (answers as plain text: strip backticks).

**Acceptance criteria.** 15 items, all closed by default except the one named in the URL hash;
the "still stuck" card links to `${REPO_URL}/issues` and `https://linux.do`; JSON-LD validates.
**Budget.** ≤ 0.5 KB JS (hash opener), or none.

---

## 4. Shared helpers (lead, `src/lib/`)

The lead builds these before builders start, plus tokens, global CSS, components (2.8), `Base`,
`Page`, fonts config, `@noble/hashes` dependency, images copied to `src/assets/images/`
(`lobby-devices.png`, `lobby-devices-en.png`, `android-hub.jpg`, `relay-tui.png`; keep
`public/images/` as is), and the scripts in section 6. All files use erasable-only TypeScript
(no enums, namespaces or parameter properties) and relative imports with the `.ts` extension, so
`node --test` (Node 24) runs them without a build step; `tsconfig.json` adds
`"allowImportingTsExtensions": true, "noEmit": true`.

### 4.1 `i18n.ts` (existing, extended)

```ts
export type Lang = 'zh' | 'en';
export const LANGS: readonly Lang[];
export const HTML_LANG: Record<Lang, string>;          // zh-CN / en
export const OG_LOCALE: Record<Lang, string>;
export function pick<T>(copy: { zh: T; en: T }, lang: Lang): T;
export function withBase(path?: string): string;
export function homePath(lang: Lang): string;
export function demoPath(lang: Lang): string;          // local /demo/?lang=
export function otherLang(lang: Lang): Lang;
export function fill(template: string, vars: Record<string, string | number>): string; // '{x}' → value
export function rich(text: string): string;            // HTML-escape, then `code` → <code>; for set:html
export function plain(text: string): string;           // strip backticks (JSON-LD, aria labels)
export function fmtNumber(n: number, lang: Lang, maxFractionDigits?: number): string; // '41,667'
export function repoDoc(path: string, lang: Lang): string; // blob/main URL; inserts '.en' before '.md' for en
```

### 4.2 `release.ts` (existing, extended)

```ts
export const REPO: string; export const REPO_URL: string; export const RELEASES_URL: string;
export const CNB_RELEASES_URL: string; export const ISSUES_URL: string; export const RELAY_IMAGE: string;
export type Platform = 'windows' | 'android' | 'ios';
export interface Asset {
  platform: Platform; name: string; size: number; url: string; version: string; tag: string;
  publishedAt: string; prerelease: boolean;
  sha256: string | null;   // from the GitHub asset `digest` ("sha256:…"), cross-checked with latest.json
  cnbUrl: string | null;   // windows and android only
}
export interface Releases { windows: Asset; android: Asset; ios: Asset; stars: number | null; fetchedAt: string | null; builtAt: string }
export const FALLBACK: Releases;                       // 2026-12-01 snapshot incl. the three SHA-256 values (facts P5)
export function getReleases(): Promise<Releases>;      // build time; 6 s timeout; RC_OFFLINE=1 → FALLBACK
export function getManifest(): Promise<{ version: string; sha256: string; android?: { sha256: string; size: number } } | null>;
                                                       // latest.json from CNB and GitHub in parallel, first valid JSON wins
export function cnbUrl(tag: string, name: string): string; // https://cnb.cool/peteroooooooo/remote-control/-/releases/download/{tag}/{name}
export function formatSize(bytes: number): string;     // decimal MB, one decimal: '20.8 MB'
export function formatDate(iso: string): string;       // '2026-11-29'
export function shortHash(hex: string): string;        // '7e97c9e9…f091e0f' (first 8, last 7)
```

### 4.3 `release-client.ts` (existing, extended) and the inline OS script

```ts
export type VisitorOS = 'windows' | 'android' | 'ios' | 'other';
export function detectOS(): VisitorOS;                 // same rules as the inline head script
export function initReleaseClient(): void;             // idempotent; on idle
```

Attributes it refreshes: `data-rc-version`, `data-rc-size`, `data-rc-date`, `data-rc-href`,
`data-rc-sha` (text = `shortHash`, `data-copy` = full), `data-rc-stars`. Cache: `localStorage`
key `rc-releases-v2` for 1 h; on any error or HTTP 403 keep the build values silently. The inline
script (`src/lib/os-inline.ts`, inlined with `is:inline` from a string constant) sets
`html[data-os]`, `html.js`, `html[data-motion]`.

### 4.4 `pathsim/` (signature engine, shared by `network` and `relay`)

`constants.ts` (every value cites its source in a comment; facts N9–N16, R13):

```ts
export const LOSS_WEIGHT = 10;                  // select.rs
export const WINDOW_MS = 4000;                  // select.rs WINDOW
export const WINDOW_SAMPLE = 20;                // select.rs
export const LOSS_DECAY_HALF_LIFE_S = 15;       // select.rs LOSS_DECAY_HALF_LIFE_SECS (v0.5.7)
export const LOSS_FLOOR = 0.001;                // select.rs (v0.5.7)
export const SPARSE_MIN_SENT = 4;               // select.rs Track::record `d_sent >= 4` (v0.5.7)
export const STALE_AFTER_SESSION_MS = 1500;     // select.rs
export const SWITCH_SHARE = 0.10;               // select.rs
export const SWITCH_MIN_S = 0.005;              // select.rs SWITCH_MIN 5 ms
export const DIRECT_TO_RELAY_SHARE = 0.35;      // select.rs (v0.5.7)
export const DIRECT_TO_RELAY_MIN_S = 0.03;      // select.rs DIRECT_TO_RELAY_MIN 30 ms (v0.5.7)
export const PRIMARY_BAD_LOSS = 0.2;            // select.rs
export const PRIMARY_BACK_AFTER_MS = 30_000;    // select.rs
export const PATH_PING_INTERVAL_MS = 500;       // vendor/iroh/PATCHES.md
export const DEAD_PATH_AFTER_MS = 2000;         // PATCHES.md
export const RESELECT_INTERVAL_MS = 1000;       // PATCHES.md
export const HOLEPUNCH_RETRY_MS = 5000;         // PATCHES.md
export const UDP_READY_EVERY_MS = 1000;         // PATCHES.md
export const UDP_DEAD_AFTER_MS = 2500;          // PATCHES.md
export const UDP_REPROBE_MIN_MS = 100;          // PATCHES.md
export const UDP_REPROBE_MAX_MS = 5000;         // PATCHES.md
export const PAUSE_LIMIT_MS = 10_000;           // host.rs
export const SIM_STEP_MS = 10;                  // site model
export const VIDEO_PPS = 600;                   // site model: packets/s on the carrying path, not a product number
```

`select.ts`: a 1:1 port of `clearly_better()`, `relay_beats_direct()` and `choose()` (facts
N11–N12, N20; code in `v0.5.7:crates/rc-proto/src/select.rs`).

```ts
export type Way = 'direct' | 'own-relay' | 'public-relay';
export interface Candidate { way: Way; score: number /* seconds */; current: boolean; stale: boolean; primary: boolean; healthy: boolean; settled: boolean }
export function candidate(way: Way, scoreSeconds: number, current: boolean): Candidate; // = Candidate::new
export function clearlyBetter(a: number, b: number): boolean;
export function relayBeatsDirect(a: number, b: number): boolean; // v0.5.7
export function choose(c: readonly Candidate[]): number | null;
```

`engine.ts`: deterministic fixed-step simulator (seeded PRNG, e.g. mulberry32).

```ts
export type PathId = 'lan' | 'punch' | 'ipv6' | 'vlan' | 'relayA' | 'relayB' | 'public';
export interface PathSpec { id: PathId; way: Way; rttMs: number; tcpRttMs?: number; jitterMs?: number; loss?: number; primary?: boolean; udpFastPath?: boolean; reopensOnPunch?: boolean }
export interface Scenario { id: string; paths: PathSpec[]; udpBlocked?: boolean; failedPunch?: boolean }
export type SimEventType = 'cut' | 'restore' | 'stale' | 'closed' | 'switch' | 'punch-retry' | 'reopened'
  | 'udp-dead' | 'udp-back' | 'primary-failed' | 'primary-back' | 'paused' | 'resumed' | 'ended';
export interface SimEvent { t: number; type: SimEventType; path?: PathId; from?: PathId | null; to?: PathId | null; reason?: 'loss' | 'stale' | 'closed' }
export interface PathState { id: PathId; way: Way; open: boolean; cut: boolean; stale: boolean; rttMs: number; loss: number; scoreMs: number; transport: 'udp' | 'tcp' | null; carrying: boolean; primary: boolean; healthy: boolean }
export interface SimState { t: number; carrying: PathId | null; stalled: boolean; paused: boolean; pausedMs: number; ended: boolean; paths: readonly PathState[] }
export class PathSim {
  constructor(scenario: Scenario, opts?: { seed?: number });
  advance(ms: number): SimEvent[];              // runs ceil(ms / SIM_STEP_MS) steps
  cut(id: PathId): void;
  restore(id: PathId): void;
  setLoss(id: PathId, loss: number): void;      // 0..1
  setUdpBlocked(on: boolean): void;
  addPath(spec: PathSpec): void;
  removePath(id: PathId): void;
  readonly state: Readonly<SimState>;
  sample(): { t: number; scoresMs: Partial<Record<PathId, number>>; carrying: PathId | null; stalled: boolean };
  reset(scenario?: Scenario): void;
}
```

Engine rules (each traceable to facts): every open path receives a ping every 500 ms; the
carrying path also carries `VIDEO_PPS` packets per second; each packet is lost with the path's
loss probability; a path is stale after 1.5 s without a received packet; a stale session path
is closed after 2 s (`closed`) while another path receives; selection runs every 1 s and on any
open/close, building `Candidate`s exactly as `Prefer::select` does (score = RTT × (1 + 10 × window
loss), loss measured with ≥ 20 sent packets in the 4 s window, otherwise the last measured loss
halving every 15 s or the window's own loss when ≥ 4 sent and some lost (`recordTrack`, facts N21),
sampled at each selection; the remote is always known, so a closed primary path counts as a
failure (N22);
`healthy` = not stale and loss < 0.2; the primary's `bad_at` is set whenever the primary is
unhealthy or its path was lost; `settled` = 30 s since `bad_at`); a cut direct path with
`reopensOnPunch` re-opens at the next hole-punch retry (every 5 s while the session has no direct
path) unless the scenario forbids it (`udpBlocked`, `failedPunch`) or it is still cut; relay
paths with `udpFastPath` switch to TCP (`tcpRttMs`) 2.5 s after UDP stops answering and back after
a successful re-probe (100 ms doubling to 5 s); public-only carrying → `paused`, `ended` after
10 s unless another path opens (`resumed`). `stalled` is true while the carrying path is stale.

`scenarios.ts`:

```ts
export type NetKind = 'home' | 'public' | 'ipv6' | 'sym' | 'vlan' | 'udp';
export type RowId = 1 | 2 | 3 | 4 | 5 | 6 | 7;
export function scenarioFor(a: NetKind, b: NetKind, opts: { sameLan: boolean; relays: boolean }): { row: RowId | 'unlisted'; scenario: Scenario };
export function scenarioForRow(row: RowId, relays: boolean): Scenario;
export const RELAY_LAB: Scenario;              // relay section: relayA primary 38/44, relayB 52/58, public 160
export const ILLUSTRATIVE_RTT: Record<PathId, { udp: number; tcp?: number }>;
```

`topology.ts`:

```ts
export type NodeId = 'local' | 'remote' | 'natL' | 'natR' | 'public' | 'relayA' | 'relayB' | 'firewall';
export type Orientation = 'landscape' | 'portrait';
export interface Vec3 { x: number; y: number; z: number }
export function layout(o: Orientation): { nodes: Record<NodeId, Vec3>; paths: Record<PathId, Vec3[]> };
export function samplePath(o: Orientation, id: PathId, n?: number): Vec3[]; // Catmull-Rom, default 128
export function project(p: Vec3, view: { width: number; height: number; o: Orientation }): { x: number; y: number };
```

`project()` is the isometric orthographic projection used by both the build-time SVG poster and
the WebGL camera, so the canvas lands exactly on the poster.

Tests (`tests/pathsim.test.ts`, `node --test`):
1. The seven Rust `choose` tests and the loss-decay test, same values and assertions (facts N13).
2. Unplug the carrying primary relay: data on relay-b at t ∈ [1500, 2600] ms.
3. 30% loss on the carrying primary from t = 0: switch at t ∈ [2667, 3700] ms (window crosses 20%
   at 2.67 s; selection runs each second).
4. After loss returns to 0, the primary takes the data back no earlier than 30 s after its last
   unhealthy sample (about 40 s after the loss stops, because the remembered loss decays first).
   4b. Loss that never stops: the primary stays failed and the data stays on relay-b (v0.5.7).
5. Only the public path left: `paused` at once, `ended` at 10 s ± one step; a path returning
   within 10 s gives `resumed`.
6. Cut the hole-punched direct path with relays configured: data on relay-a within 2.6 s; the
   path re-opens at the next 5 s retry after restore and takes the data back.
7. UDP blocked: relay transport becomes TCP 2.5 s ± one step after the block; blocked at t = 0 both
   relay paths close first, so relay-b carries until relay-a has been back for 30 s (N22).
8. A 210 ms direct path beats a 200 ms current relay; a 2980 ms direct path does not.

Copy never states the engine's computed times as product facts; it quotes the README's
"约 2.5~3 秒" and the source constants.

### 4.5 `motion.ts`

```ts
export const EASE: { ui: string; spring: string; inout: string; exit: string };          // GSAP names (1.7)
export const CSS_EASE: { ui: string; spring: string; inout: string; exit: string };      // cubic-bezier strings
export const DUR: { press: 100; hover: 160; state: 240; panel: 280; reveal: 600; arrive: 700; scene: 900 };
export function reducedMotion(): boolean;
export function onReducedMotionChange(cb: (reduced: boolean) => void): () => void;
export function onReady(cb: () => void): void;   // DOMContentLoaded (or now if already parsed)
export function onVisible(el: Element, cb: (visible: boolean, entry: IntersectionObserverEntry) => void,
  opts?: { threshold?: number; rootMargin?: string; once?: boolean }): () => void;
export function nearViewport(el: Element, init: () => void | Promise<unknown>, rootMargin?: string): void; // once; default '600px 0px'
export interface Loop { start(): void; stop(): void; readonly running: boolean }
export function rafLoop(el: Element, tick: (dtMs: number, nowMs: number) => void,
  opts?: { threshold?: number; maxDtMs?: number; fps?: number }): Loop;
  // ticks only while started AND el is visible AND the tab is shown; dt clamped (default 50 ms)
export function loadGsap(): Promise<typeof import('gsap').gsap>;                       // lazy, cached
export function loadScrollTrigger(): Promise<{ gsap: typeof import('gsap').gsap; ScrollTrigger: typeof import('gsap/ScrollTrigger').ScrollTrigger }>;
  // registers once, wires Lenis (lenis.on('scroll', ScrollTrigger.update)), ResizeObserver on <main> → ScrollTrigger.refresh()
export function initSmoothScroll(): Promise<void>; // Lenis on (pointer: fine) without reduced motion; called by Base
export function initReveals(root?: ParentNode): void; // [data-reveal], [data-reveal-group]; called by Base
export function bindPause(button: HTMLButtonElement, target: { play(): void; pause(): void; readonly paused: boolean },
  labels: { pause: string; play: string }): () => void; // WCAG 2.2.2 control; updates aria-pressed and label
export function announce(region: HTMLElement, text: string, minGapMs?: number): void;  // throttled aria-live (default 2000)
export function canWebGL2(): boolean;
export function deviceTier(): 0 | 1 | 2;   // 0: no WebGL2, saveData or reduced motion; 1: coarse pointer or deviceMemory < 4; 2: desktop
```

No section requires ScrollTrigger in this design; it stays available (and counted in the budget)
for a builder who needs a scrub.

### 4.6 `cursor.ts`

```ts
export const CURSOR_SVG: string;                 // icon cursor path, white fill, --ink stroke
export function fittsMs(distancePx: number, targetWidthPx: number): number; // 300 + 120 * log2(d / w + 1)
export interface CursorActor {
  readonly el: SVGSVGElement;
  place(x: number, y: number): void;             // container-relative px, no animation
  moveTo(x: number, y: number, opts?: { targetWidth?: number; durationMs?: number }): Promise<void>; // arc + 3 px overshoot
  press(): Promise<void>;                        // 90 ms scale 0.92
  release(): Promise<void>;
  click(): Promise<void>;
  dblclick(): Promise<void>;                      // press/release ×2 with 70 ms gap
  show(): Promise<void>;
  hide(): Promise<void>;                          // 150 ms fade
  cancel(): void;                                 // stop running animations (yield)
  destroy(): void;
}
export function createCursor(container: HTMLElement, opts?: { size?: number; onPress?: (x: number, y: number) => void }): CursorActor;
```

Implemented with the Web Animations API (no GSAP dependency), `aria-hidden`,
`pointer-events: none`, transforms only.

### 4.7 `sources.ts`, `copy-button.ts`, `ui-copy.ts`

```ts
// sources.ts
export const SOURCE_TAG = 'v0.5.7';
export const IOS_TAG = 'ios-v0.4.2';
export function srcUrl(file: string, tag?: string): string; // https://github.com/Peteroooooooo/remote-control/blob/{tag}/{file}
export interface AppString { shown: string; source: string; file: string; tag?: string }

// copy-button.ts (initialised once by Base)
export function initCopyButtons(lang: Lang): void;
  // delegated click on [data-copy]: value is literal text, or '#id' to copy that element's textContent;
  // writes with navigator.clipboard, falls back to selecting the text; shows shared.copied for 1.2 s via aria-live

// ui-copy.ts: nav, cta, footer, notFound, shared (section 2)
```

---

## 5. Performance budget

Measured references (project's rolldown, gzip): three core + CSS3DRenderer 25.7 KB (not used);
a minimal `WebGLRenderer` + `ShaderMaterial` + `InstancedBufferGeometry` + `ExtrudeGeometry`
scene 134.0 KB; GSAP core 26.8 KB; GSAP + ScrollTrigger 43.3 KB; Lenis 5.9 KB.

| Chunk | Loads | Budget (gzip) |
|---|---|---|
| Inline head script | in HTML | ≤ 0.7 KB |
| Base bundle: `motion.ts` core, reveals, nav, `release-client.ts`, `copy-button.ts`, footer cursor | deferred module | ≤ 8 KB |
| `hero.ts` | deferred | ≤ 8 KB |
| GSAP core | idle, when the hero runs | 26.8 KB |
| Lenis | idle, fine pointer only | 5.9 KB |
| `desktop.ts` + loupe | near viewport | ≤ 10 KB |
| `resilience.ts` + `rs.ts` | near viewport | ≤ 9 KB |
| `agent.ts` + `replay.ts` | near viewport | ≤ 9 KB |
| `mobile.ts` | near viewport | ≤ 8 KB |
| `connect.ts` + `codes.ts` + BLAKE3 | near viewport | ≤ 12 KB |
| `network.ts` | near viewport | ≤ 10 KB |
| `pathsim` (shared) | with network or relay | ≤ 6 KB |
| `pathlab-gl.ts` + three.js | near viewport, tier 2 (and tier 1 phones with WebGL2) | ≤ 148 KB |
| `relay.ts` | near viewport | ≤ 9 KB |
| `fleet.ts` | near viewport | ≤ 4 KB |
| `faq` hash opener | deferred | ≤ 0.5 KB |
| **Total if everything loads** | | **≈ 275 KB** (hard limit 350 KB; ScrollTrigger adds 16.5 KB if used) |
| Before first idle (critical path) | | ≤ 17 KB |

Other budgets:
- LCP < 2.0 s on fast 4G desktop (LCP element: the hero H1, text). CLS < 0.02. TBT < 150 ms.
  INP < 200 ms on demos.
- CSS ≤ 45 KB gzip total; critical CSS inlined by Astro (`inlineStylesheets: 'auto'`).
- Fonts: Mona Sans latin 39.8 KB (preloaded on `/en/` only), Cascadia Mono latin 28.8 KB,
  Cascadia symbols2 10.6 KB (only where box drawing appears).
- Images ≤ 220 KB per page: `android-hub` AVIF ≤ 90 KB, lobby crops WebP ≤ 40 KB each language.
- WebGL: one context on the page (Path Lab only), DPR ≤ 2 (1.5 on touch), ≤ 5 draw calls,
  loop stopped off-screen and when hidden. The chroma loupe is a separate raw WebGL2 context that
  renders on input only.
- Every `requestAnimationFrame` loop goes through `rafLoop` (stops off-screen and when hidden).
- DOM: ≤ 2,500 nodes per page in total; no section above 400 except `network` (≤ 500).

---

## 6. Build checks and QA (lead)

`package.json` scripts the lead adds: `test` (`node --test tests/ src/sections/`),
`check:strings`, `check:claims`, `check:html`, `check:size`, and `verify` (all of them plus
`astro check`). CI (GitHub Pages workflow) runs `npm run build && npm run verify`.

- `scripts/check-replay-strings.mjs`: imports every `src/sections/*/copy.ts` that exports
  `appStrings` (Node 24 strips types), runs `git -C $RC_UPSTREAM show tags/<tag>:<file>` for each
  entry, unescapes Rust string escapes (`\"`, `\\`, `\n`), and fails if `source` is not a substring.
  `RC_UPSTREAM` defaults to `D:/AI/github/remote-control-ios`; CI clones the tag shallowly into
  `upstream-src`. Doctor titles (network), cli.rs error (fleet) and term.rs strings (agent) are
  all listed.
- `scripts/lint-claims.mjs`: walks every string value in `src/sections/*/copy.ts` and
  `src/lib/ui-copy.ts` (skipping the keys `id`, `file`, `href` and `source`) and fails on these
  patterns unless the exact string is in `scripts/claims-allow.json`. Case-insensitive substrings: `App Store`, `TestFlight`, `macOS`,
  `Mac 版`, `自动更新`, `automatic update`, `auto-update`,
  `始终优先`, `always wins`, `always preferred`, `延迟最低`, `lowest-latency`, `lowest latency`,
  `无缝`, `seamless`, `never stops`, `零知识`, `zero-knowledge`, `TLS 1.3`, `游戏串流`,
  `game streaming`, `multi-touch`, `多点触控`, `首次弹窗确认`, `prompt once`; since v0.5.7 also
  `5.2 MB`, `约 20 MB`, `~20 MB`, `about 20 MB`, `20.8 MB`, `5.4 MB`, `0.5.6`, `0.5.7` (sizes and
  versions come from release data), `无需显卡`, `不需要显卡`, `无显卡`, `no GPU`, `without a GPU`,
  `GPU-less`, `GPU-free`, `声音只在 Windows`, `两款 App 当前版本都没有声音`,
  `audio plays on the windows viewer only`, `neither app has audio`. (`虚拟显示`,
  `virtual display`, `软件编码`, `software encod` were dropped: both ship in v0.5.7.)
  Case-sensitive whole words: `MIT`, `Apache`, `Cursor`, `Copilot`, `Gemini`. Regex for user
  counts: `/\d[\d,.]*\s*(万|\+)?\s*(用户|users)/i`. The allow-list holds the FAQ `macos`,
  `appstore` and `update` questions and
  answers, the download iOS `steps[1]` and `note`. Port wording is checked on the built HTML
  (next item), because the relay port chips are separate strings.
- `scripts/lint-html.mjs` (on `dist/**/*.html`): `7842/UDP` within 120 characters of `7843/UDP`;
  every link to `/demo/` has the demo caveat text in the same parent element; no `<img>` whose
  `src` or `alt` mentions App Store; exactly one `<h1>`; every `<section>` has `aria-labelledby`
  pointing to an existing id; no duplicate ids.
- `scripts/size-gate.mjs`: gzip every `dist/_astro/*.js`, print a table, fail above 350 KB total
  or when a chunk named after a section exceeds its section 5 budget by more than 10%.
- Unit tests: `tests/pathsim.test.ts` (4.4), `src/sections/resilience/rs.test.ts` (round trip,
  any k of n rebuilds), `src/sections/connect/codes.test.ts` (round trip, typo, not-Base58).
- Visual QA with `scripts/shot.mjs` for every section (`--selector "#<id>"`): 1440×900 zh and en,
  `--mobile` zh and en, `--reduced` zh; plus full-page shots of `/` and `/en/`; zero console
  errors or failed requests. Builders attach their section shots when they hand over.

---

## 7. Judge `must_fix` resolutions

| Item | Resolution |
|---|---|
| "Direct always wins" / "relay only when no direct is alive" / Signal H1 "lowest-latency path" | Copy uses 「得分接近时优先直连」 / "direct wins when scores are close" (3.7 rules, 3.8 events); facts N4 corrected; `pathsim` ports `choose()`; lint denies the old phrases. Signal's H1 not used. |
| Demo links need a caveat (demo shows virtual displays) | `shared.demoCaveat` next to every demo link (hero, download, footer); facts X9; HTML lint. Since v0.5.7 everything in the demo ships, so the caveat only says it is a web mock-up (section 8). |
| Failover "frame counter never stops" | Failover Lab draws a `stall` band and says the picture stalls briefly (3.8). |
| Input Age Guard wording | 「卡顿后，排队超过约 2 秒的键鼠输入会被丢弃，不会补放」 (3.3). |
| `exit 1` for a wrong `set` value | Added facts B5 (cli.rs error, `main` returns `Err` → exit 1); fleet tile shows the exact string and `exit 1` with "non-zero (1 here)". |
| "Between your own devices" for the relay | README wording 「仅转发自有设备的端到端加密流量」 plus a members-and-guests card (3.8). |
| Quoting toggle | Dropped. README examples verbatim with double quotes in the reference; the replay uses the Skill's single quotes and says so. |
| `cp` output is stderr | Rendered in the stderr lane and colour (3.4). |
| Refresh probe wording | 「这个浏览器约以 X Hz 刷新」 with a note on browser limits (3.2). |
| Hero de-risk (no CSS3D dolly, no WebGL hero, no scissor stage) | The hero is DOM + CSS with a time-based arrival; glows are CSS; the only three.js scene is the Path Lab (3.1, 3.7). |
| H1 `wdth` animation | Not used; the wdth file is not loaded; the H1 does not animate (it is the LCP element). |
| Cross-section carries | None; rule 0.3. |
| Measured JS budgets and CI gzip gate | Section 5 uses the measured figures; `size-gate.mjs`. |
| WCAG 2.2.2 pause controls | Hero, Path Lab, Shard Lab, agent replay and Failover Lab have pause; the motion strip stops after 4 s. |
| WCAG 2.1.4 single-key shell | No site shell. The TUI replica only listens while focused; the shortcuts card only while focused. |
| Touch pad trapping scroll | Pad ≤ `min(60svh, 420px)`, with margins; `touch-action: none` on the pad only (3.5). |
| No invented iOS UI | iOS is a typographic spec card plus a Pencil strip; no phone screen replica (3.5). |
| Source-verified facts missing from facts.md | Added facts §7 (N9–N19, R13, A7–A16, B5, D8a–D8e, D18a, D20, UI1–UI3, P5, X9) before any copy uses them. |
| rc1 typo: not-Base58 vs checksum | Separate messages `notBase58` / `checksum` / `prefix` (3.6); unit test. |
| Scenario test tolerance | Tolerances derived from the engine (4.4 tests 2–3); copy quotes only the README's 约 2.5~3 秒. |
| Trusted Devices "prompt once" | 「第一次连接时在对方屏幕弹窗确认，60 秒内的后续命令不再确认」 (3.4, 3.6 tiers); lint denies "prompt once". |
| Drag-and-drop file transfer implied | No drag scene; the clipboard card describes copy and paste in Explorer (3.2). |
| 11 ms as a spec numeral | Footnote only, with its source and date (3.2). |
| Free-text relay code fields | The builder's relay field is the fixed placeholder `rcr1…` (3.9); no code-paste inputs anywhere. |
| FEC as a user setting | Parity follows `fec_pct`; the no-parity run is labelled 「对比模型（不是产品设置）」 (3.3). |
| STUN probe | Not included; the site contacts only the GitHub API and CNB (release data). |
| iOS CTA and IPA URL | iOS CTA scrolls to `#download-ios`; the IPA URL is pinned to its tag; no App Store or TestFlight badge. |
| Window Path Lab wrong rule; carries break ownership; Shard Lab numbers | Path Lab runs `pathsim`; carries removed; the Shard Lab maps k shards (from the frame budget) to k image tiles and keeps k + parity ≤ 255. |

---

## 8. v0.5.7 amendments (2026-12-01)

Upstream released **v0.5.7** on 2026-12-01 10:06 UTC (`fc07ae4`; `upstream/main` is the same
commit). facts.md is rebased: rows marked **[v0.5.7]** changed, **[new in v0.5.7]** are new
(section 2.2a V1–V11 virtual displays, U7–U8 audio, D4a encoder fallback, N20–N22 path
selection, R14 relay addresses, M13–M15), and "must NOT claim" rules 4, 5, 13, 14, 20, 24 are
rewritten. **This section wins over section 3.** Every string below is final copy; paste it as
written, replacing the key of the same name in the section 3 block (or adding it when new).

### 8.0 Rules for every section

- **No hard-coded versions or sizes in copy.** Use `{version}` (`release.<platform>.version`),
  `{size}` (`formatSize(release.<platform>.size)`), `{date}` and `{tag}` (`SOURCE_TAG` from
  `src/lib/sources.ts`, now `'v0.5.7'`), filled with `fill()`. Elements that show release data get
  the matching `data-rc-*` attribute so `release-client.ts` refreshes them. lint-claims now denies
  `0.5.6`, `0.5.7`, `5.2 MB`, `约 20 MB`, `~20 MB`, `about 20 MB`, `20.8 MB`, `5.4 MB`.
- **Snapshot values** (`FALLBACK`, used by the dev server with `RC_OFFLINE=1`): Windows v0.5.7
  23,209,472 B = `23.2 MB`, SHA-256 `360e9dee…414cdcd`; Android v0.5.7 7,414,956 B = `7.4 MB`,
  SHA-256 `1ce001c8…2d2db19`; both published `2026-12-01`, CNB links
  `…/releases/download/v0.5.7/…`; iOS stays `ios-v0.4.2`, 5.6 MB. The README's "约 20 MB" and
  "约 5.2 MB" are stale: never quote them.
- **Source chips and app strings** resolve at `v0.5.7` (`SourceChip` defaults to `SOURCE_TAG`;
  `check-replay-strings.mjs` reads `tags/v0.5.7`). `term.rs`, `doctor.rs`, `consent.rs`, `cli.rs`
  (`set`), `quality.rs` and `window.rs` strings used in section 3 are unchanged at v0.5.7.
- **Lint changes.** No longer denied: `虚拟显示`, `virtual display`, `软件编码`, `software encod`
  (both ship). Newly denied besides the sizes and versions above: `无需显卡`, `不需要显卡`,
  `无显卡`, `no GPU`, `without a GPU`, `GPU-less`, `GPU-free`, `多点触控`, `声音只在 Windows`,
  `两款 App 当前版本都没有声音`, `audio plays on the windows viewer only`, `neither app has audio`.
  The demo-caveat allow-list entries are gone (the new caveat has no denied pattern).
- **Words.** The app calls the feature 虚拟屏 / virtual display (not 虚拟显示器); the host speaker
  control is 对方扬声器 / Host speakers. Software encoding is only ever described as the last
  fallback (facts 5.13): never "no GPU needed", never a speed or CPU figure.
- **Shared strings already changed by the lead** (`src/lib/ui-copy.ts`):
  `shared.demoCaveat` zh `网页交互预览：大厅界面的网页模拟，不连接任何电脑。` / en
  `Interactive web preview: a web mock-up of the lobby that connects to no computer.` (the demo is
  byte-identical to `tags/v0.5.7:docs/index.html`; all of its virtual display UI ships now; only
  its host-speaker chips predate the slider, so never use the demo as evidence for that control);
  `footer.stampFallback` ends `版本数据来自内置快照（2026-12-01）` / `release data from the built-in
  snapshot (2026-12-01)`.

### 8.1 `hero`

- `sub` drops the size (the CTA meta below it already shows `{size}` from release data):
  - zh `单个 exe，免安装、免账号。基于 Rust 与 iroh，默认打洞直连，同一局域网延迟 1~5 ms。装上 Skill 后，Claude Code 和 Codex 也能在你的其他 Windows 电脑上执行命令、传文件。`
  - en `One portable exe with no installer and no account. Built with Rust and iroh, it hole-punches a direct connection by default and takes 1–5 ms on the same LAN. With the Skill installed, Claude Code and Codex can run commands and copy files on your other Windows PCs.`
- `stats[2]`: zh `{ value: '{size}', label: '一个 exe，免安装' }`, en `{ value: '{size}', label: 'One portable exe' }`.
  Fill `{size}` with `formatSize(release.windows.size)` and put `data-rc-size="windows"` on the
  value element. Acceptance: the strip shows `23.2 MB` offline, never `约 20 MB`.

### 8.2 `desktop`

- `pipeline[1]` (Encode) `body` (file stays `apps/remote-control/src/encode.rs`):
  - zh `H.264 或 HEVC，用显卡厂商的硬件编码器：NVIDIA NVENC、Intel Quick Sync（优先 oneVPL）、AMD AMF。打不开时换另一块显卡的编码器，再不行用 Windows 自带的 H.264 软件编码器。`
  - en `H.264 or HEVC on the GPU vendor’s hardware encoder: NVIDIA NVENC, Intel Quick Sync (oneVPL first) or AMD AMF. If it can’t be opened, another GPU’s encoder takes over, then Windows’ built-in H.264 software encoder.`
- `footGpu` (already replaced in section 3; add a `SourceChip` for `apps/remote-control/src/pipeline.rs`):
  - zh `所在显卡的硬件编码器打不开时（例如一些双显卡笔记本），被控端先换这台电脑上另一块显卡的编码器，再退到 Windows 自带的 H.264 软件编码器。文字清晰（4:4:4）没有软件回退，仍需硬件 HEVC 编码。`
  - en `If the hardware encoder of the GPU showing the screen can’t be opened (on some dual-GPU laptops, for example), the host uses another GPU’s encoder in the same PC, then Windows’ built-in H.264 software encoder. Sharp text (4:4:4) has no software fallback and still needs hardware HEVC.`
- `cards[1]` (Multiple monitors) `body`:
  - zh `被控端的实体显示器从左到右、从上到下编号，虚拟屏排在后面，随时切换。正在看的显示器被拔掉时，改推主显示器。`
  - en `The host’s physical displays are numbered left to right, then top to bottom, with virtual displays after them, and you can switch at any time. If the display you are watching is unplugged, the primary display is streamed.`
- **New Row F: virtual displays** (desktop: text cols 1–6 | display-menu replica cols 7–12;
  mobile: stacked, text first). Text = `vdTitle` (h3), `vdBody`, the three `vdKinds` as a list
  with the tag as a small pill, `vdChips` as `.chip`s, `vdDriver` in `.small` with a `SourceChip`
  for `apps/remote-control/src/vdisplay.rs`. The replica is a static `.win__body` popover with
  `Tag kind="illustration"`: title `vdMenu.title`, three rows (`vdMenu.rows`), then a
  `vdMenu.add` button look-alike (not focusable) and the `vdMenu.hint` foot line. No script.
  ```ts
  // zh
  vdTitle: '虚拟屏',
  vdBody: '被控端没有显示器、或笔记本合上盖子时，新建一块虚拟屏就能继续远程查看；也可以给电脑加虚拟屏，把另一台设备当副屏用。在主控窗口的显示器菜单里点「新建虚拟屏」，规格选「自动」（跟随主控窗口所在的屏幕）或自定义。',
  vdKinds: [
    { tag: '临时', body: '在主控窗口里新建，断开 2 分钟后删除，期间重连可以接着用。' },
    { tag: '自动', body: '对方没有显示器、上次用过「自动」时，连上就新建；接上物理屏或断开 2 分钟后删除。' },
    { tag: '常驻', body: '在「设置 → 虚拟屏」或用 `remote-control vdisplay add` 新建，手动关闭前一直保留，重启后自动恢复。' },
  ],
  vdChips: ['最多 4 块', '1280×720 – 3840×2160，横竖都可以', '60 – 240 Hz'],
  vdDriver: '用的是 SudoVDA 虚拟显示驱动，驱动文件（约 90 KB）打包在 exe 里。安装需要管理员权限：以管理员身份运行，或先装后台服务；被控端装了后台服务时，主控端可以远程安装，对方电脑上不会弹窗。',
  vdMenu: {
    title: '显示器',
    rows: [
      { name: '主屏 1', spec: '2560×1440 · 60Hz' },
      { name: '屏幕 2', spec: '1920×1080 · 60Hz' },
      { name: '虚拟屏 1', tag: '临时', spec: '1920×1080 · 60Hz' },
    ],
    add: '新建虚拟屏',
    hint: 'Ctrl+Alt+Shift+→ 切到下一块',
  },
  // en
  vdTitle: 'Virtual displays',
  vdBody: 'When the host has no monitor, or a laptop’s lid is closed, create a virtual display and keep working remotely; you can also add virtual displays to use another device as a side screen. In the viewer’s display menu choose New virtual display, with Auto (matches the screen the viewer window is on) or a custom size.',
  vdKinds: [
    { tag: 'Temp', body: 'Created from the viewer; removed 2 min after you disconnect, so a quick reconnect finds it.' },
    { tag: 'Auto', body: 'Created on connect when the host has no display and Auto was used last time; removed when a physical display appears or 2 min after you disconnect.' },
    { tag: 'Pinned', body: 'Created in Settings → Virtual Displays or with `remote-control vdisplay add`; kept until closed and restored after a restart.' },
  ],
  vdChips: ['Up to 4', '1280×720 – 3840×2160, landscape or portrait', '60 – 240 Hz'],
  vdDriver: 'It uses the SudoVDA virtual display driver, whose files (about 90 KB) are embedded in the exe. Installing it needs admin rights: run as administrator or install the background service first. With the host’s background service installed, a controller can install it remotely, with no prompt on the host.',
  vdMenu: {
    title: 'Displays',
    rows: [
      { name: 'Primary 1', spec: '2560×1440 · 60Hz' },
      { name: 'Display 2', spec: '1920×1080 · 60Hz' },
      { name: 'Virtual 1', tag: 'Temp', spec: '1920×1080 · 60Hz' },
    ],
    add: 'New virtual display',
    hint: 'Ctrl+Alt+Shift+→ Next display',
  },
  ```
  App strings for `appStrings` (file `apps/remote-control/src/toolbar.rs`): `新建虚拟屏`,
  `New virtual display`, `主屏 1`, `Primary 1`, `Ctrl+Alt+Shift+→ 切到下一块`,
  `Ctrl+Alt+Shift+→ Next display`, `Max 4 virtual displays`; file `apps/remote-control/src/lobby/ui.rs`:
  `分辨率范围：1280×720 到 3840×2160（横竖都可以）`, `Resolution: 1280×720 to 3840×2160 (landscape or portrait)`.
  (Row names follow the app's own format: `主屏 1` / `Primary 1`, then `屏幕 {n}` / `Display {n}`
  for physical displays and `虚拟屏 {n}` / `Virtual {n}` with the tag `临时` / `Temp`, `自动` / `Auto`
  or `常驻` / `Pinned`.)
- Audio card:
  - `audioBody` zh `两档可选。Opus：48 kHz，每帧 20 ms，单声道 128 kbps、立体声 256 kbps。无损：24-bit PCM，采样率最高 192 kHz。声音菜单里有两个滑块：「传回音量」和「对方扬声器」（0–100%，拖到 0 即静音被控端扬声器，断开后恢复原音量）。开关、声道、音质和两个音量按设备保存。`
  - `audioBody` en `Two modes. Opus at 48 kHz in 20 ms frames, 128 kbps mono or 256 kbps stereo. Lossless 24-bit PCM at up to 192 kHz. The audio menu has two sliders, Volume and Host speakers (0–100%; 0 mutes the host’s speakers, and their volume is restored when you disconnect). On/off, channels, quality and both volumes are saved per device.`
  - `audioNote` zh `Windows 主控端和 Android 应用都能播放声音；iOS 预发布版还没有声音。` / en `The Windows viewer and the Android app play sound; the iOS prerelease has no audio yet.`
  - New `audioMenu` (optional static replica under the chips, `Tag kind="illustration"`, two
    `input type=range` 0–100 that only move their own thumb and `%` readout, keyboard-operable):
    zh `{ volume: '传回音量', host: '对方扬声器', quality: '音质', qualityOpts: ['标准', '无损'], channels: '声道', channelOpts: ['立体声', '单声道'] }`,
    en `{ volume: 'Volume', host: 'Host speakers', quality: 'Quality', qualityOpts: ['Standard', 'Lossless'], channels: 'Channels', channelOpts: ['Stereo', 'Mono'] }`
    (all from `toolbar.rs`).
- Acceptance changes: the audio card shows the Windows + Android note (no "Windows only");
  Row F present in both languages with the three kinds and the limits; no GPU-less wording.
  Budget unchanged (Row F is static; stay ≤ 400 elements).

### 8.3 `resilience`

- Model: `fecPct = clamp(ceil(10 + 3 × lossPct + burst), 10, 100)` (cap 100%, was 50%; facts
  D8a). k + parity stays ≤ 255: the largest case, 40 Mbps at 30 fps, is k = 121 + 121 parity =
  242. Burst and run rules are unchanged in the lab (the lab has no sender queue; facts D8b).
- `lab.parity` zh `校验比例 {pct}% = 10% + 3 × 丢包 {loss}% + 突发补偿 {burst}，上限 100% → {p} 个校验分片（至少 {min} 个）` /
  en `Parity {pct}% = 10% + 3 × {loss}% loss + {burst} burst allowance, capped at 100% → {p} parity shards (at least {min})`.
- `lab.burstNote` zh `突发补偿：每有一帧在有校验的情况下仍然丢失，校验比例加 10 个百分点（最多 30），之后每秒回落 2 个百分点。最少校验数也会按最近一次连续丢失的片数提高，最多 8 片。发送端正在排队时（比如刚降过码率）两者都不提高：那时丢的是满了的缓冲区，不是网络丢包。` /
  en `Burst allowance: each frame lost despite parity adds 10 percentage points (up to 30), which then fade by 2 points per second. The minimum parity count also rises to the longest recent run of lost shards, up to 8. Neither rises while frames queue at the sender (just after a rate cut, for example): those losses are a full buffer, not the network.`
- `cards[1]` (Congestion control): file `crates/rc-proto/src/cc.rs`; body zh `QUIC 用 BBR，并以所选视频码率作为窗口下限，静止画面之后的第一批画面不会被压住。Windows 和 Android 用同一份实现。` /
  en `QUIC runs BBR with a floor set by the chosen video bitrate, so the first frames after a still screen are not held back. Windows and Android share the same implementation.`
- Acceptance unchanged (default 2% → 16% → 5 parity for k = 31); at 20% loss with bursts the
  readout can now exceed 50%.

### 8.4 `agent`

- `replayNote` zh `回放按 {tag} 的命令行输出格式编写；设备名、ID 和文件内容为示例。命令按 Skill 的写法用单引号。` /
  en `The replay follows the {tag} CLI output format; device names, IDs and file contents are examples. Commands are single-quoted, as the Skill instructs.`; fill `{tag}` with `SOURCE_TAG`.
- Nothing else: `term.rs` (EXEC_HELP, CP_HELP, SKILL, frames, messages) is unchanged at v0.5.7.

### 8.5 `mobile`

- `android.bullets`: insert after the stylus bullet (9 bullets in total):
  - zh `播放电脑的声音：在「更多」菜单里分别调传回音量和对方扬声器音量（0–100%），可选标准或无损、立体声或单声道` /
    en `Plays the PC’s sound: the … menu has separate sliders for this phone’s volume and the host speakers (0–100%), Standard or Lossless, Stereo or Mono`
  - zh `可以在电脑上新建虚拟屏，规格「自动」按手机横屏的分辨率匹配；电脑没装驱动时可以远程安装` /
    en `Creates virtual displays on the PC, with Auto matching the phone’s landscape resolution; installs the driver remotely when the PC lacks it`
- `limits` zh `iOS 预发布版还没有声音和虚拟屏控制。两款 App 都没有终端、AI Skill 和剪贴板同步；这些功能在 Windows 主控端上。` /
  en `The iOS prerelease has no audio or virtual display control yet. Neither app has a terminal, the AI Skill or clipboard sync; those are on the Windows viewer.`
- The APK size anywhere in this section comes from `release.android.size` (`7.4 MB` offline).
  iOS rows, the Touch Lab and the gesture tables are unchanged.

### 8.6 `connect`, `fleet`, `compare`

No change. (The README comparison table is identical at v0.5.7; connection codes, tiers, the
consent popup, `set` and the `.bat` are unchanged.)

### 8.7 `network`

- `rules[0]` zh `每条线路按往返时间打分，最近 4 秒里每 1% 丢包按往返时间多 10% 计入。线路上只剩探测包时（4 秒不到 20 个包），沿用最后测得的丢包率，每 15 秒减半，数据不会每隔几秒又切回一条丢包的线路。` /
  en `Each path is scored by round trip, with each 1% of loss over the last 4 s counted as 10% more round trip. When a path carries only probes (fewer than 20 packets in 4 s), its last measured loss is kept and halves every 15 s, so the data does not hop back to a lossy path every few seconds.`
- `rules[1]` zh `只有明显更好的线路才会接管：得分低 10% 且至少 5 ms，选择不会来回跳。得分接近时优先直连。要把数据从正在承载的直连移到中转，中转的得分得低 35% 且至少 30 ms：满载直连的往返里含着自己的视频队列，空闲的中转没有。` /
  en `A path takes over only when clearly better, by 10% of the score and at least 5 ms, so the choice doesn’t flap. When scores are close, a direct path wins. To move the data off a direct path that carries it, a relay must be better by 35% and at least 30 ms: a loaded direct path’s round trip includes its own video queue, an idle relay’s does not.`
- `caption` and the doctor transcript's `{version}` are already updated in section 3 (fill
  `{tag}` with `SOURCE_TAG`, `{version}` with `release.windows.version`).
- Engine (lead, done): `select.ts` ports `relay_beats_direct`; `engine.ts` exports
  `newTrack`/`recordTrack` (loss decay) and treats the remote as always known. The network lab's
  default scenarios and timings are unchanged (all 33 pathsim tests pass). Acceptance: "`node
  --test` passes the seven ported `choose` tests, the decay test and the scenario tests".

### 8.8 `relay`

- `lab.retryNote` (the old text is now false):
  - zh `relay-a 不承载数据时只有每 500 ms 一次探测，4 秒内不到 20 个包。这时它沿用最后测得的丢包率，每 15 秒减半；探测包也丢了就按探测包算。所以丢包不停时数据一直留在 relay-b；丢包停了，等 relay-a 的丢包率降到 20% 以下、再稳定 30 秒才切回。`
  - en `While relay-a carries no data it only gets a probe every 500 ms, fewer than 20 packets in 4 s. Its last measured loss is then kept and halves every 15 s, and lost probes still count. So while the loss lasts the data stays on relay-b; after it stops, relay-a takes the data back once its loss is below 20% and has stayed there for 30 s.`
  - Trigger (replaces "the first time the primary takes data back while its loss is still above
    20%", which no longer happens): show it under the chart once relay-a has been failed for loss
    for 10 s, or when the loss slider is moved below 20% after a loss failover.
- New `lab.events.closed` for the engine's `primary-failed` with `reason: 'closed'` (e.g. Block UDP
  at the start closes both relay paths): zh `t+{t} s  relay-a 的通路已关闭，首选判定失效，切到 {to}` /
  en `t+{t} s  relay-a’s path closed: primary failed, data moves to {to}`. After Block UDP the data
  may come back on relay-b first and return to relay-a 30 s after relay-a reopens (facts N22);
  the existing `back` event covers the return.
- New `zeroAddr`, a second paragraph in the Row B zero-config card with a `SourceChip` for
  `apps/remote-control/src/node.rs` (facts R14):
  - zh `中转码里可以给同一台中转列多个地址（例如 IPv4 和 IPv6）。电脑每 5 秒测一次各地址，只经其中一个保持连接：当前地址不通时下一轮就换；另一个地址更快时，要连续两轮更快才换。`
  - en `A relay code can list several addresses for one relay (IPv4 and IPv6, for example). Each PC measures them every 5 s and stays connected through one: if the current address stops answering it switches at the next round, and a faster address takes over only after winning two rounds in a row.`
- Acceptance: drop "takes the data back every 30 s"; add "with 30% loss held, data stays on
  relay-b for at least 60 s; setting loss back to 0 returns it to relay-a 30–40 s later with the
  `back` event"; 30% loss still switches at 2.7–3.7 s.

### 8.9 `download`

- `windows.req[2]` (already replaced in section 3): zh `优先用显卡硬件编码；打不开时换另一块显卡，再退到 Windows 自带的 H.264 软件编码` /
  en `Hardware encoding first; falls back to another GPU, then to Windows’ H.264 software encoder`.
- Sizes, dates, hashes and CNB links only from `release` (offline: `23.2 MB` / `7.4 MB` / `5.6 MB`,
  `360e9dee…414cdcd`, `1ce001c8…2d2db19`, `v0.5.7` CNB paths). Demo card body = the new
  `shared.demoCaveat`.

### 8.10 `faq`

- `audio` and `gpu` answers are replaced in section 3 (final copy there). Still 15 items.
  - audio zh `Android 应用能播放电脑的声音，可以分别调传回音量和对方扬声器音量。iOS 预发布版还没有声音。` /
    en `On Android, yes: the app plays the PC’s sound, with separate sliders for its own volume and the host speakers. The iOS prerelease has no audio yet.`
  - gpu zh `不需要。被控端优先用显卡的硬件编码器：NVIDIA NVENC、Intel Quick Sync（核显也有）或 AMD AMF。所在显卡的编码器打不开时，换这台电脑上另一块显卡的编码器，再不行就用 Windows 自带的 H.264 软件编码器。文字清晰（4:4:4）需要硬件 HEVC 编码。` /
    en `No. The host prefers the GPU’s hardware encoder: NVIDIA NVENC, Intel Quick Sync (integrated graphics have it) or AMD AMF. If that encoder can’t be opened, it uses another GPU’s encoder in the same PC, then Windows’ built-in H.264 software encoder. Sharp text (4:4:4) needs hardware HEVC.`

### 8.11 Lead files changed in this pass

`research/facts.md`; `src/lib/release.ts` (FALLBACK v0.5.7); `src/lib/sources.ts`
(`SOURCE_TAG = 'v0.5.7'`); `src/lib/ui-copy.ts` (`demoCaveat`, `stampFallback`);
`src/lib/pathsim/{constants,select,engine}.ts`; `tests/{release,pathsim,qa-scripts}.test.*`;
`scripts/lint-claims.mjs`, `scripts/claims-allow.json` and the claims fixtures;
`src/sections/hero/copy.ts` stub (`sub` without the size). `public/demo/index.html` already
equals `tags/v0.5.7:docs/index.html`.
