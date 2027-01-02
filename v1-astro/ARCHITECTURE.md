# remote-control-site — architecture and conventions

Official website for Remote Control (https://github.com/Peteroooooooo/remote-control).
Source of product truth: the upstream repo, checked out at `D:/AI/github/remote-control-ios`
(remote `upstream` = Peteroooooooo/remote-control). Read upstream files with
`git -C /d/AI/github/remote-control-ios show upstream/main:<path>` (the working tree is on an
iOS branch, do not modify it). iOS client docs live on `upstream/ios` (`apps/rc-ios/README.md`).

## Stack

- Astro 7 (static output), TypeScript, vanilla client scripts (no React/Vue).
- three.js for WebGL scenes, GSAP + ScrollTrigger for scroll choreography, Lenis for smooth scroll.
- Fonts self-hosted via @fontsource-variable (Latin display + mono). Chinese text uses system fonts
  (PingFang SC / Microsoft YaHei / Noto Sans SC) because CJK webfonts are multi-MB.
- Node lives at `/d/Programs/nodejs` (add to PATH). npm cache: `npm_config_cache=D:/AI/cache/npm`.
- Screenshots / visual QA: `playwright-core` driving the system Chrome
  (`C:/Program Files/Google/Chrome/Application/chrome.exe`), script `scripts/shot.mjs`.

## Routes

- `/` — Simplified Chinese (default, upstream README is zh-first).
- `/en/` — English.
- `/demo/` — the upstream interactive lobby demo (`docs/index.html`), copied verbatim into
  `public/demo/index.html`; it accepts `?lang=zh|en`.
- `BASE_PATH` / `SITE_URL` env vars set Astro `base` / `site` for GitHub Pages sub-path hosting.

## File ownership (so parallel builders never collide)

- `src/layouts/Base.astro` — html head, meta, OG, global CSS, motion bootstrap. Owner: lead.
- `src/components/Page.astro` — renders sections in order for a given `lang`. Owner: lead.
- `src/components/Nav.astro`, `src/components/Footer.astro` — owner: lead.
- `src/styles/tokens.css` (design tokens), `src/styles/global.css` — owner: lead.
- `src/lib/*` — shared helpers (i18n, motion, release data). Owner: lead.
- `src/sections/<id>/` — one folder per section, owned by exactly one builder:
  - `<Id>.astro` — markup + scoped `<style>`; receives `lang: 'zh' | 'en'`.
  - `copy.ts` — `export const copy = { zh: {...}, en: {...} } as const` (all user-visible text).
  - `<id>.ts` — optional client script, imported from the .astro via `<script>`; must self-init
    on `DOMContentLoaded`/`astro:page-load`, guard for missing elements, respect
    `prefers-reduced-motion`, and pause work when off-screen (IntersectionObserver).
- `public/images/` — product screenshots copied from upstream `docs/images/`.

## Rules

- Code, comments, identifiers, filenames in English. Site copy in zh and en.
- Every product claim must come from `research/facts.md` (which cites upstream files). No invented
  features, numbers, testimonials, user counts or awards.
- Copy style: plain and specific. State the mechanism and the number. No marketing filler, no
  "not X but Y" constructions, no rhetorical questions, no stacked adjectives.
- Performance budget: LCP < 2.0 s on fast 4G desktop, total JS < 350 KB gzip, WebGL scenes lazy-
  init when near viewport, devicePixelRatio capped at 2, render loops stop when off-screen.
- Accessibility: semantic landmarks, visible focus, keyboard-operable interactive demos, alt text,
  `prefers-reduced-motion` gets static fallbacks, contrast AA.
