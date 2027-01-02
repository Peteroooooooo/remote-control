// Motion helpers (DESIGN.md 1.7, 4.5). Sections use these instead of their own observers.
// No DOM access at module top level; GSAP, ScrollTrigger and Lenis are lazy-imported.

import type Lenis from 'lenis';

type Gsap = typeof import('gsap').gsap;
type ScrollTriggerStatic = typeof import('gsap/ScrollTrigger').ScrollTrigger;

/** GSAP ease names matching the CSS tokens (1.7). Packets move 'none' (linear). */
export const EASE = {
  ui: 'power3.out',
  spring: 'back.out(1.6)',
  inout: 'power2.inOut',
  exit: 'power2.in',
} as const;

/** Same eases as cubic-bezier strings, for the Web Animations API. */
export const CSS_EASE = {
  ui: 'cubic-bezier(.2, .8, .2, 1)',
  spring: 'cubic-bezier(.22, 1.2, .36, 1)',
  inout: 'cubic-bezier(.65, 0, .35, 1)',
  exit: 'cubic-bezier(.4, 0, 1, 1)',
} as const;

/** Durations in ms, mirroring the --dur-* tokens. */
export const DUR = {
  press: 100,
  hover: 160,
  state: 240,
  panel: 280,
  reveal: 600,
  arrive: 700,
  scene: 900,
} as const;

const RM_QUERY = '(prefers-reduced-motion: reduce)';
const STAGGER_ATTR = '--reveal-i';

const hasDom = (): boolean => typeof window !== 'undefined' && typeof document !== 'undefined';

// Reduced motion --------------------------------------------------------------------------

export function reducedMotion(): boolean {
  return hasDom() && typeof window.matchMedia === 'function' && window.matchMedia(RM_QUERY).matches;
}

/** Subscribe to prefers-reduced-motion changes; returns the unsubscribe function. */
export function onReducedMotionChange(cb: (reduced: boolean) => void): () => void {
  if (!hasDom() || typeof window.matchMedia !== 'function') return () => {};
  const mql = window.matchMedia(RM_QUERY);
  const handler = (e: MediaQueryListEvent) => cb(e.matches);
  mql.addEventListener('change', handler);
  return () => mql.removeEventListener('change', handler);
}

let motionAttrWatched = false;

/** Keep html[data-motion] (set first by the inline head script) in sync with the media query. */
function watchMotionAttr(): void {
  if (motionAttrWatched) return;
  motionAttrWatched = true;
  onReducedMotionChange((reduced) => {
    const root = document.documentElement;
    if (reduced) root.dataset.motion = 'reduce';
    else delete root.dataset.motion;
  });
}

/** Run once the DOM is parsed (immediately if it already is). */
export function onReady(cb: () => void): void {
  if (!hasDom()) return;
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', () => cb(), { once: true });
  else cb();
}

// Visibility ------------------------------------------------------------------------------

function thresholdList(t: number): number[] {
  if (t <= 0) return [0];
  // Extra steps let elements taller than the viewport count as visible once they cover
  // `t` of the viewport, even if their own ratio never reaches `t`.
  const list = [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1];
  if (!list.includes(t)) list.push(t);
  return list.sort((a, b) => a - b);
}

function meetsThreshold(entry: IntersectionObserverEntry, t: number): boolean {
  if (!entry.isIntersecting) return false;
  if (t <= 0) return true;
  if (entry.intersectionRatio >= t - 0.001) return true;
  const rootHeight = entry.rootBounds?.height ?? window.innerHeight;
  return entry.intersectionRect.height >= rootHeight * t;
}

/**
 * Calls `cb(visible, entry)` whenever the element's visibility changes. `threshold` is the
 * visible fraction (default 0 = any pixel). Returns a disconnect function.
 */
export function onVisible(
  el: Element,
  cb: (visible: boolean, entry: IntersectionObserverEntry) => void,
  opts: { threshold?: number; rootMargin?: string; once?: boolean } = {},
): () => void {
  if (!hasDom() || typeof IntersectionObserver === 'undefined') return () => {};
  const t = opts.threshold ?? 0;
  let last: boolean | null = null;
  const io = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        const visible = meetsThreshold(entry, t);
        if (visible === last) continue;
        last = visible;
        cb(visible, entry);
        if (visible && opts.once) {
          io.disconnect();
          return;
        }
      }
    },
    { threshold: thresholdList(t), rootMargin: opts.rootMargin ?? '0px' },
  );
  io.observe(el);
  return () => io.disconnect();
}

/** Run `init` once when `el` comes within `rootMargin` of the viewport (default 600px). */
export function nearViewport(el: Element, init: () => void | Promise<unknown>, rootMargin = '600px 0px'): void {
  if (!hasDom()) return;
  const run = () => {
    try {
      const result = init();
      if (result instanceof Promise) result.catch((err: unknown) => console.error(err));
    } catch (err) {
      console.error(err);
    }
  };
  if (typeof IntersectionObserver === 'undefined') {
    run();
    return;
  }
  const io = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        io.disconnect();
        run();
      }
    },
    { rootMargin },
  );
  io.observe(el);
}

// rAF loop --------------------------------------------------------------------------------

export interface Loop {
  start(): void;
  stop(): void;
  /** True between start() and stop(); ticks additionally need the element on screen. */
  readonly running: boolean;
}

/**
 * A requestAnimationFrame loop that ticks only while started AND `el` is visible AND the tab
 * is shown. `dtMs` is clamped to `maxDtMs` (default 50) so a resumed loop does not jump.
 * `fps` caps the tick rate (e.g. 30 for a cheap strip chart).
 */
export function rafLoop(
  el: Element,
  tick: (dtMs: number, nowMs: number) => void,
  opts: { threshold?: number; maxDtMs?: number; fps?: number } = {},
): Loop {
  const minFrame = opts.fps ? 1000 / opts.fps : 0;
  const maxDt = Math.max(opts.maxDtMs ?? 50, minFrame * 2);
  let started = false;
  let visible = false;
  let raf = 0;
  let last = -1;
  let disconnect: (() => void) | null = null;

  const active = () => started && visible && !document.hidden;

  const frame = (now: number) => {
    raf = 0;
    if (!active()) return;
    if (last < 0) {
      last = now;
      tick(0, now);
    } else {
      const elapsed = now - last;
      if (elapsed >= minFrame - 0.5) {
        last = now;
        tick(Math.min(elapsed, maxDt), now);
      }
    }
    if (active() && !raf) raf = requestAnimationFrame(frame);
  };

  const wake = () => {
    if (active()) {
      if (!raf) {
        last = -1;
        raf = requestAnimationFrame(frame);
      }
    } else if (raf) {
      cancelAnimationFrame(raf);
      raf = 0;
    }
  };

  const onVisibility = () => wake();

  return {
    start() {
      if (started || !hasDom()) return;
      started = true;
      document.addEventListener('visibilitychange', onVisibility);
      disconnect = onVisible(
        el,
        (v) => {
          visible = v;
          wake();
        },
        { threshold: opts.threshold ?? 0 },
      );
      if (typeof IntersectionObserver === 'undefined') {
        visible = true;
        wake();
      }
    },
    stop() {
      if (!started) return;
      started = false;
      visible = false;
      document.removeEventListener('visibilitychange', onVisibility);
      disconnect?.();
      disconnect = null;
      wake();
    },
    get running() {
      return started;
    },
  };
}

// GSAP, ScrollTrigger, Lenis ----------------------------------------------------------------

let gsapPromise: Promise<Gsap> | null = null;
let scrollTriggerPromise: Promise<{ gsap: Gsap; ScrollTrigger: ScrollTriggerStatic }> | null = null;
let scrollTrigger: ScrollTriggerStatic | null = null;
let lenis: Lenis | null = null;
let unwireLenis: (() => void) | null = null;

/** GSAP core, imported on first use and cached. */
export function loadGsap(): Promise<Gsap> {
  gsapPromise ??= import('gsap').then((m) => m.gsap);
  return gsapPromise;
}

function wireLenis(): void {
  unwireLenis?.();
  unwireLenis = null;
  if (lenis && scrollTrigger) {
    const st = scrollTrigger;
    unwireLenis = lenis.on('scroll', () => st.update());
  }
}

/**
 * GSAP + ScrollTrigger, registered once. Wires Lenis scroll events to ScrollTrigger.update and
 * refreshes ScrollTrigger when <main> changes size.
 */
export function loadScrollTrigger(): Promise<{ gsap: Gsap; ScrollTrigger: ScrollTriggerStatic }> {
  scrollTriggerPromise ??= Promise.all([loadGsap(), import('gsap/ScrollTrigger')]).then(([gsap, mod]) => {
    const ScrollTrigger = mod.ScrollTrigger;
    gsap.registerPlugin(ScrollTrigger);
    scrollTrigger = ScrollTrigger;
    wireLenis();
    const main = document.querySelector('main');
    if (main && typeof ResizeObserver !== 'undefined') {
      let first = true;
      let raf = 0;
      new ResizeObserver(() => {
        if (first) {
          first = false;
          return;
        }
        cancelAnimationFrame(raf);
        raf = requestAnimationFrame(() => ScrollTrigger.refresh());
      }).observe(main);
    }
    return { gsap, ScrollTrigger };
  });
  return scrollTriggerPromise;
}

function navOffset(): number {
  const v = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--nav-h'));
  return (Number.isFinite(v) ? v : 56) + 16;
}

const FOCUSABLE = 'a[href], button, input, select, textarea, summary, iframe, [tabindex], [contenteditable="true"]';

function focusTarget(target: HTMLElement): void {
  if (!target.matches(FOCUSABLE)) {
    target.setAttribute('tabindex', '-1');
    target.setAttribute('data-anchor-target', '');
  }
  target.focus({ preventScroll: true });
}

/** Same-page anchor links scroll through Lenis, update the URL and move focus to the target. */
function onAnchorClick(event: MouseEvent): void {
  if (!lenis || event.defaultPrevented || event.button !== 0) return;
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  const link = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>('a[href]') : null;
  if (!link || (link.target && link.target !== '_self') || link.hasAttribute('download')) return;
  const url = new URL(link.href, location.href);
  if (url.origin !== location.origin || url.pathname !== location.pathname || url.search !== location.search) return;
  if (!url.hash || url.hash === '#') return;
  const id = decodeURIComponent(url.hash.slice(1));
  const target = document.getElementById(id);
  if (!target) return;
  event.preventDefault();
  const margin = parseFloat(getComputedStyle(target).scrollMarginTop);
  // Lenis honours scroll-margin-top (set on .section and every [id]); fall back to the nav offset.
  lenis.scrollTo(target, { offset: margin > 0 ? 0 : -navOffset() });
  if (location.hash !== url.hash) history.pushState(null, '', url.hash);
  focusTarget(target);
}

function stopSmoothScroll(): void {
  document.removeEventListener('click', onAnchorClick);
  unwireLenis?.();
  unwireLenis = null;
  lenis?.destroy();
  lenis = null;
}

function idle(): Promise<void> {
  return new Promise((resolve) => {
    if ('requestIdleCallback' in window) requestIdleCallback(() => resolve(), { timeout: 2000 });
    else setTimeout(resolve, 300);
  });
}

let smoothWatched = false;

/** Lenis smooth scroll on (pointer: fine) without reduced motion. Called once by Base. */
export async function initSmoothScroll(): Promise<void> {
  if (!hasDom()) return;
  if (!smoothWatched) {
    smoothWatched = true;
    onReducedMotionChange((reduced) => {
      if (reduced) stopSmoothScroll();
      else void initSmoothScroll();
    });
  }
  const wanted = () => !lenis && !reducedMotion() && window.matchMedia('(pointer: fine)').matches;
  if (!wanted()) return;
  await idle();
  const { default: LenisCtor } = await import('lenis');
  if (!wanted()) return; // state may have changed while loading
  lenis = new LenisCtor({ lerp: 0.12, autoRaf: true, anchors: false });
  wireLenis();
  document.addEventListener('click', onAnchorClick);
}

// Reveals ---------------------------------------------------------------------------------

const tracked = new WeakSet<Element>();
let revealObserver: IntersectionObserver | null = null;

function revealUnit(unit: Element): void {
  const items: HTMLElement[] = [];
  if (unit instanceof HTMLElement && unit.matches('[data-reveal]:not(.is-revealed)')) items.push(unit);
  if (unit.hasAttribute('data-reveal-group')) {
    items.push(...unit.querySelectorAll<HTMLElement>('[data-reveal]:not(.is-revealed)'));
  }
  items.forEach((item, i) => {
    item.style.setProperty(STAGGER_ATTR, String(i));
    item.classList.add('is-revealed');
  });
}

/**
 * Fade-and-rise reveal for [data-reveal] elements, once, when 15% visible. Elements inside a
 * [data-reveal-group] reveal together, staggered by --stagger in document order. Safe to call
 * again for content added later (pass its root).
 */
export function initReveals(root: ParentNode = document): void {
  if (!hasDom()) return;
  document.documentElement.dataset.reveals = 'on';
  watchMotionAttr();
  const els = root.querySelectorAll<HTMLElement>('[data-reveal]:not(.is-revealed)');
  if (!els.length) return;
  if (typeof IntersectionObserver === 'undefined') {
    for (const el of els) el.classList.add('is-revealed');
    return;
  }
  revealObserver ??= new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!meetsThreshold(entry, 0.15)) continue;
        revealObserver?.unobserve(entry.target);
        revealUnit(entry.target);
      }
    },
    { threshold: thresholdList(0.15) },
  );
  for (const el of els) {
    const unit = el.closest('[data-reveal-group]') ?? el;
    if (tracked.has(unit)) continue;
    tracked.add(unit);
    revealObserver.observe(unit);
  }
}

// Controls and announcements ----------------------------------------------------------------

/**
 * WCAG 2.2.2 pause control. Toggles `target`, swaps the label between labels.pause and
 * labels.play, and sets data-state="playing|paused" on the button. The label goes into a
 * [data-label] child if present, else aria-label if the button has one (icon button), else the
 * button text. aria-pressed (= paused) is kept in sync when the button is rendered with an
 * aria-pressed attribute. Returns an unbind function.
 */
export function bindPause(
  button: HTMLButtonElement,
  target: { play(): void; pause(): void; readonly paused: boolean },
  labels: { pause: string; play: string },
): () => void {
  const labelEl = button.querySelector<HTMLElement>('[data-label]');
  const usesPressed = button.hasAttribute('aria-pressed');
  const sync = () => {
    const paused = target.paused;
    const text = paused ? labels.play : labels.pause;
    if (labelEl) {
      labelEl.textContent = text;
      if (button.hasAttribute('aria-label')) button.setAttribute('aria-label', text);
    } else if (button.hasAttribute('aria-label')) {
      button.setAttribute('aria-label', text);
    } else {
      button.textContent = text;
    }
    if (usesPressed) button.setAttribute('aria-pressed', String(paused));
    button.dataset.state = paused ? 'paused' : 'playing';
  };
  const onClick = () => {
    if (target.paused) target.play();
    else target.pause();
    sync();
  };
  button.addEventListener('click', onClick);
  sync();
  return () => button.removeEventListener('click', onClick);
}

interface AnnounceState {
  last: number;
  timer: number;
  pending: string | null;
}
const announceStates = new WeakMap<HTMLElement, AnnounceState>();

function speak(region: HTMLElement, text: string): void {
  if (region.textContent === text) {
    // Re-announce identical text: clear first, set on the next frame.
    region.textContent = '';
    requestAnimationFrame(() => {
      region.textContent = text;
    });
  } else {
    region.textContent = text;
  }
}

/**
 * Write `text` into an aria-live region, at most one message per `minGapMs` (default 2000).
 * Messages arriving inside the gap replace each other; the latest is spoken when the gap ends.
 */
export function announce(region: HTMLElement, text: string, minGapMs = 2000): void {
  let s = announceStates.get(region);
  if (!s) {
    s = { last: -Infinity, timer: 0, pending: null };
    announceStates.set(region, s);
  }
  const state = s;
  const now = performance.now();
  const wait = state.last + minGapMs - now;
  if (wait <= 0 && !state.timer) {
    state.last = now;
    speak(region, text);
    return;
  }
  state.pending = text;
  if (!state.timer) {
    state.timer = window.setTimeout(() => {
      state.timer = 0;
      if (state.pending !== null) {
        state.last = performance.now();
        speak(region, state.pending);
        state.pending = null;
      }
    }, Math.max(0, wait));
  }
}

// Capability ------------------------------------------------------------------------------

let webgl2: boolean | null = null;

/** True when a WebGL2 context can be created (result cached; the probe context is released). */
export function canWebGL2(): boolean {
  if (webgl2 !== null) return webgl2;
  if (!hasDom()) return false;
  try {
    const gl = document.createElement('canvas').getContext('webgl2');
    webgl2 = !!gl;
    gl?.getExtension('WEBGL_lose_context')?.loseContext();
  } catch {
    webgl2 = false;
  }
  return webgl2;
}

/** 0: no WebGL2, saveData or reduced motion; 1: coarse pointer or deviceMemory < 4; 2: desktop. */
export function deviceTier(): 0 | 1 | 2 {
  if (!hasDom()) return 0;
  const nav = navigator as Navigator & { connection?: { saveData?: boolean }; deviceMemory?: number };
  if (reducedMotion() || nav.connection?.saveData) return 0;
  if (!canWebGL2()) return 0;
  if (window.matchMedia('(pointer: coarse)').matches) return 1;
  if (typeof nav.deviceMemory === 'number' && nav.deviceMemory < 4) return 1;
  return 2;
}
