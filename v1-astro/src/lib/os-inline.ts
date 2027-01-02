// Inline head script (DESIGN.md 2.6, 4.3). Base.astro inlines OS_INLINE_SCRIPT with
//   <script is:inline set:html={OS_INLINE_SCRIPT} />
// before any CSS-dependent paint. It:
//   - replaces `no-js` with `js` on <html>;
//   - sets html[data-os] to windows | android | ios | other (mac, linux, ChromeOS, unknown -> other);
//     order: navigator.userAgentData.platform, then the UA string; Macintosh with
//     maxTouchPoints > 1 is iPadOS -> ios;
//   - sets html[data-motion="reduce"] when prefers-reduced-motion matches;
//   - adds html.no-reveal after 4 s unless motion.ts initReveals() has set html[data-reveals],
//     so [data-reveal] content never stays hidden if the base bundle fails to load.
// Budget: <= 0.7 KB. Keep the rules identical to classifyOS() below (tests compare the two).

import type { VisitorOS } from './release-client.ts';

export const OS_INLINE_SCRIPT =
  "!function(d,n){var c=d.classList;c.remove('no-js');c.add('js');try{" +
  "var s=n.userAgentData&&n.userAgentData.platform||n.userAgent||'';" +
  "d.dataset.os=/android/i.test(s)?'android':/iphone|ipad|ipod|^ios/i.test(s)||/mac/i.test(s)&&n.maxTouchPoints>1?'ios':/windows/i.test(s)?'windows':'other';" +
  "if(matchMedia('(prefers-reduced-motion: reduce)').matches)d.dataset.motion='reduce';" +
  "setTimeout(function(){d.dataset.reveals||c.add('no-reveal')},4e3)" +
  "}catch(e){}}(document.documentElement,navigator)";

/**
 * Same rules as the inline script, as a pure function.
 * `platform` = navigator.userAgentData?.platform ('' when missing), `ua` = navigator.userAgent.
 */
export function classifyOS(platform: string, ua: string, maxTouchPoints: number): VisitorOS {
  const s = platform || ua || '';
  if (/android/i.test(s)) return 'android';
  if (/iphone|ipad|ipod|^ios/i.test(s) || (/mac/i.test(s) && maxTouchPoints > 1)) return 'ios';
  if (/windows/i.test(s)) return 'windows';
  return 'other';
}
