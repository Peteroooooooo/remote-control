// Nav behaviour (DESIGN.md 2.2): scroll hairline, current-section underline, compact download
// button visibility, menu sheet closing, language switch keeping the hash. Imported once by
// Nav.astro; every step guards for missing elements.

import { onReady, onVisible } from '../lib/motion.ts';

let started = false;

function scrollHairline(nav: HTMLElement): void {
  let queued = false;
  const update = () => {
    queued = false;
    nav.classList.toggle('is-scrolled', window.scrollY > 8);
  };
  window.addEventListener(
    'scroll',
    () => {
      if (queued) return;
      queued = true;
      requestAnimationFrame(update);
    },
    { passive: true },
  );
  update();
}

function currentSection(nav: HTMLElement): void {
  const links = [...nav.querySelectorAll<HTMLAnchorElement>('[data-nav-link]')];
  const ids = [...new Set(links.map((a) => a.dataset.navLink ?? ''))];
  const visible = new Set<string>();
  const mark = () => {
    // The last visible section in document order wins (the band is thin, so this is rare).
    const current = ids.filter((id) => visible.has(id)).pop() ?? null;
    for (const a of links) {
      if (a.dataset.navLink === current) a.setAttribute('aria-current', 'true');
      else a.removeAttribute('aria-current');
    }
  };
  for (const id of ids) {
    const section = document.getElementById(id);
    if (!section) continue;
    onVisible(
      section,
      (v) => {
        if (v) visible.add(id);
        else visible.delete(id);
        mark();
      },
      { rootMargin: '-45% 0px -50% 0px' },
    );
  }
}

function compactCta(nav: HTMLElement): void {
  const box = nav.querySelector<HTMLElement>('[data-nav-cta]');
  if (!box) return;
  const heroCta = document.querySelector('#hero [data-cta]');
  if (!heroCta) {
    box.classList.add('is-shown');
    return;
  }
  // Hidden while the hero CTA is in view; the nav bar covers the top 56 px.
  onVisible(heroCta, (v) => box.classList.toggle('is-shown', !v), { rootMargin: '-56px 0px 0px 0px' });
}

function menu(nav: HTMLElement): void {
  const details = nav.querySelector<HTMLDetailsElement>('[data-nav-menu]');
  if (!details) return;
  const close = (focusSummary: boolean) => {
    if (!details.open) return;
    details.open = false;
    if (focusSummary) details.querySelector('summary')?.focus();
  };
  details.addEventListener('click', (e) => {
    if (e.target instanceof Element && e.target.closest('a')) close(false);
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && details.open) close(true);
  });
  document.addEventListener('click', (e) => {
    if (details.open && e.target instanceof Node && !details.contains(e.target)) close(false);
  });
  // The sheet only exists below 1024 px; close it when the layout changes.
  window.matchMedia('(width >= 1024px)').addEventListener('change', () => close(false));
}

function langSwitch(nav: HTMLElement): void {
  const link = nav.querySelector<HTMLAnchorElement>('[data-nav-lang]');
  if (!link) return;
  link.addEventListener('click', () => {
    const hash = window.location.hash;
    if (hash) link.href = link.href.replace(/#.*$/, '') + hash;
  });
}

export function initNav(): void {
  if (started || typeof document === 'undefined') return;
  started = true;
  onReady(() => {
    const nav = document.querySelector<HTMLElement>('[data-nav]');
    if (!nav) return;
    scrollHairline(nav);
    currentSection(nav);
    compactCta(nav);
    menu(nav);
    langSwitch(nav);
  });
}
