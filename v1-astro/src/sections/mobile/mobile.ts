// Client script for section `mobile`: Touch Lab (trackpad + direct-touch state machines,
// pointer/mouse/keyboard/pen inputs, ripples, keybar, event log) and iOS Pencil strip.
// Self-init on ready, lazy-started near viewport, zero rAF while idle, reduced-motion safe.

import { announce, nearViewport, onReady, reducedMotion } from '../../lib/motion.ts';
import { CURSOR_SVG } from '../../lib/cursor.ts';
import { copy } from './copy.ts';

type Lang = 'zh' | 'en';
type Mode = 'trackpad' | 'direct';
type ModState = 0 | 1 | 2; // 0 = off, 1 = next key only, 2 = locked

interface LogTemplateMap {
  tap: string;
  double: string;
  right: string;
  dragStart: string;
  dragEnd: string;
  scroll: string;
  zoom: string;
  keybar: string;
  key: string;
  modOnce: string;
  modLock: string;
  pen: string;
  eraser: string;
}

const LONG_PRESS_MS = 350; // facts §3.7: 0.35 s hold
const TAP_SLOP_PX = 10; // page-defined threshold
const DBL_WINDOW_MS = 300; // page-defined threshold
const MAX_LOG = 6;
const MOD_KEYS = new Set(['Ctrl', 'Alt', 'Shift', 'Win']);

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (whole, k: string) =>
    Object.prototype.hasOwnProperty.call(vars, k) ? String(vars[k]) : whole,
  );

function initSection(root: HTMLElement): void {
  if (root.dataset.mobileInit === '1') return;
  root.dataset.mobileInit = '1';

  const lang: Lang = document.documentElement.lang.startsWith('en') ? 'en' : 'zh';
  const c = copy[lang];
  const logTpl: LogTemplateMap = c.lab.log;

  // Pencil strip (iOS card) ---------------------------------------------------------------
  initPencilStrip(root, c.ios);

  // Touch Lab -----------------------------------------------------------------------------
  const pad = root.querySelector<HTMLElement>('[data-mob-pad]');
  if (!pad) return;

  const canvasWrap = root.querySelector<HTMLElement>('[data-mob-canvas]');
  const winEl = root.querySelector<HTMLElement>('[data-mob-win]');
  const winTitle = root.querySelector<HTMLElement>('[data-mob-win-title]');
  const notepadBody = root.querySelector<HTMLElement>('[data-mob-notepad]');
  const cursorBox = root.querySelector<HTMLElement>('[data-mob-cursor]');
  const ctxMenu = root.querySelector<HTMLElement>('[data-mob-menu]');
  const zoomChip = root.querySelector<HTMLButtonElement>('[data-mob-zoom]');
  const keybarEl = root.querySelector<HTMLElement>('[data-mob-keybar]');
  const keybarBtn = root.querySelector<HTMLButtonElement>('[data-mob-keybar-toggle]');
  const ripplesEl = root.querySelector<HTMLElement>('[data-mob-ripples]');
  const inkCanvas = root.querySelector<HTMLCanvasElement>('[data-mob-ink]');
  const penReadout = root.querySelector<HTMLElement>('[data-mob-lab-pen]');
  const logList = root.querySelector<HTMLElement>('[data-mob-log]');
  const liveEl = root.querySelector<HTMLElement>('[data-mob-live]');
  const modeBtns = [...root.querySelectorAll<HTMLButtonElement>('[data-mob-mode]')];

  if (cursorBox) {
    cursorBox.innerHTML = CURSOR_SVG;
  }

  let mode: Mode = 'trackpad';
  let zoom = 1;
  let panX = 0;
  let panY = 0;
  let cursorX = 0.5; // normalised 0..1 within pad
  let cursorY = 0.45;
  let winLeft = 10; // % within canvas
  let winTop = 10; // % within canvas
  let maximized = false;
  let draggingWin = false;
  let dragPrevX = 0;
  let dragPrevY = 0;

  let lastTapTime = 0;
  let lastTapX = 0;
  let lastTapY = 0;
  let lastTapBtn: HTMLElement | null = null;

  const modStates = new Map<string, ModState>();
  const logLines: string[] = [];

  // Pre-rendered pen ink context (lazy sized on first pen stroke).
  let inkCtx: CanvasRenderingContext2D | null = null;
  let penPrev: { x: number; y: number } | null = null;
  let lastPenLogAt = 0;

  function ensureInk(): CanvasRenderingContext2D | null {
    if (!inkCanvas || !winEl) return null;
    const rect = winEl.getBoundingClientRect();
    const w = Math.max(1, Math.round(rect.width));
    const h = Math.max(1, Math.round(rect.height));
    if (inkCanvas.width !== w || inkCanvas.height !== h) {
      inkCanvas.width = w;
      inkCanvas.height = h;
      inkCtx = inkCanvas.getContext('2d');
    } else if (!inkCtx) {
      inkCtx = inkCanvas.getContext('2d');
    }
    return inkCtx;
  }

  function pushLog(text: string): void {
    logLines.unshift(text);
    if (logLines.length > MAX_LOG) logLines.length = MAX_LOG;
    if (logList) {
      logList.replaceChildren(
        ...logLines.map((line, i) => {
          const li = document.createElement('li');
          li.className = i === 0 ? 'mob-log__item mob-log__item--new' : 'mob-log__item';
          li.textContent = line;
          return li;
        }),
      );
    }
    if (liveEl) announce(liveEl, text, 2000);
  }

  function padRect(): DOMRect {
    return pad!.getBoundingClientRect();
  }

  function padCoords(clientX: number, clientY: number): { nx: number; ny: number; px: number; py: number } {
    const r = padRect();
    const px = Math.max(0, Math.min(r.width, clientX - r.left));
    const py = Math.max(0, Math.min(r.height, clientY - r.top));
    return {
      px,
      py,
      nx: r.width > 0 ? px / r.width : 0.5,
      ny: r.height > 0 ? py / r.height : 0.5,
    };
  }

  function cursorClient(): { x: number; y: number; px: number; py: number } {
    const r = padRect();
    const px = cursorX * r.width;
    const py = cursorY * r.height;
    return { x: r.left + px, y: r.top + py, px, py };
  }

  function renderCursor(): void {
    if (!cursorBox) return;
    cursorBox.hidden = mode !== 'trackpad';
    cursorBox.style.left = `${(cursorX * 100).toFixed(2)}%`;
    cursorBox.style.top = `${(cursorY * 100).toFixed(2)}%`;
  }

  function renderWin(): void {
    if (!winEl) return;
    winEl.classList.toggle('is-max', maximized);
    if (maximized) {
      winEl.style.left = '2%';
      winEl.style.top = '4%';
      winEl.style.width = '96%';
      winEl.style.height = '76%';
    } else {
      winEl.style.left = `${winLeft}%`;
      winEl.style.top = `${winTop}%`;
      winEl.style.width = '';
      winEl.style.height = '';
    }
  }

  function renderZoom(): void {
    if (canvasWrap) {
      canvasWrap.style.transform = `translate(${panX.toFixed(1)}px, ${panY.toFixed(1)}px) scale(${zoom.toFixed(2)})`;
    }
    if (zoomChip) {
      const zoomed = Math.abs(zoom - 1) > 0.02;
      zoomChip.hidden = !zoomed;
      zoomChip.textContent = fill(c.lab.zoom, { z: zoom.toFixed(1) });
    }
  }

  function setZoom(next: number, silent = false): void {
    const clamped = Math.max(0.5, Math.min(3, Math.round(next * 10) / 10));
    if (Math.abs(clamped - zoom) < 0.05) return;
    zoom = clamped;
    if (Math.abs(zoom - 1) < 0.05) {
      zoom = 1;
      panX = 0;
      panY = 0;
    }
    renderZoom();
    if (!silent) pushLog(fill(logTpl.zoom, { z: zoom.toFixed(1) }));
  }

  function spawnRipple(px: number, py: number, kind: 'left' | 'right'): void {
    if (!ripplesEl) return;
    const dot = document.createElement('span');
    dot.className = `mob-ripple mob-ripple--${kind}`;
    dot.style.left = `${px}px`;
    dot.style.top = `${py}px`;
    ripplesEl.append(dot);
    const dur = reducedMotion() ? 150 : 240;
    window.setTimeout(() => dot.remove(), dur + 30);
  }

  function hideMenu(): void {
    if (ctxMenu) ctxMenu.hidden = true;
  }

  function showMenuAt(px: number, py: number): void {
    if (!ctxMenu) return;
    const r = padRect();
    const mw = 136;
    const mh = 110;
    const x = Math.max(8, Math.min(r.width - mw - 8, px));
    const y = Math.max(8, Math.min(r.height - mh - 36, py));
    ctxMenu.style.left = `${x}px`;
    ctxMenu.style.top = `${y}px`;
    ctxMenu.hidden = false;
  }

  function focusWindowAt(clientX: number, clientY: number): void {
    if (!winEl) return;
    const wr = winEl.getBoundingClientRect();
    const hit = clientX >= wr.left && clientX <= wr.right && clientY >= wr.top && clientY <= wr.bottom;
    winEl.classList.toggle('is-focused', hit);
  }

  function isOnTitle(clientX: number, clientY: number): boolean {
    if (!winTitle) return false;
    const tr = winTitle.getBoundingClientRect();
    return clientX >= tr.left && clientX <= tr.right && clientY >= tr.top && clientY <= tr.bottom;
  }

  function toggleKeybar(silent = false): void {
    if (!keybarEl) return;
    const nextHidden = !keybarEl.hidden;
    keybarEl.hidden = nextHidden;
    if (keybarBtn) keybarBtn.setAttribute('aria-pressed', String(!nextHidden));
    if (!silent) pushLog(logTpl.keybar);
  }

  function scrollNotepad(dy: number): void {
    if (!notepadBody) return;
    notepadBody.scrollTop += dy;
    pushLog(fill(logTpl.scroll, { dy: Math.round(dy) }));
  }

  function performLeftClick(clientX: number, clientY: number, px: number, py: number, isDouble = false): void {
    hideMenu();
    spawnRipple(px, py, 'left');
    focusWindowAt(clientX, clientY);
    const rx = Math.round(px);
    const ry = Math.round(py);
    if (isDouble && isOnTitle(clientX, clientY)) {
      maximized = !maximized;
      renderWin();
    }
    pushLog(fill(isDouble ? logTpl.double : logTpl.tap, { x: rx, y: ry }));
  }

  function performRightClick(clientX: number, clientY: number, px: number, py: number): void {
    spawnRipple(px, py, 'right');
    focusWindowAt(clientX, clientY);
    showMenuAt(px, py);
    pushLog(fill(logTpl.right, { x: Math.round(px), y: Math.round(py) }));
  }

  function startWinDrag(clientX: number, clientY: number): void {
    if (maximized) return;
    draggingWin = true;
    dragPrevX = clientX;
    dragPrevY = clientY;
    winEl?.classList.add('is-focused');
    pushLog(logTpl.dragStart);
  }

  function stepWinDrag(clientX: number, clientY: number): void {
    if (!draggingWin || !canvasWrap) return;
    const cr = canvasWrap.getBoundingClientRect();
    if (cr.width <= 0 || cr.height <= 0) return;
    const dxPct = ((clientX - dragPrevX) / cr.width) * 100;
    const dyPct = ((clientY - dragPrevY) / cr.height) * 100;
    dragPrevX = clientX;
    dragPrevY = clientY;
    winLeft = Math.max(0, Math.min(44, winLeft + dxPct));
    winTop = Math.max(0, Math.min(48, winTop + dyPct));
    renderWin();
  }

  function endWinDrag(): void {
    if (!draggingWin) return;
    draggingWin = false;
    pushLog(logTpl.dragEnd);
  }

  // Mode toggle ---------------------------------------------------------------------------
  for (const btn of modeBtns) {
    btn.addEventListener('click', () => {
      const m = btn.dataset.mobMode === 'direct' ? 'direct' : 'trackpad';
      if (m === mode) return;
      mode = m;
      for (const b of modeBtns) {
        b.setAttribute('aria-pressed', String(b.dataset.mobMode === mode));
      }
      renderCursor();
      hideMenu();
      const label = mode === 'direct' ? c.lab.modes[1] : c.lab.modes[0];
      pushLog(`${c.lab.modeLabel}: ${label}`);
    });
  }

  // Context menu items --------------------------------------------------------------------
  ctxMenu?.addEventListener('click', (e) => {
    const item = (e.target as Element).closest<HTMLButtonElement>('[data-mob-menu-item]');
    if (!item) return;
    e.stopPropagation();
    hideMenu();
    pushLog(fill(logTpl.key, { k: item.textContent?.trim() ?? '' }));
  });

  // Zoom chip reset -----------------------------------------------------------------------
  zoomChip?.addEventListener('click', (e) => {
    e.stopPropagation();
    zoom = 1;
    panX = 0;
    panY = 0;
    renderZoom();
    pushLog(fill(logTpl.zoom, { z: '1.0' }));
  });

  // Keybar toggle button + virtual PC keys ------------------------------------------------
  keybarBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    toggleKeybar();
  });

  keybarEl?.addEventListener('click', (e) => {
    const btn = (e.target as Element).closest<HTMLButtonElement>('[data-mob-key]');
    if (!btn) return;
    e.stopPropagation();
    const k = btn.dataset.mobKey ?? '';
    if (!k) return;
    if (MOD_KEYS.has(k)) {
      const now = performance.now();
      const cur = modStates.get(k) ?? 0;
      let next: ModState = 1;
      if (cur === 1 && now - lastTapTime <= DBL_WINDOW_MS && lastTapBtn === btn) {
        next = 2;
      } else if (cur !== 0) {
        next = 0;
      }
      lastTapTime = now;
      lastTapBtn = btn;
      modStates.set(k, next);
      syncModButtons();
      if (next === 1) pushLog(fill(logTpl.modOnce, { k }));
      else if (next === 2) pushLog(fill(logTpl.modLock, { k }));
      else pushLog(fill(logTpl.key, { k }));
      return;
    }

    // Regular key consumes any single-shot (state 1) modifiers.
    const activeMods: string[] = [];
    for (const [mk, st] of modStates) {
      if (st > 0) activeMods.push(mk);
      if (st === 1) modStates.set(mk, 0);
    }
    syncModButtons();
    const combo = activeMods.length ? `${activeMods.join('+')}+${k}` : k;
    pushLog(fill(logTpl.key, { k: combo }));
  });

  function syncModButtons(): void {
    if (!keybarEl) return;
    for (const b of keybarEl.querySelectorAll<HTMLButtonElement>('[data-mob-key]')) {
      const k = b.dataset.mobKey ?? '';
      if (!MOD_KEYS.has(k)) continue;
      const st = modStates.get(k) ?? 0;
      b.dataset.mod = String(st);
      b.setAttribute('aria-pressed', String(st > 0));
    }
  }

  // Pointer Events state machine (mouse, touch, pen) --------------------------------------
  interface ActivePtr {
    id: number;
    startX: number;
    startY: number;
    x: number;
    y: number;
    prevX: number;
    prevY: number;
    moved: boolean;
  }

  const ptrs = new Map<number, ActivePtr>();
  let holdTimer = 0;
  let longPressed = false;
  let multiPeak = 0;
  let twoFingerMidX = 0;
  let twoFingerMidY = 0;
  let tapThenDragArmed = false;
  let tapThenDragging = false;
  let twoFingerStartDist = 0;
  let twoFingerStartZoom = 1;
  let twoFingerHadAction = false;

  const clearHold = () => {
    if (holdTimer) {
      window.clearTimeout(holdTimer);
      holdTimer = 0;
    }
  };

  function dist2(a: ActivePtr, b: ActivePtr): number {
    return Math.hypot(b.x - a.x, b.y - a.y);
  }

  pad.addEventListener('contextmenu', (e) => {
    e.preventDefault();
  });

  pad.addEventListener('pointerdown', (e) => {
    if (e.button === 2) {
      // Native right mouse button in pad -> immediate right click at cursor/pointer.
      e.preventDefault();
      const target =
        mode === 'trackpad'
          ? cursorClient()
          : (() => {
              const c0 = padCoords(e.clientX, e.clientY);
              return { x: e.clientX, y: e.clientY, px: c0.px, py: c0.py };
            })();
      performRightClick(target.x, target.y, target.px, target.py);
      return;
    }
    if (e.button > 0) return;

    // Don't hijack clicks on the floating keybar, zoom reset chip or context menu.
    const tgt = e.target as Element;
    if (tgt.closest('[data-mob-keybar], [data-mob-menu], [data-mob-zoom]')) return;

    pad.focus({ preventScroll: true });
    try {
      pad.setPointerCapture(e.pointerId);
    } catch {
      /* ignore synthetic pointers */
    }

    // Pen input (direct-touch / stylus)
    if (e.pointerType === 'pen') {
      handlePenDown(e);
      return;
    }

    const p: ActivePtr = {
      id: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      x: e.clientX,
      y: e.clientY,
      prevX: e.clientX,
      prevY: e.clientY,
      moved: false,
    };
    ptrs.set(e.pointerId, p);
    multiPeak = Math.max(multiPeak, ptrs.size);

    if (ptrs.size === 1) {
      longPressed = false;
      twoFingerHadAction = false;
      const sinceLast = performance.now() - lastTapTime;
      const nearLast = Math.hypot(e.clientX - lastTapX, e.clientY - lastTapY) < 28;
      tapThenDragArmed = mode === 'trackpad' && sinceLast <= DBL_WINDOW_MS && nearLast;
      tapThenDragging = false;

      clearHold();
      holdTimer = window.setTimeout(() => {
        holdTimer = 0;
        const cur = ptrs.get(e.pointerId);
        if (!cur || cur.moved || ptrs.size !== 1 || tapThenDragging) return;
        longPressed = true;
        const c0 = mode === 'trackpad' ? cursorClient() : (() => {
          const pc = padCoords(cur.x, cur.y);
          return { x: cur.x, y: cur.y, px: pc.px, py: pc.py };
        })();
        // Yellow ripple signals long-press reached (facts §3.7).
        spawnRipple(c0.px, c0.py, 'right');
      }, LONG_PRESS_MS);
    } else if (ptrs.size === 2) {
      clearHold();
      const [a, b] = [...ptrs.values()];
      twoFingerStartDist = dist2(a, b);
      twoFingerStartZoom = zoom;
      twoFingerMidX = (a.x + b.x) / 2;
      twoFingerMidY = (a.y + b.y) / 2;
    } else {
      clearHold();
    }
  });

  pad.addEventListener('pointermove', (e) => {
    if (e.pointerType === 'pen') {
      handlePenMove(e);
      return;
    }
    const p = ptrs.get(e.pointerId);
    if (!p) return;
    p.prevX = p.x;
    p.prevY = p.y;
    p.x = e.clientX;
    p.y = e.clientY;
    const movedDist = Math.hypot(p.x - p.startX, p.y - p.startY);
    if (movedDist > TAP_SLOP_PX) {
      p.moved = true;
      clearHold();
    }

    if (ptrs.size === 1 && !longPressed) {
      const dx = p.x - p.prevX;
      const dy = p.y - p.prevY;
      if (mode === 'trackpad') {
        if (tapThenDragArmed && p.moved && !tapThenDragging) {
          tapThenDragging = true;
          const cur = cursorClient();
          if (isOnTitle(cur.x, cur.y)) startWinDrag(cur.x, cur.y);
          else pushLog(logTpl.dragStart);
        }
        const r = padRect();
        if (r.width > 0 && r.height > 0) {
          cursorX = Math.max(0.02, Math.min(0.98, cursorX + dx / r.width));
          cursorY = Math.max(0.02, Math.min(0.96, cursorY + dy / r.height));
          renderCursor();
        }
        if (tapThenDragging) {
          const cur = cursorClient();
          stepWinDrag(cur.x, cur.y);
        }
      } else {
        // Direct touch: one-finger press and drag starts immediately (no hold delay).
        if (p.moved && !draggingWin && isOnTitle(p.startX, p.startY)) {
          startWinDrag(p.x, p.y);
        } else if (draggingWin) {
          stepWinDrag(p.x, p.y);
        } else if (p.moved && zoom > 1.02) {
          panX = Math.max(-120, Math.min(120, panX + dx));
          panY = Math.max(-80, Math.min(80, panY + dy));
          renderZoom();
        }
      }
    } else if (ptrs.size === 2) {
      const [a, b] = [...ptrs.values()];
      const dax = a.x - a.prevX;
      const day = a.y - a.prevY;
      const dbx = b.x - b.prevX;
      const dby = b.y - b.prevY;
      const magA = Math.hypot(dax, day);
      const magB = Math.hypot(dbx, dby);
      // Two-finger parallel slide when both deltas share direction within 30 deg (cos > 0.866).
      if (magA > 0.5 && magB > 0.5) {
        const cos = (dax * dbx + day * dby) / (magA * magB);
        if (cos > 0.866) {
          twoFingerHadAction = true;
          scrollNotepad(-(day + dby) * 0.8);
          return;
        }
      }
      if (twoFingerStartDist > 10) {
        const curDist = dist2(a, b);
        const ratio = curDist / twoFingerStartDist;
        if (Math.abs(ratio - 1) > 0.08) {
          twoFingerHadAction = true;
          setZoom(twoFingerStartZoom * ratio);
        }
      }
    }
  });

  function finishPointer(e: PointerEvent): void {
    if (e.pointerType === 'pen') {
      handlePenUp();
      return;
    }
    const p = ptrs.get(e.pointerId);
    if (!p) return;
    ptrs.delete(e.pointerId);
    clearHold();

    if (tapThenDragging || draggingWin) {
      endWinDrag();
      tapThenDragging = false;
      tapThenDragArmed = false;
      if (ptrs.size === 0) multiPeak = 0;
      return;
    }

    if (ptrs.size === 0) {
      if (multiPeak === 3) {
        toggleKeybar();
      } else if (multiPeak === 2 && !twoFingerHadAction) {
        const pc = mode === 'trackpad' ? cursorClient() : (() => {
          const c0 = padCoords(twoFingerMidX, twoFingerMidY);
          return { x: twoFingerMidX, y: twoFingerMidY, px: c0.px, py: c0.py };
        })();
        performRightClick(pc.x, pc.y, pc.px, pc.py);
      } else if (multiPeak === 1) {
        if (longPressed) {
          const pc = mode === 'trackpad' ? cursorClient() : (() => {
            const c0 = padCoords(p.x, p.y);
            return { x: p.x, y: p.y, px: c0.px, py: c0.py };
          })();
          performRightClick(pc.x, pc.y, pc.px, pc.py);
        } else if (!p.moved) {
          const now = performance.now();
          const isDbl = now - lastTapTime <= DBL_WINDOW_MS && Math.hypot(p.x - lastTapX, p.y - lastTapY) < 28;
          lastTapTime = isDbl ? 0 : now;
          lastTapX = p.x;
          lastTapY = p.y;
          const pc = mode === 'trackpad' ? cursorClient() : (() => {
            const c0 = padCoords(p.x, p.y);
            return { x: p.x, y: p.y, px: c0.px, py: c0.py };
          })();
          performLeftClick(pc.x, pc.y, pc.px, pc.py, isDbl);
        }
      }
      multiPeak = 0;
      longPressed = false;
      tapThenDragArmed = false;
    }
  }

  pad.addEventListener('pointerup', finishPointer);
  pad.addEventListener('pointercancel', finishPointer);

  // Pen inside Touch Lab (direct mode ink on Notepad) --------------------------------------
  function handlePenDown(e: PointerEvent): void {
    pad!.focus({ preventScroll: true });
    if (mode !== 'direct') {
      mode = 'direct';
      for (const b of modeBtns) b.setAttribute('aria-pressed', String(b.dataset.mobMode === 'direct'));
      renderCursor();
    }
    drawPenPoint(e, true);
  }

  function handlePenMove(e: PointerEvent): void {
    if (e.buttons === 0 && !penPrev) return;
    drawPenPoint(e, false);
  }

  function handlePenUp(): void {
    penPrev = null;
  }

  function drawPenPoint(e: PointerEvent, start: boolean): void {
    const pressure = e.pressure > 0 ? e.pressure : 0.5;
    const tx = Math.round(e.tiltX || 0);
    const ty = Math.round(e.tiltY || 0);
    if (penReadout) {
      penReadout.textContent = fill(c.ios.pencilReadout, { p: pressure.toFixed(2), tx, ty });
    }
    if (!winEl) return;
    const ctx = ensureInk();
    if (!ctx) return;
    const wr = winEl.getBoundingClientRect();
    const x = e.clientX - wr.left;
    const y = e.clientY - wr.top;
    const erasing = (e.buttons & 32) !== 0;

    if (x >= 0 && y >= 0 && x <= wr.width && y <= wr.height) {
      if (erasing) {
        ctx.save();
        ctx.globalCompositeOperation = 'destination-out';
        ctx.beginPath();
        ctx.arc(x, y, 10, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      } else {
        ctx.strokeStyle = '#7db8ff';
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
        ctx.lineWidth = 1.2 + pressure * 4.5;
        ctx.beginPath();
        if (start || !penPrev) ctx.moveTo(x, y);
        else ctx.moveTo(penPrev.x, penPrev.y);
        ctx.lineTo(x + 0.01, y + 0.01);
        ctx.stroke();
      }
      penPrev = { x, y };
    } else {
      penPrev = null;
    }

    const now = performance.now();
    if (start || now - lastPenLogAt > 450) {
      lastPenLogAt = now;
      pushLog(erasing ? logTpl.eraser : fill(logTpl.pen, { p: pressure.toFixed(2) }));
    }
  }

  // Wheel fallback on mouse: wheel = two-finger slide, Ctrl+wheel = pinch zoom ------------
  pad.addEventListener(
    'wheel',
    (e) => {
      if (e.ctrlKey) {
        e.preventDefault();
        setZoom(zoom + (e.deltaY < 0 ? 0.2 : -0.2));
      } else if (notepadBody) {
        const before = notepadBody.scrollTop;
        const max = notepadBody.scrollHeight - notepadBody.clientHeight;
        if ((e.deltaY > 0 && before < max - 1) || (e.deltaY < 0 && before > 1)) {
          e.preventDefault();
          scrollNotepad(e.deltaY * 0.6);
        }
      }
    },
    { passive: false },
  );

  // Keyboard fallback on focused pad (DESIGN.md §3.5 hintKeys) ---------------------------
  pad.addEventListener('keydown', (e) => {
    const tgt = e.target as Element;
    if (tgt !== pad && tgt.closest('button')) return;

    const step = e.shiftKey ? 0.08 : 0.04;
    let handled = true;
    switch (e.key) {
      case 'ArrowLeft':
        cursorX = Math.max(0.03, cursorX - step);
        renderCursor();
        break;
      case 'ArrowRight':
        cursorX = Math.min(0.97, cursorX + step);
        renderCursor();
        break;
      case 'ArrowUp':
        cursorY = Math.max(0.04, cursorY - step);
        renderCursor();
        break;
      case 'ArrowDown':
        cursorY = Math.min(0.94, cursorY + step);
        renderCursor();
        break;
      case 'Enter': {
        const cur = cursorClient();
        performLeftClick(cur.x, cur.y, cur.px, cur.py, false);
        break;
      }
      case 'F10':
        if (e.shiftKey) {
          const cur = cursorClient();
          performRightClick(cur.x, cur.y, cur.px, cur.py);
        } else {
          handled = false;
        }
        break;
      case 'ContextMenu': {
        const cur = cursorClient();
        performRightClick(cur.x, cur.y, cur.px, cur.py);
        break;
      }
      case 'PageUp':
        scrollNotepad(-48);
        break;
      case 'PageDown':
        scrollNotepad(48);
        break;
      case '+':
      case '=':
        setZoom(zoom + 0.2);
        break;
      case '-':
      case '_':
        setZoom(zoom - 0.2);
        break;
      case 'Escape':
        hideMenu();
        break;
      default:
        handled = false;
    }
    if (handled) e.preventDefault();
  });

  renderCursor();
  renderWin();
  renderZoom();
}

function initPencilStrip(root: HTMLElement, iosCopy: { pencilReadout: string; pencilNone: string }): void {
  const canvas = root.querySelector<HTMLCanvasElement>('[data-mob-pencil]');
  const readout = root.querySelector<HTMLElement>('[data-mob-pencil-readout]');
  if (!canvas) return;

  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  const W = 440;
  const H = 60;
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  canvas.width = W * dpr;
  canvas.height = H * dpr;
  ctx.scale(dpr, dpr);

  function drawSample(): void {
    if (!ctx) return;
    ctx.clearRect(0, 0, W, H);
    const pts = 48;
    for (let i = 0; i < pts; i++) {
      const t0 = i / pts;
      const t1 = (i + 1) / pts;
      const x0 = 22 + t0 * (W - 44);
      const x1 = 22 + t1 * (W - 44);
      const y0 = H * 0.52 + Math.sin(t0 * Math.PI * 2.4) * 14;
      const y1 = H * 0.52 + Math.sin(t1 * Math.PI * 2.4) * 14;
      const p = 0.2 + 0.8 * Math.sin(t0 * Math.PI);
      ctx.strokeStyle = `rgb(125 184 255 / ${(0.4 + p * 0.55).toFixed(2)})`;
      ctx.lineWidth = 1.4 + p * 4.2;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.moveTo(x0, y0);
      ctx.lineTo(x1, y1);
      ctx.stroke();
    }
  }

  drawSample();

  let drawing = false;
  let clearedForPen = false;
  let prev: { x: number; y: number } | null = null;

  const pointOf = (e: PointerEvent) => {
    const r = canvas.getBoundingClientRect();
    return {
      x: ((e.clientX - r.left) / Math.max(1, r.width)) * W,
      y: ((e.clientY - r.top) / Math.max(1, r.height)) * H,
    };
  };

  canvas.addEventListener('pointerdown', (e) => {
    if (e.pointerType !== 'pen') {
      if (readout) readout.textContent = iosCopy.pencilNone;
      return;
    }
    drawing = true;
    try {
      canvas.setPointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    if (!clearedForPen) {
      clearedForPen = true;
      ctx.clearRect(0, 0, W, H);
    }
    prev = pointOf(e);
  });

  canvas.addEventListener('pointermove', (e) => {
    if (!drawing || e.pointerType !== 'pen') return;
    const pt = pointOf(e);
    const p = e.pressure > 0 ? e.pressure : 0.5;
    const tx = Math.round(e.tiltX || 0);
    const ty = Math.round(e.tiltY || 0);
    const erasing = (e.buttons & 32) !== 0;

    if (readout) {
      readout.textContent = fill(iosCopy.pencilReadout, { p: p.toFixed(2), tx, ty });
    }
    if (erasing) {
      ctx.save();
      ctx.globalCompositeOperation = 'destination-out';
      ctx.beginPath();
      ctx.arc(pt.x, pt.y, 9, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    } else if (prev) {
      ctx.strokeStyle = '#7db8ff';
      ctx.lineCap = 'round';
      ctx.lineWidth = 1.4 + p * 5 + Math.abs(tx) * 0.04;
      ctx.beginPath();
      ctx.moveTo(prev.x, prev.y);
      ctx.lineTo(pt.x, pt.y);
      ctx.stroke();
    }
    prev = pt;
  });

  const endPen = () => {
    drawing = false;
    prev = null;
  };
  canvas.addEventListener('pointerup', endPen);
  canvas.addEventListener('pointercancel', endPen);
}

onReady(() => {
  const root = document.getElementById('mobile');
  if (!root) return;
  nearViewport(root, () => initSection(root));
});
