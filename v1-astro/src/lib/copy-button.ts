// Global copy-to-clipboard handler (DESIGN.md 4.7), initialised once by Base.
//
//   <button type="button" data-copy="ghcr.io/peteroooooooo/rc-relay:latest">…</button>
//   <button type="button" data-copy="#compose-yaml">…</button>   (copies that element's textContent)
//
// While the "copied" state lasts (1.2 s) the button carries data-copied, and a descendant with
// [data-copy-label] shows shared.copied. The result is announced through one polite live region.

import type { Lang } from './i18n.ts';
import { shared } from './ui-copy.ts';

const FEEDBACK_MS = 1200;
let bound = false;
let live: HTMLElement | null = null;
const timers = new WeakMap<HTMLElement, number>();

function liveRegion(): HTMLElement {
  if (live?.isConnected) return live;
  live = document.createElement('div');
  live.className = 'visually-hidden';
  live.setAttribute('aria-live', 'polite');
  live.setAttribute('data-copy-live', '');
  document.body.append(live);
  return live;
}

function selectContents(el: Element): void {
  const sel = window.getSelection();
  if (!sel) return;
  const range = document.createRange();
  range.selectNodeContents(el);
  sel.removeAllRanges();
  sel.addRange(range);
}

function legacyCopy(text: string, source: Element | null): boolean {
  let ok = false;
  if (source) {
    selectContents(source);
    try {
      ok = document.execCommand('copy');
    } catch {
      ok = false;
    }
    // Leave the selection in place on failure so the visitor can press Ctrl+C.
    if (ok) window.getSelection()?.removeAllRanges();
    return ok;
  }
  const active = document.activeElement as HTMLElement | null;
  const ta = document.createElement('textarea');
  ta.value = text;
  ta.setAttribute('readonly', '');
  ta.setAttribute('aria-hidden', 'true');
  ta.style.cssText = 'position:fixed;top:0;left:0;opacity:0;pointer-events:none';
  document.body.append(ta);
  ta.select();
  try {
    ok = document.execCommand('copy');
  } catch {
    ok = false;
  }
  ta.remove();
  active?.focus({ preventScroll: true });
  return ok;
}

async function copyText(text: string, source: Element | null): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* permission denied or insecure context: fall through */
  }
  return legacyCopy(text, source);
}

function feedback(button: HTMLElement, copiedText: string): void {
  const label = button.querySelector<HTMLElement>('[data-copy-label]');
  const prev = timers.get(button);
  if (prev !== undefined) {
    clearTimeout(prev);
  } else if (label) {
    label.dataset.copyOriginal = label.textContent ?? '';
  }
  button.setAttribute('data-copied', '');
  if (label) label.textContent = copiedText;

  const region = liveRegion();
  region.textContent = '';
  requestAnimationFrame(() => {
    region.textContent = copiedText;
  });

  timers.set(
    button,
    window.setTimeout(() => {
      timers.delete(button);
      button.removeAttribute('data-copied');
      if (label && label.dataset.copyOriginal !== undefined) {
        label.textContent = label.dataset.copyOriginal;
        delete label.dataset.copyOriginal;
      }
    }, FEEDBACK_MS),
  );
}

/** Delegated click handler for every [data-copy] element on the page. Idempotent. */
export function initCopyButtons(lang: Lang): void {
  if (bound || typeof document === 'undefined') return;
  bound = true;
  const copiedText = shared[lang].copied;
  document.addEventListener('click', (event) => {
    const target = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-copy]') : null;
    if (!target) return;
    const spec = target.dataset.copy ?? '';
    let text = spec;
    let source: Element | null = null;
    if (spec.startsWith('#')) {
      source = document.getElementById(spec.slice(1));
      if (!source) return;
      text = source.textContent ?? '';
    }
    if (!text) return;
    if (target instanceof HTMLAnchorElement) event.preventDefault();
    void copyText(text, source).then((ok) => {
      if (ok) feedback(target, copiedText);
    });
  });
}
