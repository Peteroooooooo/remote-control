// The icon's cursor as a scripted actor (DESIGN.md 1.8, 4.6). Web Animations API only (no GSAP),
// transforms and opacity only, aria-hidden, pointer-events: none, never focusable.
// No DOM access at module top level.

/** The icon's own cursor path: white fill, --ink stroke 12 (path units), round joins. */
export const CURSOR_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="-8 -8 90 122" aria-hidden="true" focusable="false">' +
  '<path d="M0 0 L0 92 L24 70 L40 106 L58 98 L42 63 L74 63 Z" fill="#ffffff" stroke="#0b1a36" stroke-width="12" stroke-linejoin="round"/>' +
  '</svg>';

// viewBox geometry: the hotspot (path 0,0) sits 8 units from the top-left; the box is 90 x 122.
const VB_PAD = 8;
const VB_W = 90;
const VB_H = 122;

const EASE_UI = 'cubic-bezier(.2, .8, .2, 1)';
const PRESS_MS = 90;
const DBL_GAP_MS = 70;
const FADE_MS = 150;
const REACT_MS = 60; // cause, then effect: onPress fires 60 ms after the press starts
const OVERSHOOT_PX = 3;

/** Fitts travel time: 300 + 120 × log2(distance / targetWidth + 1) ms. */
export function fittsMs(distancePx: number, targetWidthPx: number): number {
  const w = targetWidthPx > 0 ? targetWidthPx : 1;
  return 300 + 120 * Math.log2(Math.max(0, distancePx) / w + 1);
}

export interface CursorActor {
  readonly el: SVGSVGElement;
  /** Container-relative px of the cursor tip, no animation. */
  place(x: number, y: number): void;
  /** Travel on a slight arc with a 3 px overshoot. Duration defaults to fittsMs(d, targetWidth ?? 40). */
  moveTo(x: number, y: number, opts?: { targetWidth?: number; durationMs?: number }): Promise<void>;
  /** 90 ms scale to 0.92. */
  press(): Promise<void>;
  release(): Promise<void>;
  click(): Promise<void>;
  /** press/release × 2 with a 70 ms gap. */
  dblclick(): Promise<void>;
  show(): Promise<void>;
  /** 150 ms fade. */
  hide(): Promise<void>;
  /** Stop running animations where they are (yield). Pending promises resolve. */
  cancel(): void;
  destroy(): void;
}

/** Minimum-jerk position profile: smooth start and stop, like a hand. */
function minJerk(u: number): number {
  return u * u * u * (10 - 15 * u + 6 * u * u);
}

function smoothstep(u: number): number {
  return u * u * (3 - 2 * u);
}

function arcFrames(x0: number, y0: number, x1: number, y1: number): Keyframe[] {
  const dx = x1 - x0;
  const dy = y1 - y0;
  const d = Math.hypot(dx, dy);
  const ux = dx / d;
  const uy = dy / d;
  // Bow the path to one side (upwards where possible) by up to 40 px.
  let px = -uy;
  let py = ux;
  if (py > 0) {
    px = -px;
    py = -py;
  }
  const bend = Math.min(40, d * 0.12);
  const cx = (x0 + x1) / 2 + px * bend;
  const cy = (y0 + y1) / 2 + py * bend;
  const ox = x1 + ux * OVERSHOOT_PX;
  const oy = y1 + uy * OVERSHOOT_PX;
  const travelEnd = 0.86;
  const frames: Keyframe[] = [];
  const steps = 20;
  for (let i = 0; i <= steps; i++) {
    const u = i / steps;
    const q = minJerk(u);
    const a = (1 - q) * (1 - q);
    const b = 2 * (1 - q) * q;
    const c = q * q;
    frames.push({
      translate: `${a * x0 + b * cx + c * ox}px ${a * y0 + b * cy + c * oy}px`,
      offset: u * travelEnd,
    });
  }
  const settle = 4;
  for (let i = 1; i <= settle; i++) {
    const r = smoothstep(i / settle);
    frames.push({
      translate: `${ox + (x1 - ox) * r}px ${oy + (y1 - oy) * r}px`,
      offset: travelEnd + (1 - travelEnd) * (i / settle),
    });
  }
  return frames;
}

export function createCursor(
  container: HTMLElement,
  opts: { size?: number; onPress?: (x: number, y: number) => void } = {},
): CursorActor {
  const size = opts.size ?? 22; // rendered height in px
  const s = size / VB_H;
  const pad = VB_PAD * s;

  const tpl = document.createElement('template');
  tpl.innerHTML = CURSOR_SVG;
  const el = tpl.content.firstElementChild as SVGSVGElement;
  el.setAttribute('class', 'rc-cursor');
  el.style.cssText =
    `position:absolute;left:${-pad}px;top:${-pad}px;width:${VB_W * s}px;height:${size}px;` +
    `pointer-events:none;opacity:0;z-index:10;transform-origin:${pad}px ${pad}px;` +
    'translate:0px 0px;scale:1;will-change:translate,scale,opacity;' +
    'filter:drop-shadow(0 1px 2px rgb(0 0 0 / .45));';

  if (getComputedStyle(container).position === 'static') container.style.position = 'relative';
  container.append(el);

  let x = 0;
  let y = 0;
  let move: Animation | null = null;
  const running = new Set<Animation>();
  const timers = new Set<number>();

  const readTranslate = () => {
    // Serialised as "Xpx Ypx", or "Xpx" when Y is 0, or "none".
    const m = /(-?[\d.]+(?:e-?\d+)?)px(?:\s+(-?[\d.]+(?:e-?\d+)?)px)?/.exec(el.style.translate);
    if (m) {
      x = parseFloat(m[1]);
      y = m[2] ? parseFloat(m[2]) : 0;
    } else if (el.style.translate === 'none') {
      x = 0;
      y = 0;
    }
  };

  const settle = (anim: Animation, commit: () => void): Promise<void> => {
    running.add(anim);
    return anim.finished.then(
      () => {
        running.delete(anim);
        commit();
        anim.cancel();
      },
      () => {
        running.delete(anim); // cancelled: resolve quietly
      },
    );
  };

  const setTranslate = (nx: number, ny: number) => {
    x = nx;
    y = ny;
    el.style.translate = `${nx}px ${ny}px`;
  };

  const animateScale = (to: number, duration: number): Promise<void> => {
    const from = el.style.scale || '1';
    const anim = el.animate([{ scale: from }, { scale: String(to) }], { duration, easing: EASE_UI, fill: 'forwards' });
    return settle(anim, () => {
      el.style.scale = String(to);
    });
  };

  const animateOpacity = (to: number): Promise<void> => {
    const from = el.style.opacity || '0';
    const anim = el.animate([{ opacity: from }, { opacity: String(to) }], {
      duration: FADE_MS,
      easing: EASE_UI,
      fill: 'forwards',
    });
    return settle(anim, () => {
      el.style.opacity = String(to);
    });
  };

  const actor: CursorActor = {
    el,
    place(nx, ny) {
      setTranslate(nx, ny);
    },
    moveTo(nx, ny, o = {}) {
      if (move) {
        // A new move starts from wherever the previous one is now.
        try {
          move.commitStyles();
        } catch {
          /* element not rendered */
        }
        move.cancel();
        running.delete(move);
        move = null;
        readTranslate();
      }
      const d = Math.hypot(nx - x, ny - y);
      if (d < 0.5) {
        setTranslate(nx, ny);
        return Promise.resolve();
      }
      const duration = o.durationMs ?? fittsMs(d, o.targetWidth ?? 40);
      const anim = el.animate(arcFrames(x, y, nx, ny), { duration, easing: 'linear', fill: 'forwards' });
      move = anim;
      return settle(anim, () => setTranslate(nx, ny)).then(() => {
        if (move === anim) move = null;
      });
    },
    press() {
      if (opts.onPress) {
        const px = x;
        const py = y;
        const t = window.setTimeout(() => {
          timers.delete(t);
          opts.onPress?.(px, py);
        }, REACT_MS);
        timers.add(t);
      }
      return animateScale(0.92, PRESS_MS);
    },
    release() {
      return animateScale(1, PRESS_MS);
    },
    async click() {
      await actor.press();
      await actor.release();
    },
    async dblclick() {
      await actor.press();
      await animateScale(1, DBL_GAP_MS);
      await actor.press();
      await actor.release();
    },
    show() {
      return animateOpacity(1);
    },
    hide() {
      return animateOpacity(0);
    },
    cancel() {
      for (const t of timers) clearTimeout(t);
      timers.clear();
      for (const anim of running) {
        try {
          anim.commitStyles(); // keep the cursor where it is
        } catch {
          /* element not rendered */
        }
        anim.cancel();
      }
      running.clear();
      move = null;
      readTranslate();
    },
    destroy() {
      actor.cancel();
      el.remove();
    },
  };
  return actor;
}
