// Mobile download bar behaviour (DESIGN.md 2.4): shown below 768 px after #hero leaves the
// viewport, hidden while #download is in view. Toggles .is-shown + inert on the bar and
// .has-dlbar on <html> (body padding).

import { onReady, onVisible } from '../lib/motion.ts';

let started = false;

export function initMobileBar(): void {
  if (started || typeof document === 'undefined') return;
  started = true;
  onReady(() => {
    const bar = document.querySelector<HTMLElement>('[data-dlbar]');
    const hero = document.getElementById('hero');
    if (!bar || !hero) return;
    const download = document.getElementById('download');
    const mq = window.matchMedia('(width < 768px)');
    let heroVisible = true;
    let downloadVisible = false;

    const update = () => {
      const show = mq.matches && !heroVisible && !downloadVisible;
      bar.classList.toggle('is-shown', show);
      bar.inert = !show;
      document.documentElement.classList.toggle('has-dlbar', show);
    };

    onVisible(hero, (v) => {
      heroVisible = v;
      update();
    });
    if (download) {
      onVisible(download, (v) => {
        downloadVisible = v;
        update();
      });
    }
    mq.addEventListener('change', update);
  });
}
