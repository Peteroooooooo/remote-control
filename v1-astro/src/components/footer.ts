// Footer cursor (DESIGN.md 2.5): when the footer mark enters view, the icon's cursor slides from
// 40 px up-left to its rest position (CSS transition on .is-arrived). Reduced motion: CSS keeps
// it at rest, so nothing to do.

import { onReady, onVisible } from '../lib/motion.ts';

let started = false;

export function initFooter(): void {
  if (started || typeof document === 'undefined') return;
  started = true;
  onReady(() => {
    const mark = document.querySelector('[data-footer-mark]');
    const cursor = mark?.querySelector('[data-footer-cursor]');
    if (!mark || !cursor) return;
    onVisible(mark, (v) => v && cursor.classList.add('is-arrived'), { threshold: 0.6, once: true });
  });
}
