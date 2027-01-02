// Client script for section `desktop` (DESIGN.md 3.2, 8.2).
// Handles: picture-menu radiogroups, refresh-rate probe, 2D motion strip, pipeline travel dot,
// lazy WebGL2 chroma loupe (loupe.ts), keyboard shortcuts card, and audio-menu two sliders.

import { onReady, onVisible, nearViewport, rafLoop, announce, reducedMotion, onReducedMotionChange } from '../../lib/motion.ts';
import { fill } from '../../lib/i18n.ts';
import { copy } from './copy.ts';

const REFRESH_TARGETS = [30, 48, 50, 60, 75, 90, 100, 120, 144, 165, 240] as const;

function snapHz(hz: number): number {
  for (const target of REFRESH_TARGETS) {
    if (Math.abs(hz - target) / target <= 0.03) return target;
  }
  return Math.max(15, Math.round(hz));
}

function measureRefreshRate(cb: (hz: number) => void): () => void {
  let cancelled = false;
  let raf = 0;
  let last = 0;
  const deltas: number[] = [];

  const step = (now: number) => {
    if (cancelled) return;
    if (last > 0) {
      const dt = now - last;
      if (dt > 1 && dt < 100) deltas.push(dt);
    }
    last = now;
    if (deltas.length < 120) {
      raf = requestAnimationFrame(step);
      return;
    }
    deltas.sort((a, b) => a - b);
    const median = deltas[deltas.length >> 1] ?? 16.6667;
    const hz = snapHz(1000 / median);
    cb(hz);
  };

  raf = requestAnimationFrame(step);
  return () => {
    cancelled = true;
    cancelAnimationFrame(raf);
  };
}

onReady(() => {
  const root = document.getElementById('desktop');
  if (!root) return;

  const lang = document.documentElement.lang.startsWith('en') ? 'en' : 'zh';
  const c = copy[lang];
  const live = root.querySelector<HTMLElement>('[data-desktop-live]');

  // ---------------------------------------------------------------------------
  // 1. Picture menu + refresh probe + motion strip
  // ---------------------------------------------------------------------------
  let measuredHz = 60;
  let probeDone = false;

  const state = {
    res: 'auto' as string,
    fps: 'auto' as string,
    rate: 'auto' as string,
    text: 'standard' as string,
    route: 'auto' as string,
  };

  const footEl = root.querySelector<HTMLElement>('[data-menu-foot]');
  const probeEl = root.querySelector<HTMLElement>('[data-probe-text]');
  const stripCanvas = root.querySelector<HTMLCanvasElement>('[data-strip-canvas]');
  const stripNote = root.querySelector<HTMLElement>('[data-strip-note]');
  const stripOver = root.querySelector<HTMLElement>('[data-strip-over]');
  const stripRuler = root.querySelector<HTMLElement>('[data-strip-ruler]');
  const stripRulerLabel = root.querySelector<HTMLElement>('[data-strip-ruler-label]');

  const chosenFps = (): number => {
    if (state.fps === 'auto') return Math.min(measuredHz, 144);
    const n = Number(state.fps);
    return Number.isFinite(n) && n > 0 ? n : 60;
  };

  const updateFooter = () => {
    if (!footEl) return;
    let w = 2560;
    let h = 1440;
    let resNote: string = c.illustrativeRes;
    if (state.res === '1080p') {
      w = 1920;
      h = 1080;
      resNote = '';
    } else if (state.res === '720p') {
      w = 1280;
      h = 720;
      resNote = '';
    } else if (state.res === '1440p') {
      resNote = '';
    }
    const fps = chosenFps();
    const mbps = state.rate === 'auto' ? `20${c.illustrativeRes}` : state.rate.replace(/M$/i, '');
    let text = fill(c.menu.foot, { w, h, fps, mbps });
    if (state.rate !== 'auto' && resNote) text = `${text}${resNote}`;
    if (state.text === 'sharp') text += c.menu.footSharp;
    footEl.textContent = text;
  };

  const updateStripCopy = () => {
    const fps = chosenFps();
    if (stripNote) stripNote.textContent = fill(c.strip, { fps });
    if (stripRulerLabel) stripRulerLabel.textContent = `${fps} fps`;
    if (stripOver) {
      if (probeDone && fps > measuredHz) {
        stripOver.textContent = fill(c.stripOver, { fps });
        stripOver.hidden = false;
      } else {
        stripOver.hidden = true;
      }
    }
  };

  // Strip animation: 24x24 sky square crosses strip in 2 s, stepped at chosen fps, plays 4 s then holds.
  let stripTimerMs = 0;
  let stripPlaying = false;
  const stripCtx = stripCanvas?.getContext('2d') ?? null;

  const drawStrip = (tSec: number) => {
    if (!stripCanvas || !stripCtx) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = stripCanvas.getBoundingClientRect();
    const cssW = Math.max(240, Math.round(rect.width || 460));
    const cssH = 56;
    const targetW = Math.round(cssW * dpr);
    const targetH = Math.round(cssH * dpr);
    if (stripCanvas.width !== targetW || stripCanvas.height !== targetH) {
      stripCanvas.width = targetW;
      stripCanvas.height = targetH;
    }
    stripCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
    stripCtx.clearRect(0, 0, cssW, cssH);

    // Subtle track line
    stripCtx.fillStyle = 'rgba(255, 255, 255, 0.06)';
    stripCtx.fillRect(12, cssH / 2 - 1, cssW - 24, 2);

    // Tick marks along track
    const fps = chosenFps();
    const span = cssW - 48;
    const steppedT = Math.floor(tSec * fps) / fps;
    const cycle = (steppedT % 2) / 2;
    const x = 12 + cycle * span;
    const y = (cssH - 24) / 2;

    // Trail ticks
    stripCtx.fillStyle = 'rgba(125, 184, 255, 0.18)';
    for (let i = 1; i <= 3; i++) {
      const prevCycle = (((Math.max(0, steppedT - i / fps)) % 2) / 2);
      if (prevCycle < cycle) {
        stripCtx.fillRect(12 + prevCycle * span + 10, cssH / 2 - 4, 2, 8);
      }
    }

    // 24x24 sky square
    stripCtx.fillStyle = '#7db8ff';
    stripCtx.fillRect(x, y, 24, 24);
    stripCtx.strokeStyle = '#0b1a36';
    stripCtx.lineWidth = 1;
    stripCtx.strokeRect(x + 0.5, y + 0.5, 23, 23);
  };

  let stripLoop: ReturnType<typeof rafLoop> | null = null;
  if (stripCanvas) {
    stripLoop = rafLoop(
      stripCanvas,
      (dt) => {
        if (!stripPlaying || reducedMotion()) return;
        stripTimerMs += dt;
        drawStrip(stripTimerMs / 1000);
        if (stripTimerMs >= 4000) {
          stripPlaying = false;
          stripLoop?.stop();
        }
      },
      { threshold: 0.1 },
    );
  }

  const triggerStrip = () => {
    if (reducedMotion()) {
      if (stripRuler) stripRuler.hidden = false;
      if (stripCanvas) stripCanvas.hidden = true;
      return;
    }
    if (stripRuler) stripRuler.hidden = true;
    if (stripCanvas) stripCanvas.hidden = false;
    stripTimerMs = 0;
    stripPlaying = true;
    drawStrip(0);
    stripLoop?.start();
  };

  // Radiogroup interactions on picture menu
  const groups = root.querySelectorAll<HTMLElement>('[data-menu-group]');
  groups.forEach((group) => {
    const key = group.dataset.menuGroup as keyof typeof state;
    if (!key || group.getAttribute('aria-disabled') === 'true') return;
    const radios = [...group.querySelectorAll<HTMLButtonElement>('[role="radio"]')];

    const selectRadio = (btn: HTMLButtonElement) => {
      const val = btn.dataset.value ?? 'auto';
      state[key] = val;
      for (const r of radios) {
        const active = r === btn;
        r.setAttribute('aria-checked', String(active));
        r.tabIndex = active ? 0 : -1;
      }
      updateFooter();
      updateStripCopy();
      if (key === 'fps') triggerStrip();
      if (live) announce(live, `${group.getAttribute('aria-label') ?? key}: ${btn.textContent?.trim() ?? val}`);
    };

    radios.forEach((btn, idx) => {
      btn.addEventListener('click', () => selectRadio(btn));
      btn.addEventListener('keydown', (e) => {
        let nextIdx: number | null = null;
        if (e.key === 'ArrowRight' || e.key === 'ArrowDown') nextIdx = (idx + 1) % radios.length;
        else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') nextIdx = (idx - 1 + radios.length) % radios.length;
        else if (e.key === ' ' || e.key === 'Enter') {
          e.preventDefault();
          selectRadio(btn);
          return;
        }
        if (nextIdx === null) return;
        e.preventDefault();
        const target = radios[nextIdx];
        target.focus();
        selectRadio(target);
      });
    });
  });

  // Start refresh probe and initial strip when section is 25% visible
  let cancelProbe: (() => void) | null = null;
  let hasStartedProbe = false;
  let sectionVisible = false;
  const runProbe = () => {
    if (probeEl) probeEl.hidden = false;
    cancelProbe?.();
    cancelProbe = measureRefreshRate((hz) => {
      measuredHz = hz;
      probeDone = true;
      if (probeEl) probeEl.textContent = fill(c.probe, { hz });
      updateFooter();
      updateStripCopy();
    });
  };

  onVisible(
    root,
    (visible) => {
      sectionVisible = visible;
      if (visible) {
        if (!hasStartedProbe) {
          hasStartedProbe = true;
          runProbe();
          triggerStrip();
        }
      } else {
        cancelProbe?.();
        cancelProbe = null;
      }
    },
    { threshold: 0.25 },
  );

  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      cancelProbe?.();
      cancelProbe = null;
    } else if (hasStartedProbe && sectionVisible) {
      runProbe();
    }
  });

  onReducedMotionChange((reduced) => {
    if (reduced) {
      stripPlaying = false;
      stripLoop?.stop();
      if (stripRuler) stripRuler.hidden = false;
      if (stripCanvas) stripCanvas.hidden = true;
    } else if (hasStartedProbe) {
      triggerStrip();
    }
  });

  // ---------------------------------------------------------------------------
  // 2. Five-step pipeline dot
  // ---------------------------------------------------------------------------
  const pipeline = root.querySelector<HTMLElement>('[data-pipeline]');
  if (pipeline) {
    const nodes = [...pipeline.querySelectorAll<HTMLElement>('[data-pipe-node]')];
    const dot = pipeline.querySelector<HTMLElement>('[data-pipe-dot]');
    let played = false;
    let pipeLoop: ReturnType<typeof rafLoop> | null = null;
    let pipeElapsedMs = 0;

    const finishPipeline = () => {
      played = true;
      pipeLoop?.stop();
      pipeline.classList.add('is-done');
      if (dot) dot.style.setProperty('--p', '1');
      nodes.forEach((n) => n.classList.add('is-lit'));
    };

    if (reducedMotion()) {
      finishPipeline();
    } else {
      const duration = 1200;
      pipeLoop = rafLoop(
        pipeline,
        (dt) => {
          if (reducedMotion()) {
            finishPipeline();
            return;
          }
          pipeElapsedMs += dt;
          const p = Math.min(1, pipeElapsedMs / duration);
          if (dot) dot.style.setProperty('--p', String(p));
          nodes.forEach((n, idx) => {
            const thresh = idx / Math.max(1, nodes.length - 1);
            if (p >= thresh - 0.04) n.classList.add('is-lit');
          });
          if (p >= 1) {
            finishPipeline();
          }
        },
        { threshold: 0.3 },
      );

      onVisible(
        pipeline,
        (visible) => {
          if (!visible || played) return;
          played = true;
          pipeElapsedMs = 0;
          pipeLoop?.start();
        },
        { threshold: 0.3, once: true },
      );
    }

    onReducedMotionChange((reduced) => {
      if (reduced) finishPipeline();
    });
  }

  // ---------------------------------------------------------------------------
  // 3. Lazy WebGL2 chroma loupe
  // ---------------------------------------------------------------------------
  const loupePanel = root.querySelector<HTMLElement>('[data-loupe]');
  if (loupePanel) {
    nearViewport(loupePanel, () =>
      import('./loupe.ts').then((m) =>
        m.startLoupe(loupePanel, {
          sampleLines: c.loupeSample,
          worstLine: c.loupeWorst,
        }),
      ),
    );
  }

  // ---------------------------------------------------------------------------
  // 4. Viewer shortcuts card (focused keydown only)
  // ---------------------------------------------------------------------------
  const scCard = root.querySelector<HTMLElement>('[data-shortcuts-card]');
  if (scCard) {
    const rows = [...scCard.querySelectorAll<HTMLElement>('[data-shortcut-idx]')];
    const timers = new Map<HTMLElement, number>();
    const flashRow = (idx: number) => {
      const row = rows[idx];
      if (!row) return;
      row.classList.add('is-active');
      const prev = timers.get(row);
      if (prev) clearTimeout(prev);
      timers.set(
        row,
        window.setTimeout(() => row.classList.remove('is-active'), 600),
      );
      if (live) {
        const label = row.querySelector('.sc__body')?.textContent?.trim();
        if (label) announce(live, label, 400);
      }
    };

    scCard.addEventListener('keydown', (e) => {
      if (!e.ctrlKey || !e.altKey) return;
      if (e.shiftKey) {
        const code = e.code;
        const key = e.key.toLowerCase();
        if (code === 'KeyQ' || key === 'q') {
          e.preventDefault();
          flashRow(0);
        } else if (code === 'KeyZ' || key === 'z') {
          e.preventDefault();
          flashRow(1);
        } else if (
          e.key === 'ArrowLeft' ||
          e.key === 'ArrowRight' ||
          /^Digit[1-9]$/.test(code) ||
          /^[1-9]$/.test(e.key)
        ) {
          e.preventDefault();
          flashRow(2);
        }
      } else if (e.key === 'End' || e.code === 'End') {
        e.preventDefault();
        flashRow(3);
      }
    });
  }

  // ---------------------------------------------------------------------------
  // 5. Audio menu sliders + radiogroups (static replica interactive sliders)
  // ---------------------------------------------------------------------------
  const audioRanges = root.querySelectorAll<HTMLInputElement>('[data-audio-range]');
  audioRanges.forEach((input) => {
    const out = input.parentElement?.querySelector<HTMLElement>('[data-audio-val]');
    const sync = (announceChange = false) => {
      const val = Number(input.value);
      input.style.setProperty('--val', `${val}%`);
      if (out) out.textContent = `${val}%`;
      if (announceChange && live) {
        const label = input.getAttribute('aria-label') ?? '';
        announce(live, `${label}: ${val}%`);
      }
    };
    input.addEventListener('input', () => sync(true));
    sync(false);
  });

  const audioGroups = root.querySelectorAll<HTMLElement>('[data-audio-group]');
  audioGroups.forEach((group) => {
    const radios = [...group.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    const selectRadio = (btn: HTMLButtonElement) => {
      for (const r of radios) {
        const active = r === btn;
        r.setAttribute('aria-checked', String(active));
        r.tabIndex = active ? 0 : -1;
      }
      if (live) announce(live, `${group.getAttribute('aria-label') ?? ''}: ${btn.textContent?.trim() ?? ''}`);
    };
    radios.forEach((btn, idx) => {
      btn.addEventListener('click', () => selectRadio(btn));
      btn.addEventListener('keydown', (e) => {
        let nextIdx: number | null = null;
        if (e.key === 'ArrowRight' || e.key === 'ArrowDown') nextIdx = (idx + 1) % radios.length;
        else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') nextIdx = (idx - 1 + radios.length) % radios.length;
        else if (e.key === ' ' || e.key === 'Enter') {
          e.preventDefault();
          selectRadio(btn);
          return;
        }
        if (nextIdx === null) return;
        e.preventDefault();
        const target = radios[nextIdx];
        target.focus();
        selectRadio(target);
      });
    });
  });

  updateFooter();
  updateStripCopy();
});
