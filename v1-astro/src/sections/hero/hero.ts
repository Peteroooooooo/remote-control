// Hero arrival choreography (DESIGN.md 3.1).
// Sequence runs once when the hero is >= 50% visible and 600 ms after load (via requestIdleCallback).
// Uses GSAP timeline for FLIP arrival, macroblock lattice reveal, badge dock, control banner
// slide/fold, agent terminal typewriter, packet transfer dot, and exit chip pop.
import { createCursor, type CursorActor } from '../../lib/cursor.ts';
import {
  EASE,
  DUR,
  announce,
  loadGsap,
  onReducedMotionChange,
  onReady,
  onVisible,
  reducedMotion,
} from '../../lib/motion.ts';

type Gsap = typeof import('gsap').gsap;

// Deterministic hash for macroblock reveal order over 16x16 CSS-px cells.
function blockOrder(cols: number, rows: number): number[] {
  const total = cols * rows;
  const arr = Array.from({ length: total }, (_, i) => i);
  arr.sort((a, b) => {
    const ha = ((a * 2654435761) >>> 0) % 65536;
    const hb = ((b * 2654435761) >>> 0) % 65536;
    return ha - hb;
  });
  return arr;
}

function drawMacroblocks(canvas: HTMLCanvasElement, w: number, h: number): { cols: number; rows: number; cell: number; order: number[] } {
  const cell = 16;
  const cols = Math.max(1, Math.ceil(w / cell));
  const rows = Math.max(1, Math.ceil(h / cell));
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  const ctx = canvas.getContext('2d');
  if (ctx) {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    // Sky (#7db8ff -> hsl ~213, 100%, 75%) and cobalt (#2563c9 -> hsl ~217, 69%, 47%) with +-8% lightness noise
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const idx = r * cols + c;
        const hash = ((idx * 1103515245 + 12345) >>> 16) & 0xff;
        const isSky = (hash & 1) === 0;
        const delta = (((hash >> 1) % 17) - 8); // -8..+8
        const hDeg = isSky ? 213 : 217;
        const sPct = isSky ? 92 : 68;
        const lPct = (isSky ? 72 : 44) + delta;
        ctx.fillStyle = `hsl(${hDeg} ${sPct}% ${lPct}%)`;
        ctx.fillRect(c * cell, r * cell, cell, cell);
      }
    }
  }
  return { cols, rows, cell, order: blockOrder(cols, rows) };
}

function setBannerClock(el: HTMLElement | null, sec: number): void {
  if (!el) return;
  const s = Math.max(0, Math.floor(sec));
  const mm = String(Math.floor(s / 60)).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  el.textContent = `${mm}:${ss}`;
}

export function initHero(): void {
  const hero = document.getElementById('hero');
  if (!hero) return;

  const stage = hero.querySelector<HTMLElement>('[data-hero-stage]');
  const front = hero.querySelector<HTMLElement>('[data-hero-front]');
  const frontInner = hero.querySelector<HTMLElement>('[data-hero-front-inner]');
  const back = hero.querySelector<HTMLElement>('[data-hero-back]');
  const backInner = hero.querySelector<HTMLElement>('[data-hero-back-inner]');
  const remote = hero.querySelector<HTMLElement>('[data-hero-remote]');
  const lobby = hero.querySelector<HTMLElement>('[data-hero-lobby]');
  const targetRow = hero.querySelector<HTMLElement>('[data-hero-target]');
  const blocksCanvas = hero.querySelector<HTMLCanvasElement>('[data-hero-blocks]');
  const badge = hero.querySelector<HTMLElement>('[data-hero-badge]');
  const banner = hero.querySelector<HTMLElement>('[data-hero-banner]');
  const bannerTimer = hero.querySelector<HTMLElement>('[data-hero-timer]');
  const term = hero.querySelector<HTMLElement>('[data-hero-term]');
  const termCmd = hero.querySelector<HTMLElement>('[data-hero-cmd]');
  const termCaret = hero.querySelector<HTMLElement>('[data-hero-caret]');
  const termOuts = [...hero.querySelectorAll<HTMLElement>('[data-hero-out]')];
  const exitChip = hero.querySelector<HTMLElement>('[data-hero-exit]');
  const packetDot = hero.querySelector<HTMLElement>('[data-hero-packet]');
  const ctrlBtn = hero.querySelector<HTMLButtonElement>('[data-hero-ctl]');
  const ctrlLabel = ctrlBtn?.querySelector<HTMLElement>('[data-label]');
  const live = hero.querySelector<HTMLElement>('[data-hero-live]');

  if (!stage || !front || !frontInner || !remote || !term || !termCmd || !exitChip) return;

  const fullCmd = termCmd.dataset.cmd ?? termCmd.textContent ?? '';
  const lblPause = ctrlBtn?.dataset.labelPause ?? 'Pause';
  const lblResume = ctrlBtn?.dataset.labelResume ?? 'Resume';
  const lblReplay = ctrlBtn?.dataset.labelReplay ?? 'Replay';
  const msgArrived = live?.dataset.arrived ?? '';
  const msgDone = live?.dataset.done ?? '';

  // Compute deterministic typing schedule: ~32 ms +-12 ms per char (~2000 ms total).
  const charTimes: number[] = [];
  let acc = 0;
  for (let i = 0; i < fullCmd.length; i++) {
    const jitter = (((i * 37 + 13) % 25) - 12); // -12..+12 ms
    acc += Math.max(16, 32 + jitter);
    charTimes.push(acc);
  }
  const typeDurMs = Math.max(1200, acc);
  const typeEndSec = 3.3 + typeDurMs / 1000;

  let tl: gsap.core.Timeline | null = null;
  let gsapInst: Gsap | null = null;
  let cursor: CursorActor | null = null;
  let rippleEl: HTMLElement | null = null;
  let started = false;
  let finished = false;
  let paused = false;
  let yielded = false;
  let heroVisible = true;
  let idleHandle = 0;
  let delayTimer = 0;
  let resizeRaf = 0;
  let blockMeta: { cols: number; rows: number; cell: number; order: number[] } | null = null;
  let clearedCount = 0;
  let announcedArrived = false;
  let announcedDone = false;

  const isTouchMode = () =>
    typeof window.matchMedia === 'function' && window.matchMedia('(pointer: coarse)').matches;
  const isCompactBack = () => window.innerWidth < 768;

  // Cached FLIP geometry (read once before timeline or on idle resize).
  interface Rects {
    stageW: number;
    stageH: number;
    frontInnerX: number;
    frontInnerY: number;
    frontInnerW: number;
    frontInnerH: number;
    backTx: number;
    backTy: number;
    backScale: number;
    cursorRestX: number;
    cursorRestY: number;
    targetX: number;
    targetY: number;
    targetW: number;
    packetStartX: number;
    packetStartY: number;
    packetEndX: number;
    packetEndY: number;
  }

  let rects: Rects | null = null;

  function measureRects(): Rects {
    const stR = stage!.getBoundingClientRect();
    const fiR = frontInner!.getBoundingClientRect();
    const frR = front!.getBoundingClientRect();
    const rowR = targetRow ? targetRow.getBoundingClientRect() : fiR;
    const termR = term!.getBoundingClientRect();

    let backTx = 0;
    let backTy = 0;
    let backScale = 1;
    if (backInner && !isCompactBack() && getComputedStyle(backInner).display !== 'none') {
      const biR = backInner.getBoundingClientRect();
      if (biR.width > 10 && fiR.width > 10) {
        backScale = biR.width / fiR.width;
        backTx = biR.left - fiR.left;
        backTy = biR.top - fiR.top;
      }
    }

    // Cursor rest position: 80% of front width, 8% above front top edge (relative to stage).
    const cursorRestX = frR.left - stR.left + frR.width * 0.8;
    const cursorRestY = frR.top - stR.top - frR.height * 0.08;

    const targetX = rowR.left - stR.left + rowR.width * 0.52;
    const targetY = rowR.top - stR.top + rowR.height * 0.5;
    const targetW = Math.max(40, rowR.width);

    const packetStartX = fiR.left - stR.left + fiR.width * 0.25;
    const packetStartY = fiR.top - stR.top + fiR.height * 0.72;
    const packetEndX = termR.left - stR.left + Math.min(180, termR.width * 0.45);
    const packetEndY = termR.top - stR.top + 38;

    return {
      stageW: stR.width,
      stageH: stR.height,
      frontInnerX: fiR.left - stR.left,
      frontInnerY: fiR.top - stR.top,
      frontInnerW: fiR.width,
      frontInnerH: fiR.height,
      backTx,
      backTy,
      backScale,
      cursorRestX,
      cursorRestY,
      targetX,
      targetY,
      targetW,
      packetStartX,
      packetStartY,
      packetEndX,
      packetEndY,
    };
  }

  function syncCtlBtn(): void {
    if (!ctrlBtn) return;
    const iconName = finished ? 'replay' : paused ? 'play' : 'pause';
    const text = finished ? lblReplay : paused ? lblResume : lblPause;
    ctrlBtn.dataset.mode = iconName;
    if (ctrlLabel) ctrlLabel.textContent = text;
    else ctrlBtn.textContent = text;
    ctrlBtn.setAttribute('aria-pressed', String(!finished && paused));
  }

  function clearBlocksAll(): void {
    if (!blocksCanvas) return;
    const ctx = blocksCanvas.getContext('2d');
    if (ctx) ctx.clearRect(0, 0, blocksCanvas.width, blocksCanvas.height);
    blocksCanvas.style.opacity = '0';
    clearedCount = blockMeta?.order.length ?? 0;
  }

  function setBlocksProgress(p: number): void {
    if (!blocksCanvas || !blockMeta) return;
    const ctx = blocksCanvas.getContext('2d');
    if (!ctx) return;
    const { cell, order } = blockMeta;
    const target = Math.floor(Math.max(0, Math.min(1, p)) * order.length);
    if (target < clearedCount) {
      // Seeking backwards (e.g. replay) — redraw full lattice first
      drawMacroblocks(blocksCanvas, rects?.frontInnerW ?? 500, rects?.frontInnerH ?? 326);
      clearedCount = 0;
    }
    const cols = blockMeta.cols;
    for (let i = clearedCount; i < target; i++) {
      const idx = order[i];
      const r = Math.floor(idx / cols);
      const c = idx % cols;
      ctx.clearRect(c * cell, r * cell, cell, cell);
    }
    clearedCount = target;
    blocksCanvas.style.opacity = target >= order.length ? '0' : '1';
  }

  function triggerTapRipple(x: number, y: number): void {
    if (!stage) return;
    if (!rippleEl) {
      rippleEl = document.createElement('span');
      rippleEl.className = 'hero__ripple';
      rippleEl.setAttribute('aria-hidden', 'true');
      stage.append(rippleEl);
    }
    rippleEl.style.left = `${x}px`;
    rippleEl.style.top = `${y}px`;
    rippleEl.classList.remove('is-active');
    void rippleEl.offsetWidth;
    rippleEl.classList.add('is-active');
  }

  function applyEndState(fadeCursor = false): void {
    cursor?.cancel();
    if (cursor) {
      if (fadeCursor) void cursor.hide();
      else cursor.el.style.opacity = '0';
    }
    if (tl) {
      tl.pause();
      tl.progress(1, true);
    }
    hero!.classList.add('is-end');
    targetRow?.classList.remove('is-pressed');
    if (back) back.style.opacity = isCompactBack() ? '0' : '0.4';
    if (lobby) lobby.style.opacity = '0';
    remote!.style.zIndex = '4';
    remote!.style.opacity = '1';
    remote!.style.transform = 'translate3d(0, 0, 0) scale(1)';
    remote!.style.filter = 'blur(0px)';
    clearBlocksAll();
    if (badge) {
      badge.style.opacity = '1';
      badge.style.transform = 'translate3d(0, 0, 0) scale(1)';
    }
    if (banner) {
      banner.dataset.state = 'folded';
      banner.style.opacity = '1';
      banner.style.transform = 'translate3d(0, 0, 0)';
    }
    setBannerClock(bannerTimer, 2);
    term!.style.opacity = '1';
    term!.style.transform = 'translate3d(0, 0, 0)';
    term!.style.pointerEvents = 'auto';
    termCmd!.textContent = fullCmd;
    if (termCaret) termCaret.style.opacity = '0';
    for (const out of termOuts) out.style.opacity = '1';
    exitChip!.style.opacity = '1';
    exitChip!.style.transform = 'scale(1)';
    if (packetDot) packetDot.style.opacity = '0';
    finished = true;
    paused = false;
    syncCtlBtn();
  }

  function applyRestState(): void {
    cursor?.cancel();
    if (cursor) cursor.el.style.opacity = '0';
    hero!.classList.remove('is-end');
    targetRow?.classList.remove('is-pressed');
    if (back) back.style.opacity = '1';
    if (lobby) lobby.style.opacity = '1';
    if (rects && !isCompactBack() && rects.backScale < 1) {
      remote!.style.zIndex = '1';
      remote!.style.opacity = '1';
      remote!.style.transform = `translate3d(${rects.backTx}px, ${rects.backTy}px, 0) scale(${rects.backScale})`;
      remote!.style.filter = 'blur(6px)';
    } else {
      remote!.style.zIndex = '1';
      remote!.style.opacity = '0';
      remote!.style.transform = 'translate3d(0, 0, 0) scale(0.92)';
      remote!.style.filter = 'blur(6px)';
    }
    if (blocksCanvas && rects) {
      blockMeta = drawMacroblocks(blocksCanvas, rects.frontInnerW, rects.frontInnerH);
      clearedCount = 0;
      blocksCanvas.style.opacity = '0';
    }
    if (badge) {
      badge.style.opacity = '0';
      badge.style.transform = 'translate3d(0, -8px, 0) scale(0.92)';
    }
    if (banner) {
      banner.dataset.state = 'hidden';
      banner.style.opacity = '0';
      banner.style.transform = 'translate3d(0, -100%, 0)';
    }
    setBannerClock(bannerTimer, 1);
    term!.style.opacity = '0';
    term!.style.transform = 'translate3d(0, 12px, 0)';
    term!.style.pointerEvents = 'none';
    termCmd!.textContent = '';
    if (termCaret) termCaret.style.opacity = '1';
    for (const out of termOuts) out.style.opacity = '0';
    exitChip!.style.opacity = '0';
    exitChip!.style.transform = 'scale(0.84)';
    if (packetDot) packetDot.style.opacity = '0';
    finished = false;
    paused = false;
    announcedArrived = false;
    announcedDone = false;
    syncCtlBtn();
  }

  function buildAndPlay(gsap: Gsap): void {
    tl?.kill();
    tl = null;
    rects = measureRects();
    applyRestState();

    // Ensure cursor actor exists on fine pointer devices
    if (!isTouchMode()) {
      if (!cursor) {
        cursor = createCursor(stage!, {
          size: 22,
          onPress: () => {
            targetRow?.classList.add('is-pressed');
            window.setTimeout(() => targetRow?.classList.remove('is-pressed'), 80);
          },
        });
      }
      cursor.place(rects.cursorRestX, rects.cursorRestY);
    }

    const timeline = gsap.timeline({
      onComplete: () => {
        finished = true;
        paused = false;
        syncCtlBtn();
      },
    });
    tl = timeline;

    const r = rects;
    const fitts = 700; // ~150 -> ~850 ms travel

    // t = 0: cursor fades in (or touch ready)
    if (!isTouchMode() && cursor) {
      timeline.call(() => {
        if (!paused && !yielded) void cursor?.show();
      }, [], 0);
      // t = 0.15 -> 0.85: move to target row
      timeline.call(() => {
        if (!paused && !yielded) void cursor?.moveTo(r.targetX, r.targetY, { targetWidth: r.targetW, durationMs: fitts });
      }, [], 0.15);
      // t = 0.90: double-click (two 90 ms presses at 900 and 1060 ms)
      timeline.call(() => {
        if (!paused && !yielded) void cursor?.dblclick();
      }, [], 0.90);
      // t = 1.20: cursor fades out (150 ms)
      timeline.call(() => {
        if (!paused && !yielded) void cursor?.hide();
      }, [], 1.20);
    } else {
      // Touch: double-tap white ripple at target row
      timeline.call(() => {
        if (!paused && !yielded) {
          targetRow?.classList.add('is-pressed');
          triggerTapRipple(r.targetX, r.targetY);
        }
      }, [], 0.90);
      timeline.call(() => targetRow?.classList.remove('is-pressed'), [], 0.99);
      timeline.call(() => {
        if (!paused && !yielded) {
          targetRow?.classList.add('is-pressed');
          triggerTapRipple(r.targetX, r.targetY);
        }
      }, [], 1.06);
      timeline.call(() => targetRow?.classList.remove('is-pressed'), [], 1.15);
    }

    // t = 1.20: FLIP arrival (700 ms, --ease-spring) + back screen dims to 0.4 + blur 6 -> 0
    timeline.call(() => {
      remote!.style.zIndex = '4';
    }, [], 1.20);

    if (back && !isCompactBack()) {
      timeline.to(back, { opacity: 0.4, duration: DUR.arrive / 1000, ease: EASE.ui }, 1.20);
    }
    if (lobby) {
      timeline.to(lobby, { opacity: 0, duration: 0.35, ease: EASE.ui }, 1.35);
    }
    if (rects && !isCompactBack() && rects.backScale < 1) {
      timeline.fromTo(
        remote!,
        { x: r.backTx, y: r.backTy, scale: r.backScale, opacity: 1, filter: 'blur(6px)' },
        { x: 0, y: 0, scale: 1, opacity: 1, filter: 'blur(0px)', duration: DUR.arrive / 1000, ease: EASE.spring },
        1.20,
      );
    } else {
      timeline.fromTo(
        remote!,
        { x: 0, y: 0, scale: 0.92, opacity: 0, filter: 'blur(6px)' },
        { x: 0, y: 0, scale: 1, opacity: 1, filter: 'blur(0px)', duration: DUR.arrive / 1000, ease: EASE.spring },
        1.20,
      );
    }

    // t = 1.90 -> 2.14: 16x16 macroblock lattice reveal (240 ms)
    const blockState = { p: 0 };
    timeline.call(() => {
      if (blocksCanvas) blocksCanvas.style.opacity = '1';
    }, [], 1.90);
    timeline.to(
      blockState,
      {
        p: 1,
        duration: 0.24,
        ease: 'none',
        onUpdate: () => setBlocksProgress(blockState.p),
      },
      1.90,
    );

    // t = 2.14: viewer badge docks top-right (280 ms spring) + aria-live
    if (badge) {
      timeline.to(
        badge,
        { opacity: 1, y: 0, scale: 1, duration: 0.28, ease: EASE.spring },
        2.14,
      );
    }
    timeline.call(() => {
      if (!announcedArrived && live && msgArrived) {
        announcedArrived = true;
        announce(live, msgArrived);
      }
    }, [], 2.14);

    // t = 2.30: control banner slides down (220 ms) and counts 00:01 -> 00:02; folds at 3.70 s
    if (banner) {
      timeline.call(() => {
        banner.dataset.state = 'open';
        setBannerClock(bannerTimer, 1);
      }, [], 2.30);
      timeline.to(banner, { opacity: 1, y: 0, duration: 0.22, ease: EASE.ui }, 2.30);
      timeline.call(() => setBannerClock(bannerTimer, 2), [], 3.30);
      timeline.call(() => {
        banner.dataset.state = 'folded';
      }, [], 3.70);
    }

    // t = 3.00: terminal card enters (280 ms)
    timeline.to(term!, { opacity: 1, y: 0, pointerEvents: 'auto', duration: 0.28, ease: EASE.ui }, 3.00);

    // t = 3.30 -> typeEndSec: typewriter
    const typeState = { ms: 0 };
    timeline.to(
      typeState,
      {
        ms: typeDurMs,
        duration: typeDurMs / 1000,
        ease: 'none',
        onUpdate: () => {
          let count = 0;
          while (count < charTimes.length && charTimes[count] <= typeState.ms) count++;
          termCmd!.textContent = fullCmd.slice(0, count);
        },
      },
      3.30,
    );
    if (termCaret) {
      timeline.to(termCaret, { opacity: 0, duration: 0.12 }, typeEndSec + 0.08);
    }

    // ~5.40 (typeEndSec + 0.10): sky packet dot travels from remote desktop to terminal (400 ms linear)
    const dotStart = Math.max(5.35, typeEndSec + 0.05);
    if (packetDot) {
      timeline.set(packetDot, { x: r.packetStartX, y: r.packetStartY, opacity: 1 }, dotStart);
      timeline.to(
        packetDot,
        { x: r.packetEndX, y: r.packetEndY, duration: 0.4, ease: 'none' },
        dotStart,
      );
      timeline.to(packetDot, { opacity: 0, duration: 0.08 }, dotStart + 0.36);
    }

    // Output lines print 60 ms apart after packet arrives
    const outStart = dotStart + 0.40;
    termOuts.forEach((line, idx) => {
      timeline.to(line, { opacity: 1, duration: 0.12, ease: EASE.ui }, outStart + idx * 0.06);
    });

    // ~5.60 / outStart + 0.16: exit 0 chip pops (180 ms spring) + aria-live
    const exitAt = outStart + Math.max(1, termOuts.length) * 0.06 + 0.04;
    timeline.to(
      exitChip!,
      { opacity: 1, scale: 1, duration: 0.18, ease: EASE.spring },
      exitAt,
    );
    timeline.call(() => {
      if (!announcedDone && live && msgDone) {
        announcedDone = true;
        announce(live, msgDone);
      }
    }, [], exitAt);
  }

  function startSequence(): void {
    if (started || yielded || reducedMotion()) return;
    started = true;
    void loadGsap().then((gsap) => {
      gsapInst = gsap;
      if (reducedMotion() || yielded) {
        applyEndState();
        return;
      }
      if (!heroVisible) {
        started = false;
        return;
      }
      buildAndPlay(gsap);
    });
  }

  function scheduleStart(): void {
    if (started || yielded || reducedMotion()) return;
    const run = () => {
      delayTimer = window.setTimeout(() => {
        if (heroVisible && !started && !yielded && !reducedMotion()) startSequence();
      }, 600);
    };
    if ('requestIdleCallback' in window) {
      idleHandle = requestIdleCallback(() => run(), { timeout: 600 });
    } else {
      run();
    }
  }

  function yieldToUser(): void {
    if (yielded || finished || reducedMotion()) return;
    yielded = true;
    clearTimeout(delayTimer);
    if (idleHandle && 'cancelIdleCallback' in window) cancelIdleCallback(idleHandle);
    applyEndState(true);
  }

  // Initial state: reduced motion jumps straight to end state; otherwise wait for visibility + idle + 600ms.
  if (reducedMotion()) {
    rects = measureRects();
    applyEndState();
  } else {
    rects = measureRects();
    applyRestState();

    // Yield on pointer entry into composite or focus moving into interactive controls
    stage.addEventListener('pointerenter', () => yieldToUser(), { passive: true });
    hero.addEventListener('focusin', (e) => {
      const target = e.target as Element | null;
      // Do not yield if user clicked the pause/replay control button itself
      if (target && ctrlBtn && (target === ctrlBtn || ctrlBtn.contains(target))) return;
      yieldToUser();
    });

    onVisible(
      hero,
      (visible) => {
        heroVisible = visible;
        if (visible) {
          if (!started && !yielded) scheduleStart();
          else if (tl && !paused && !finished) tl.resume();
        } else {
          if (tl && !paused && !finished) tl.pause();
        }
      },
      { threshold: 0.5 },
    );

    // Pause when tab hidden
    document.addEventListener('visibilitychange', () => {
      if (!tl || finished || paused) return;
      if (document.hidden) tl.pause();
      else if (heroVisible) tl.resume();
    });
  }

  // Pause / Resume / Replay button
  ctrlBtn?.addEventListener('click', () => {
    if (reducedMotion()) return;
    if (finished || yielded) {
      yielded = false;
      finished = false;
      paused = false;
      if (gsapInst) {
        buildAndPlay(gsapInst);
      } else {
        void loadGsap().then((gsap) => {
          gsapInst = gsap;
          buildAndPlay(gsap);
        });
      }
      return;
    }
    if (!started) {
      startSequence();
      return;
    }
    if (!tl) return;
    if (paused) {
      paused = false;
      if (!isTouchMode() && cursor && rects && tl.time() < 0.85) {
        void cursor.moveTo(rects.targetX, rects.targetY, {
          targetWidth: rects.targetW,
          durationMs: Math.max(80, (0.85 - tl.time()) * 1000),
        });
      }
      tl.resume();
    } else {
      paused = true;
      tl.pause();
      cursor?.cancel();
    }
    syncCtlBtn();
  });

  // Re-measure FLIP geometry on resize while idle (before start or at end)
  window.addEventListener(
    'resize',
    () => {
      cancelAnimationFrame(resizeRaf);
      resizeRaf = requestAnimationFrame(() => {
        rects = measureRects();
        if (!started && !finished && !reducedMotion()) {
          applyRestState();
        } else if (finished) {
          if (back) back.style.opacity = isCompactBack() ? '0' : '0.4';
        }
      });
    },
    { passive: true },
  );

  onReducedMotionChange((rm) => {
    if (rm) {
      clearTimeout(delayTimer);
      rects = measureRects();
      applyEndState();
    }
  });
}

onReady(initHero);
