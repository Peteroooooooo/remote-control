// Shard Lab client controller (DESIGN.md §3.3 + §8.3).
// Loaded lazily near viewport via nearViewport() in Resilience.astro, or self-initialized.

import {
  onReady,
  onVisible,
  rafLoop,
  bindPause,
  announce,
  reducedMotion,
  onReducedMotionChange,
} from '../../lib/motion.ts';
import { fill, fmtNumber, type Lang } from '../../lib/i18n.ts';
import { copy } from './copy.ts';
import {
  encodeShards,
  decodeShards,
  joinShards,
  frameBudget,
  computeFecPct,
  computeParityCount,
  MIN_PARITY,
  RUN_MAX,
  RUN_DECAY,
  BURST_STEP,
  BURST_MAX,
  BURST_DECAY,
} from './rs.ts';

const CROP_W = 160;
const CROP_H = 90;
// Crop region on lobby-devices(-en).png (920x610): full width of the device rows around Laptop.
const CROP_SRC = { x: 264, y: 140, w: 628, h: 353 };

const FLIGHT_MS = 400;
const STAGGER_MS = 6;
const FRAME_INTERVAL_MS = 500; // 2 frames/s
const REBUILD_FLASH_MS = 160;
const MAX_HISTORY = 100;

interface FrameResult {
  n: number;
  k: number;
  p: number;
  pct: number;
  minParity: number;
  burstAllowance: number;
  lostMask: Uint8Array; // 0 = arrived, 1 = lost
  lostCount: number;
  lostDataCount: number;
  ok: boolean;
  rebuiltData: Uint8Array | null;
  resendNeeded: number;
  startTimeMs: number;
  maxFlightMs: number;
  flashUntilMs: number;
}

function getCssColor(styles: CSSStyleDeclaration, name: string, fallback: string): string {
  const v = styles.getPropertyValue(name).trim();
  return v || fallback;
}

function createMulberry(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function makeFallbackCropBytes(): Uint8Array {
  const bytes = new Uint8Array(CROP_W * CROP_H * 4);
  for (let y = 0; y < CROP_H; y++) {
    for (let x = 0; x < CROP_W; x++) {
      const idx = (y * CROP_W + x) * 4;
      // Draw a crisp dark card + sky avatar + text bars matching the lobby row aesthetic
      const inCard = x >= 8 && x < 152 && y >= 14 && y < 76;
      const inAvatar = x >= 18 && x < 42 && y >= 33 && y < 57;
      const inTitle = x >= 50 && x < 92 && y >= 35 && y < 41;
      const inSub = x >= 50 && x < 120 && y >= 47 && y < 52;
      const inBtn = x >= 122 && x < 144 && y >= 36 && y < 54;
      let r = 27, g = 28, b = 32;
      if (inCard) { r = 42; g = 44; b = 49; }
      if (inAvatar) { r = 34; g = 60; b = 104; }
      if (inTitle) { r = 230; g = 231; b = 234; }
      if (inSub) { r = 143; g = 147; b = 155; }
      if (inBtn) { r = 59; g = 127; b = 224; }
      bytes[idx] = r;
      bytes[idx + 1] = g;
      bytes[idx + 2] = b;
      bytes[idx + 3] = 255;
    }
  }
  return bytes;
}

export function initResilience(rootEl?: HTMLElement): void {
  const root = rootEl ?? document.getElementById('resilience');
  if (!root || root.dataset.rcInit === '1') return;
  const canvas = root.querySelector<HTMLCanvasElement>('[data-shard-canvas]');
  if (!canvas) return;
  root.dataset.rcInit = '1';

  const lang: Lang = document.documentElement.lang.startsWith('zh') ? 'zh' : 'en';
  const c = copy[lang].lab;

  const budgetEl = root.querySelector<HTMLElement>('[data-rc-budget]');
  const parityEl = root.querySelector<HTMLElement>('[data-rc-parity]');
  const frameEl = root.querySelector<HTMLElement>('[data-rc-frame]');
  const statsEl = root.querySelector<HTMLElement>('[data-rc-stats]');
  const liveEl = root.querySelector<HTMLElement>('[data-rc-live]');
  const captionEl = root.querySelector<HTMLElement>('[data-rc-caption]');
  const pauseBtn = root.querySelector<HTMLButtonElement>('[data-rc-pause]');
  const stepBtn = root.querySelector<HTMLButtonElement>('[data-rc-step]');
  const resetBtn = root.querySelector<HTMLButtonElement>('[data-rc-reset]');
  const compareBtn = root.querySelector<HTMLButtonElement>('[data-rc-compare]');
  const staticFallback = root.querySelector<HTMLElement>('[data-rc-static]');

  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  // Offscreen canvases for the 160x90 crop & reconstructed receiver output
  const srcCanvas = document.createElement('canvas');
  srcCanvas.width = CROP_W;
  srcCanvas.height = CROP_H;
  const srcCtx = srcCanvas.getContext('2d')!;

  const rxCanvas = document.createElement('canvas');
  rxCanvas.width = CROP_W;
  rxCanvas.height = CROP_H;
  const rxCtx = rxCanvas.getContext('2d')!;
  const rxImageData = rxCtx.createImageData(CROP_W, CROP_H);

  let sourceBytes = makeFallbackCropBytes();
  rxImageData.data.set(sourceBytes);
  rxCtx.putImageData(rxImageData, 0, 0);

  // Hatch pattern cache for parity shards & failed receiver tiles
  let hatchSky: CanvasPattern | null = null;
  let hatchDim: CanvasPattern | null = null;

  const styles = getComputedStyle(document.documentElement);
  const colors = {
    sky: getCssColor(styles, '--sky', '#7db8ff'),
    red: getCssColor(styles, '--red', '#e5534b'),
    dim: getCssColor(styles, '--dim', '#8f939b'),
    faint: getCssColor(styles, '--faint', '#6b6f77'),
    text: getCssColor(styles, '--text', '#e6e7ea'),
    green: getCssColor(styles, '--green', '#3fb950'),
    layer: getCssColor(styles, '--layer', '#222428'),
    desk: getCssColor(styles, '--desk', '#0b0c0f'),
  };

  function makeHatch(stroke: string): CanvasPattern | null {
    const p = document.createElement('canvas');
    p.width = 8;
    p.height = 8;
    const pctx = p.getContext('2d');
    if (!pctx) return null;
    pctx.strokeStyle = stroke;
    pctx.lineWidth = 1.25;
    pctx.beginPath();
    pctx.moveTo(-2, 6);
    pctx.lineTo(6, -2);
    pctx.moveTo(2, 10);
    pctx.lineTo(10, 2);
    pctx.stroke();
    return ctx!.createPattern(p, 'repeat');
  }
  hatchSky = makeHatch(colors.sky);
  hatchDim = makeHatch('rgba(143, 147, 155, 0.45)');

  // Load real lobby screenshot crop asynchronously
  const imgUrl = canvas.dataset.cropSrc;
  if (imgUrl) {
    const img = new Image();
    img.decoding = 'async';
    img.onload = () => {
      const applyBitmap = (bmp: CanvasImageSource) => {
        srcCtx.clearRect(0, 0, CROP_W, CROP_H);
        srcCtx.drawImage(bmp, CROP_SRC.x, CROP_SRC.y, CROP_SRC.w, CROP_SRC.h, 0, 0, CROP_W, CROP_H);
        sourceBytes = new Uint8Array(srcCtx.getImageData(0, 0, CROP_W, CROP_H).data);
        encodeCache.clear();
        if (currentFrame) {
          currentFrame = simulateFrame(currentFrame.n, true);
        } else {
          rxImageData.data.set(sourceBytes);
          rxCtx.putImageData(rxImageData, 0, 0);
        }
        draw(performance.now());
      };
      if ('createImageBitmap' in window) {
        createImageBitmap(img).then(
          (bmp) => {
            applyBitmap(bmp);
            bmp.close();
          },
          () => applyBitmap(img),
        );
      } else {
        applyBitmap(img);
      }
    };
    img.src = imgUrl;
  }

  // Lab parameters (defaults: 20 Mbps, 60 fps, 2% random loss, FEC on)
  let bitrateMbps = 20;
  let fps = 60;
  let lossPct = 2;
  let pattern: 'random' | 'burst' = 'random';
  let compareNoParity = false;

  // Dynamic FEC state across frames
  let frameCounter = 0;
  let burstAllowance = 0;
  let runMemory = 0;
  let history: boolean[] = []; // true = ok, false = resend needed
  let currentFrame: FrameResult | null = null;
  let rng = createMulberry(0x5243_4645);

  // Cache RS encoded shards per (k, parity)
  const encodeCache = new Map<string, ReturnType<typeof encodeShards>>();
  const MAX_CACHE_ENTRIES = 4;

  function getEncoded(k: number, p: number): ReturnType<typeof encodeShards> {
    const key = `${k}:${p}`;
    let cached = encodeCache.get(key);
    if (!cached) {
      if (encodeCache.size >= MAX_CACHE_ENTRIES) {
        const firstKey = encodeCache.keys().next().value;
        if (firstKey !== undefined) encodeCache.delete(firstKey);
      }
      cached = encodeShards(sourceBytes, k, p);
      encodeCache.set(key, cached);
    }
    return cached;
  }

  // Preallocated scratch buffers
  const maxShards = 255;
  const shardDropX = new Float32Array(maxShards);

  function computeCurrentFec(): { bytes: number; k: number; pct: number; minP: number; p: number; burstRounded: number } {
    const { bytes, k } = frameBudget(bitrateMbps, fps);
    if (compareNoParity) {
      return { bytes, k, pct: 0, minP: 0, p: 0, burstRounded: 0 };
    }
    const minP = Math.max(MIN_PARITY, Math.ceil(runMemory));
    const pct = computeFecPct(lossPct, burstAllowance);
    const p = Math.min(255 - k, computeParityCount(k, pct, minP));
    return { bytes, k, pct, minP, p, burstRounded: Math.round(burstAllowance) };
  }

  function updateReadouts(res: FrameResult | null): void {
    const { bytes, k, pct, minP, p, burstRounded } = computeCurrentFec();
    if (budgetEl) {
      budgetEl.textContent = fill(c.budget, {
        bytes: fmtNumber(bytes, lang),
        k: fmtNumber(k, lang),
      });
    }
    if (parityEl) {
      if (compareNoParity) {
        parityEl.textContent = c.compare;
      } else {
        parityEl.textContent = fill(c.parity, {
          pct,
          loss: lossPct,
          burst: burstRounded,
          p: fmtNumber(p, lang),
          min: fmtNumber(minP, lang),
        });
      }
    }
    if (captionEl) {
      captionEl.textContent = fill(c.caption, { k: fmtNumber(k, lang) });
    }
    if (res && frameEl) {
      if (res.ok) {
        frameEl.textContent = fill(c.frameOk, {
          n: fmtNumber(res.n, lang),
          k: fmtNumber(res.k, lang),
          p: fmtNumber(res.p, lang),
          lost: fmtNumber(res.lostCount, lang),
        });
        frameEl.dataset.state = 'ok';
      } else {
        frameEl.textContent = fill(c.frameResend, {
          n: fmtNumber(res.n, lang),
          k: fmtNumber(res.k, lang),
          p: fmtNumber(res.p, lang),
          lost: fmtNumber(res.lostCount, lang),
          m: fmtNumber(res.resendNeeded, lang),
        });
        frameEl.dataset.state = 'resend';
      }
    }
    if (statsEl || liveEl) {
      const total = history.length;
      const okCount = history.reduce((acc, v) => acc + (v ? 1 : 0), 0);
      const resendCount = total - okCount;
      const statsText = fill(c.stats, {
        total: fmtNumber(total, lang),
        ok: fmtNumber(okCount, lang),
        resend: fmtNumber(resendCount, lang),
      });
      if (statsEl) statsEl.textContent = statsText;
      if (liveEl) announce(liveEl, statsText, 4000);
    }
  }

  function simulateFrame(forcedN?: number, previewOnly = false): FrameResult {
    const now = performance.now();
    const { k, pct, minP, p } = computeCurrentFec();
    const total = k + p;
    const n = forcedN ?? ++frameCounter;
    const lostMask = new Uint8Array(total);
    const prob = lossPct / 100;

    if (prob > 0) {
      if (pattern === 'random') {
        for (let i = 0; i < total; i++) {
          if (rng() < prob) lostMask[i] = 1;
        }
      } else {
        // Runs of 8: each shard starts a burst of 8 with probability p / 8.
        const burstStartProb = prob / 8;
        let i = 0;
        while (i < total) {
          if (rng() < burstStartProb) {
            for (let j = 0; j < 8 && i + j < total; j++) {
              lostMask[i + j] = 1;
            }
            i += 8;
          } else {
            i += 1;
          }
        }
      }
    }

    let lostCount = 0;
    let lostDataCount = 0;
    let maxRun = 0;
    let curRun = 0;
    for (let i = 0; i < total; i++) {
      if (lostMask[i]) {
        lostCount += 1;
        if (i < k) lostDataCount += 1;
        curRun += 1;
        if (curRun > maxRun) maxRun = curRun;
      } else {
        curRun = 0;
      }
    }

    const encoded = getEncoded(k, p);
    const recv: (Uint8Array | null)[] = new Array(total);
    for (let i = 0; i < total; i++) {
      if (lostMask[i]) {
        recv[i] = null;
      } else {
        recv[i] = i < k ? encoded.data[i] : encoded.parity[i - k];
      }
    }

    const decoded = decodeShards(recv, k, p);
    const ok = decoded !== null;
    const rebuiltData = decoded ? joinShards(decoded, sourceBytes.length) : null;
    const resendNeeded = ok ? 0 : Math.max(0, k - (total - lostCount));

    // Update receiver bitmap pixels per tile
    if (rebuiltData) {
      rxImageData.data.set(rebuiltData);
      rxCtx.putImageData(rxImageData, 0, 0);
    } else {
      // Keep arrived data tiles updated; lost data tiles are covered by hatched overlay in draw()
      for (let i = 0; i < k; i++) {
        if (!lostMask[i]) {
          const start = i * encoded.shardLen;
          const end = Math.min(sourceBytes.length, start + encoded.shardLen);
          rxImageData.data.set(encoded.data[i].subarray(0, end - start), start);
        }
      }
      rxCtx.putImageData(rxImageData, 0, 0);
    }

    if (!previewOnly) {
      history.push(ok);
      if (history.length > MAX_HISTORY) history.shift();

      // Advance stream time by 1 / fps and apply burst/run decay + increments (facts D8b)
      const dtSec = 1 / fps;
      burstAllowance = Math.max(0, burstAllowance - BURST_DECAY * dtSec);
      runMemory = Math.max(0, runMemory - RUN_DECAY * dtSec);
      if (!compareNoParity) {
        if (!ok) {
          burstAllowance = Math.min(BURST_MAX, burstAllowance + BURST_STEP);
        }
        runMemory = Math.max(runMemory, Math.min(RUN_MAX, maxRun));
      }
    }

    // Seed drop trajectory jitter per shard
    for (let i = 0; i < total; i++) {
      shardDropX[i] = ((i % 5) - 2) * 3;
    }

    const maxFlightMs = (total - 1) * STAGGER_MS + FLIGHT_MS;
    const res: FrameResult = {
      n,
      k,
      p,
      pct,
      minParity: minP,
      burstAllowance: Math.round(burstAllowance),
      lostMask,
      lostCount,
      lostDataCount,
      ok,
      rebuiltData,
      resendNeeded,
      startTimeMs: now,
      maxFlightMs,
      flashUntilMs: now + maxFlightMs + REBUILD_FLASH_MS,
    };
    updateReadouts(res);
    return res;
  }

  // Canvas layout & drawing
  let cssWidth = 640;
  let cssHeight = 360;
  let dpr = 1;

  function resizeCanvas(): void {
    const rect = canvas!.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    cssWidth = rect.width;
    cssHeight = rect.height;
    dpr = Math.min(window.devicePixelRatio || 1, 2);
    const pw = Math.round(cssWidth * dpr);
    const ph = Math.round(cssHeight * dpr);
    if (canvas!.width !== pw || canvas!.height !== ph) {
      canvas!.width = pw;
      canvas!.height = ph;
    }
  }

  function tileGridCols(k: number): { cols: number; rows: number } {
    // Choose near-16:9 tile grid that fits k tiles cleanly
    const cols = Math.max(1, Math.ceil(Math.sqrt(k * (16 / 9))));
    const rows = Math.max(1, Math.ceil(k / cols));
    return { cols, rows };
  }

  function draw(nowMs: number): void {
    resizeCanvas();
    const w = cssWidth;
    const h = cssHeight;
    const c2d = ctx!;
    c2d.save();
    c2d.scale(dpr, dpr);
    c2d.clearRect(0, 0, w, h);

    const frame = currentFrame;
    if (!frame) {
      c2d.restore();
      return;
    }

    const padX = Math.max(12, Math.round(w * 0.03));
    const padY = Math.max(10, Math.round(h * 0.035));
    const innerW = w - padX * 2;
    const isReduced = reducedMotion();

    // Three bands: Sender (top), Link (middle), Receiver (bottom)
    const senderTop = padY;
    const totalShards = frame.k + frame.p;
    const maxCols = 32;
    const shardRows = Math.ceil(totalShards / maxCols);
    const colsPerRow = Math.min(totalShards, maxCols);
    const gap = totalShards > 96 ? 2 : 3;
    const cellW = Math.max(4, Math.min(18, Math.floor((innerW - (colsPerRow - 1) * gap) / colsPerRow)));
    const cellH = Math.max(4, Math.min(13, Math.floor(cellW * 0.72)));
    const gridW = colsPerRow * cellW + (colsPerRow - 1) * gap;
    const gridX = padX + Math.floor((innerW - gridW) / 2);
    const senderH = shardRows * cellH + Math.max(0, shardRows - 1) * gap;

    // Receiver image size at bottom: aspect 16:9, leaving room for sender + link bands
    const minLinkH = Math.max(44, Math.round(h * 0.16));
    const availableForRx = Math.max(72, h - padY * 2 - senderH - minLinkH - 20);
    const rxMaxH = Math.min(availableForRx, Math.floor(h * 0.48));
    const rxMaxW = innerW;
    let rxH = Math.min(rxMaxH, Math.floor((rxMaxW * 9) / 16));
    let rxW = Math.floor((rxH * 16) / 9);
    if (rxW > rxMaxW) {
      rxW = rxMaxW;
      rxH = Math.floor((rxW * 9) / 16);
    }
    const rxX = padX + Math.floor((innerW - rxW) / 2);
    const rxY = h - padY - rxH;

    const linkTop = senderTop + senderH + 10;
    const linkBottom = rxY - 10;
    const linkH = Math.max(28, linkBottom - linkTop);

    // 1. Sender band: shard cells in rows of up to 32
    // Batch filled data shards
    c2d.fillStyle = colors.sky;
    for (let i = 0; i < frame.k; i++) {
      const col = i % maxCols;
      const row = Math.floor(i / maxCols);
      const sx = gridX + col * (cellW + gap);
      const sy = senderTop + row * (cellH + gap);
      c2d.fillRect(sx, sy, cellW, cellH);
    }
    // Parity shards: sky outline + 45 deg hatching
    if (frame.p > 0) {
      if (hatchSky) {
        c2d.fillStyle = hatchSky;
        for (let i = frame.k; i < totalShards; i++) {
          const col = i % maxCols;
          const row = Math.floor(i / maxCols);
          const sx = gridX + col * (cellW + gap);
          const sy = senderTop + row * (cellH + gap);
          c2d.fillRect(sx, sy, cellW, cellH);
        }
      }
      c2d.strokeStyle = colors.sky;
      c2d.lineWidth = 1;
      for (let i = frame.k; i < totalShards; i++) {
        const col = i % maxCols;
        const row = Math.floor(i / maxCols);
        const sx = gridX + col * (cellW + gap);
        const sy = senderTop + row * (cellH + gap);
        c2d.strokeRect(sx + 0.5, sy + 0.5, Math.max(1, cellW - 1), Math.max(1, cellH - 1));
      }
    }

    // 2. Link band: shards falling from sender to receiver (or instant end-state under reduced motion)
    const elapsed = isReduced ? frame.maxFlightMs + REBUILD_FLASH_MS + 10 : Math.max(0, nowMs - frame.startTimeMs);

    // Resend return lane (T_RESEND) right-to-left when parity wasn't enough
    if (!frame.ok) {
      const laneY = linkTop + Math.round(linkH * 0.72);
      c2d.save();
      c2d.strokeStyle = colors.dim;
      c2d.lineWidth = 1.25;
      c2d.setLineDash([4, 4]);
      c2d.beginPath();
      c2d.moveTo(rxX + rxW - 8, laneY);
      c2d.lineTo(rxX + 8, laneY);
      c2d.stroke();
      c2d.setLineDash([]);
      // Arrowhead pointing left (to sender)
      c2d.beginPath();
      c2d.moveTo(rxX + 13, laneY - 3.5);
      c2d.lineTo(rxX + 7, laneY);
      c2d.lineTo(rxX + 13, laneY + 3.5);
      c2d.stroke();
      c2d.fillStyle = colors.dim;
      c2d.font = '500 10px "Cascadia Mono Variable", monospace';
      c2d.textAlign = 'right';
      c2d.fillText('T_RESEND', rxX + rxW - 8, laneY - 5);
      c2d.restore();
    }

    const shardDropStart = 0.25;
    for (let i = 0; i < totalShards; i++) {
      const col = i % maxCols;
      const sx = gridX + col * (cellW + gap);
      const tx = rxX + Math.round(((i + 0.5) / totalShards) * rxW - cellW / 2);
      const tShard = (elapsed - i * STAGGER_MS) / FLIGHT_MS;
      const lost = frame.lostMask[i] === 1;

      if (isReduced) {
        // Static summary in link: show lost markers mid-lane cleanly
        if (lost) {
          const lx = sx;
          const ly = linkTop + Math.round(linkH * 0.42);
          c2d.fillStyle = colors.red;
          c2d.fillRect(lx, ly, cellW, cellH);
          c2d.strokeStyle = colors.desk;
          c2d.lineWidth = 1.2;
          c2d.beginPath();
          c2d.moveTo(lx + 1, ly + 1);
          c2d.lineTo(lx + cellW - 1, ly + cellH - 1);
          c2d.moveTo(lx + cellW - 1, ly + 1);
          c2d.lineTo(lx + 1, ly + cellH - 1);
          c2d.stroke();
        }
        continue;
      }

      if (tShard <= 0) continue;

      if (!lost && tShard < 1) {
        const py = linkTop + tShard * (linkH - cellH);
        const px = sx + (tx - sx) * tShard;
        if (i < frame.k) {
          c2d.fillStyle = colors.sky;
          c2d.fillRect(px, py, cellW, cellH);
        } else {
          if (hatchSky) {
            c2d.fillStyle = hatchSky;
            c2d.fillRect(px, py, cellW, cellH);
          }
          c2d.strokeStyle = colors.sky;
          c2d.lineWidth = 1;
          c2d.strokeRect(px + 0.5, py + 0.5, Math.max(1, cellW - 1), Math.max(1, cellH - 1));
        }
      } else if (lost) {
        // Lost shard turns red around shardDropStart and falls out with gravity
        const clampedT = Math.min(1.15, tShard);
        if (clampedT < 1.15) {
          const fallT = Math.max(0, clampedT - shardDropStart);
          const py = linkTop + Math.min(clampedT, shardDropStart) * (linkH - cellH) + fallT * fallT * linkH * 1.1;
          const px = sx + (tx - sx) * Math.min(clampedT, shardDropStart) + shardDropX[i] * fallT;
          const alpha = Math.max(0, 1 - fallT * 1.1);
          if (alpha > 0.05 && py < rxY - 2) {
            c2d.save();
            c2d.globalAlpha = alpha;
            c2d.fillStyle = colors.red;
            c2d.fillRect(px, py, cellW, cellH);
            c2d.strokeStyle = colors.desk;
            c2d.lineWidth = 1.2;
            c2d.beginPath();
            c2d.moveTo(px + 1, py + 1);
            c2d.lineTo(px + cellW - 1, py + cellH - 1);
            c2d.moveTo(px + cellW - 1, py + 1);
            c2d.lineTo(px + 1, py + cellH - 1);
            c2d.stroke();
            c2d.restore();
          }
        }
      }
    }

    // 3. Receiver band: 160x90 crop drawn crisp (pixelated) and split into k tiles
    c2d.save();
    c2d.imageSmoothingEnabled = false;
    c2d.drawImage(rxCanvas, rxX, rxY, rxW, rxH);
    c2d.restore();

    const { cols, rows } = tileGridCols(frame.k);
    const tw = rxW / cols;
    const th = rxH / rows;

    const flashActive = !isReduced && nowMs < frame.flashUntilMs;

    for (let i = 0; i < frame.k; i++) {
      const tc = i % cols;
      const tr = Math.floor(i / cols);
      const tx = rxX + tc * tw;
      const ty = rxY + tr * th;
      const arrivedAt = i * STAGGER_MS + FLIGHT_MS;
      const shardArrived = isReduced || elapsed >= arrivedAt;
      const lost = frame.lostMask[i] === 1;

      if (!lost && !shardArrived) {
        // Still waiting for shard in flight: dim mask
        c2d.fillStyle = 'rgba(11, 12, 15, 0.55)';
        c2d.fillRect(tx, ty, tw, th);
      } else if (lost) {
        if (frame.ok) {
          // Wait until parity shards arrive before flashing & revealing rebuilt tile
          const allArrived = isReduced || elapsed >= frame.maxFlightMs;
          if (!allArrived) {
            c2d.fillStyle = 'rgba(11, 12, 15, 0.78)';
            c2d.fillRect(tx, ty, tw, th);
          } else if (flashActive) {
            c2d.fillStyle = 'rgba(125, 184, 255, 0.62)';
            c2d.fillRect(tx, ty, tw, th);
          }
          if (allArrived) {
            c2d.strokeStyle = 'rgba(125, 184, 255, 0.75)';
            c2d.lineWidth = 1;
            c2d.strokeRect(tx + 0.5, ty + 0.5, Math.max(1, tw - 1), Math.max(1, th - 1));
          }
        } else {
          // Cannot rebuild: stays hatched --dim until resend arrives
          c2d.fillStyle = 'rgba(11, 12, 15, 0.84)';
          c2d.fillRect(tx, ty, tw, th);
          if (hatchDim) {
            c2d.fillStyle = hatchDim;
            c2d.fillRect(tx, ty, tw, th);
          }
          c2d.strokeStyle = 'rgba(143, 147, 155, 0.55)';
          c2d.lineWidth = 1;
          c2d.strokeRect(tx + 0.5, ty + 0.5, Math.max(1, tw - 1), Math.max(1, th - 1));
        }
      }
    }

    // Subtle tile grid lines over the receiver image
    c2d.strokeStyle = 'rgba(255, 255, 255, 0.045)';
    c2d.lineWidth = 1;
    for (let i = 0; i < frame.k; i++) {
      const tc = i % cols;
      const tr = Math.floor(i / cols);
      c2d.strokeRect(rxX + tc * tw + 0.5, rxY + tr * th + 0.5, Math.max(1, tw - 1), Math.max(1, th - 1));
    }
    c2d.strokeStyle = 'rgba(255, 255, 255, 0.1)';
    c2d.strokeRect(rxX + 0.5, rxY + 0.5, rxW - 1, rxH - 1);

    c2d.restore();
  }

  // Controls wiring
  function bindRadioGroup(
    attr: string,
    onChange: (val: string) => void,
  ): void {
    const group = root!.querySelector<HTMLElement>(`[${attr}]`);
    if (!group) return;
    const buttons = [...group.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    const select = (btn: HTMLButtonElement) => {
      for (const b of buttons) {
        const active = b === btn;
        b.setAttribute('aria-checked', String(active));
        b.tabIndex = active ? 0 : -1;
      }
      onChange(btn.dataset.val ?? '');
    };
    group.addEventListener('click', (e) => {
      const btn = e.target instanceof Element ? e.target.closest<HTMLButtonElement>('[role="radio"]') : null;
      if (btn && group.contains(btn)) select(btn);
    });
    group.addEventListener('keydown', (e) => {
      const cur = document.activeElement instanceof HTMLButtonElement ? buttons.indexOf(document.activeElement) : -1;
      if (cur < 0) return;
      let next = -1;
      if (e.key === 'ArrowRight' || e.key === 'ArrowDown') next = (cur + 1) % buttons.length;
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') next = (cur - 1 + buttons.length) % buttons.length;
      else if (e.key === 'Home') next = 0;
      else if (e.key === 'End') next = buttons.length - 1;
      if (next >= 0) {
        e.preventDefault();
        buttons[next].focus();
        select(buttons[next]);
      }
    });
  }

  let animStartMs = 0;
  let stepLoop: ReturnType<typeof rafLoop> | null = null;
  let accumMs = 0;
  let paused = reducedMotion();

  const loop = rafLoop(
    canvas,
    (dtMs, nowMs) => {
      if (reducedMotion()) {
        accumMs += dtMs;
        if (accumMs >= 2000) {
          accumMs = 0;
          currentFrame = simulateFrame();
          draw(nowMs);
        }
        return;
      }

      accumMs += dtMs;
      if (accumMs >= FRAME_INTERVAL_MS || !currentFrame) {
        accumMs = currentFrame ? accumMs % FRAME_INTERVAL_MS : 0;
        currentFrame = simulateFrame();
      }
      draw(nowMs);
    },
    { threshold: 0.1 },
  );

  // One-shot rAF loop for single-step / control changes while paused (stops when shards settle).
  stepLoop = rafLoop(
    canvas,
    (_dtMs, nowMs) => {
      draw(nowMs);
      const done =
        reducedMotion() ||
        !currentFrame ||
        nowMs >= Math.max(currentFrame.flashUntilMs, animStartMs + currentFrame.maxFlightMs + REBUILD_FLASH_MS + 30);
      if (done) stepLoop?.stop();
    },
    { threshold: 0.1 },
  );

  function triggerImmediateFrame(): void {
    accumMs = 0;
    currentFrame = simulateFrame();
    animStartMs = currentFrame.startTimeMs;
    draw(animStartMs);
    if (!loop.running && !reducedMotion()) {
      stepLoop?.start();
    }
  }

  bindRadioGroup('data-rc-group="rate"', (v) => {
    bitrateMbps = Number(v) || 20;
    triggerImmediateFrame();
  });
  bindRadioGroup('data-rc-group="fps"', (v) => {
    fps = Number(v) || 60;
    triggerImmediateFrame();
  });
  bindRadioGroup('data-rc-group="loss"', (v) => {
    lossPct = Number(v);
    if (!Number.isFinite(lossPct)) lossPct = 2;
    triggerImmediateFrame();
  });
  bindRadioGroup('data-rc-group="pattern"', (v) => {
    pattern = v === 'burst' ? 'burst' : 'random';
    triggerImmediateFrame();
  });

  if (compareBtn) {
    compareBtn.addEventListener('click', () => {
      compareNoParity = !compareNoParity;
      compareBtn.setAttribute('aria-pressed', String(compareNoParity));
      triggerImmediateFrame();
    });
  }

  if (stepBtn) {
    stepBtn.addEventListener('click', () => {
      triggerImmediateFrame();
    });
  }

  if (resetBtn) {
    resetBtn.addEventListener('click', () => {
      frameCounter = 0;
      burstAllowance = 0;
      runMemory = 0;
      history = [];
      rng = createMulberry(0x5243_4645);
      // Re-draw clean source pixels on receiver canvas before simulating frame 1
      rxImageData.data.set(sourceBytes);
      rxCtx.putImageData(rxImageData, 0, 0);
      triggerImmediateFrame();
    });
  }

  if (pauseBtn) {
    bindPause(
      pauseBtn,
      {
        play: () => {
          paused = false;
          stepLoop?.stop();
          loop.start();
        },
        pause: () => {
          paused = true;
          loop.stop();
        },
        get paused() {
          return paused;
        },
      },
      { pause: c.pause, play: c.play },
    );
  }

  // Hide static no-JS fallback once JS canvas takes over
  if (staticFallback) staticFallback.hidden = true;
  canvas.hidden = false;

  // Initial deterministic frame (frame 1 at defaults)
  currentFrame = simulateFrame();
  draw(performance.now());

  onVisible(
    root,
    (visible) => {
      if (visible && !paused) {
        if (!loop.running) loop.start();
      } else if (!visible && loop.running) {
        loop.stop();
        stepLoop?.stop();
      }
      if (pauseBtn) {
        const text = paused ? c.play : c.pause;
        const lbl = pauseBtn.querySelector<HTMLElement>('[data-label]');
        if (lbl) lbl.textContent = text;
        pauseBtn.setAttribute('aria-pressed', String(paused));
        pauseBtn.dataset.state = paused ? 'paused' : 'playing';
      }
    },
    { threshold: 0.4 },
  );

  onReducedMotionChange((reduced) => {
    if (reduced) {
      paused = true;
      loop.stop();
      stepLoop?.stop();
    }
    if (pauseBtn) {
      const text = paused ? c.play : c.pause;
      const lbl = pauseBtn.querySelector<HTMLElement>('[data-label]');
      if (lbl) lbl.textContent = text;
      pauseBtn.setAttribute('aria-pressed', String(paused));
      pauseBtn.dataset.state = paused ? 'paused' : 'playing';
    }
    draw(performance.now());
  });

  window.addEventListener('resize', () => {
    draw(performance.now());
  }, { passive: true });
}

onReady(() => {
  initResilience();
});
