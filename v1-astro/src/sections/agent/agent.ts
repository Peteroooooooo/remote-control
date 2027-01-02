// Client logic for section `agent` (DESIGN.md §3.4 + §8.4).
// Uses nearViewport + rafLoop + bindPause + announce from src/lib/motion.ts.
// All timers run on the rafLoop clock (no setTimeout chains for the replay).

import {
  announce,
  bindPause,
  nearViewport,
  onReady,
  onReducedMotionChange,
  onVisible,
  rafLoop,
  reducedMotion,
  type Loop,
} from '../../lib/motion.ts';
import type { Lang } from '../../lib/i18n.ts';
import {
  buildReplayScript,
  EXPLORER_COMMANDS,
  explorerRefusedText,
  explorerTimeoutText,
  explorerWaitingText,
  REPLAY_TOTAL_MS,
  STEP_ANNOUNCE,
  STEP_END_MS,
  type ExplorerCase,
  type ReplayCopy,
  type ReplayEvent,
} from './replay.ts';

interface AgentConfig extends ReplayCopy {
  tabs: readonly string[];
  paneAgent: string;
  controls: { play: string; pause: string; replay: string; step: string; speed: string };
  waiting15: string;
  enterNote: string;
  refusedNote: string;
  popupHint: string;
}

function setupAgent(root: HTMLElement): void {
  const lang: Lang = document.documentElement.lang.startsWith('en') ? 'en' : 'zh';
  const stageEl = root.querySelector<HTMLElement>('[data-agent-config]');
  if (!stageEl?.dataset.agentConfig) return;
  const c = JSON.parse(stageEl.dataset.agentConfig) as AgentConfig;
  const script = buildReplayScript(lang, c);

  // Elements: Replay
  const term = root.querySelector<HTMLElement>('[data-agent-term]');
  const paneTitle = root.querySelector<HTMLElement>('[data-agent-pane-title]');
  const live = root.querySelector<HTMLElement>('[data-agent-live]');
  const playBtn = root.querySelector<HTMLButtonElement>('[data-agent-play]');
  const replayBtn = root.querySelector<HTMLButtonElement>('[data-agent-replay]');
  const stepBtn = root.querySelector<HTMLButtonElement>('[data-agent-step]');
  const speedBtns = [...root.querySelectorAll<HTMLButtonElement>('[data-agent-speed]')];
  const agentTabs = [...root.querySelectorAll<HTMLButtonElement>('[data-agent-tab]')];
  const mobileTabs = [...root.querySelectorAll<HTMLButtonElement>('[data-agent-pane-tab]')];
  const panesWrap = root.querySelector<HTMLElement>('[data-agent-panes]');
  const banner = root.querySelector<HTMLElement>('[data-agent-banner]');
  const bannerText = root.querySelector<HTMLElement>('[data-agent-banner-text]');
  const lanes = root.querySelector<HTMLElement>('[data-agent-lanes]');
  const laneOut = root.querySelector<HTMLElement>('[data-lane-track="out"]');
  const laneErr = root.querySelector<HTMLElement>('[data-lane-track="err"]');
  const laneExit = root.querySelector<HTMLElement>('[data-lane-track="exit"]');
  const laneFile = root.querySelector<HTMLElement>('[data-lane-track="file"]');
  const chipOut = root.querySelector<HTMLElement>('[data-lane-chip="out"]');
  const chipErr = root.querySelector<HTMLElement>('[data-lane-chip="err"]');
  const chipExit = root.querySelector<HTMLElement>('[data-lane-chip="exit"]');
  const chipFile = root.querySelector<HTMLElement>('[data-lane-chip="file"]');
  const progressBar = root.querySelector<HTMLElement>('[data-agent-progress]');
  const ctrlRow = root.querySelector<HTMLElement>('[data-agent-controls]');

  if (!term || !playBtn || !replayBtn || !stepBtn) return;

  // Snapshot SSR rows? No — render deterministically from script so play/pause/step/replay are 100% consistent.
  // Keep SSR markup intact until playback starts or user interacts; at reduced motion keep SSR end state.
  let clockMs = reducedMotion() ? REPLAY_TOTAL_MS : 0;
  let speed: 1 | 2 = 1;
  let running = false;
  let autoplayed = false;
  let renderedCount = 0;
  let activeTypingIndex = -1;
  let lastAnnouncedStep = 0;
  let filePulseUntil = -1;
  let activeNodes: HTMLElement[] = [];

  interface FlyingToken {
    el: HTMLElement;
    startMs: number;
    durMs: number;
    travelPx: number;
  }
  const tokens: FlyingToken[] = [];

  function setBanner(state: 'hidden' | 'full' | 'folded', text?: string): void {
    if (!banner) return;
    banner.dataset.state = state;
    if (text && bannerText) bannerText.textContent = text;
  }

  function clearTokens(): void {
    for (const t of tokens) t.el.remove();
    tokens.length = 0;
    if (laneFile) laneFile.classList.remove('is-pulsing');
    if (chipFile) chipFile.classList.remove('is-flash');
  }

  function flashMobileChip(chip: HTMLElement | null): void {
    if (!chip) return;
    chip.classList.remove('is-flash');
    void chip.offsetWidth;
    chip.classList.add('is-flash');
  }

  function spawnToken(kind: 'out' | 'err' | 'exit', label: string): void {
    const track = kind === 'out' ? laneOut : kind === 'err' ? laneErr : laneExit;
    const chip = kind === 'out' ? chipOut : kind === 'err' ? chipErr : chipExit;
    flashMobileChip(chip);
    if (!track || reducedMotion()) return;
    const pill = document.createElement('span');
    pill.className = `agent-token agent-token--${kind}${kind === 'exit' && label !== 'exit 0' ? ' is-err' : ''}`;
    const trimmed = label.trim().slice(0, 12);
    pill.textContent = trimmed;
    track.append(pill);
    const travelPx = Math.max(40, track.clientWidth - pill.offsetWidth - 16);
    pill.style.transform = `translate3d(${travelPx}px, 0, 0)`;
    tokens.push({ el: pill, startMs: clockMs, durMs: 500, travelPx });
  }

  function makeRow(ev: ReplayEvent): HTMLElement {
    const [, kind, text] = ev;
    if (kind === 'i') {
      const span = document.createElement('span');
      span.className = 't-in';
      span.textContent = '';
      return span;
    }
    if (kind === 'o') {
      const span = document.createElement('span');
      span.className = 't-out';
      span.textContent = text;
      return span;
    }
    if (kind === 'e') {
      const span = document.createElement('span');
      span.className = 't-err';
      span.textContent = text;
      return span;
    }
    if (kind === 'x') {
      const wrap = document.createElement('span');
      wrap.className = 'agent-exit-row';
      const chip = document.createElement('span');
      chip.className = `agent-exit ${text === '0' ? 'agent-exit--ok' : 'agent-exit--err'}`;
      chip.textContent = `exit ${text}`;
      wrap.append(chip);
      return wrap;
    }
    if (kind === 'ui') {
      const span = document.createElement('span');
      span.className = 'agent-skill-desc';
      span.textContent = text;
      return span;
    }
    // kind === 'n'
    const span = document.createElement('span');
    span.className = 't-note';
    span.textContent = text;
    return span;
  }

  function resetReplayVisuals(): void {
    term!.innerHTML = '';
    activeNodes = [];
    renderedCount = 0;
    activeTypingIndex = -1;
    lastAnnouncedStep = 0;
    filePulseUntil = -1;
    setBanner('hidden');
    clearTokens();
  }

  function applyEndState(): void {
    resetReplayVisuals();
    for (let i = 0; i < script.length; i++) {
      const ev = script[i];
      const [tMs, kind, text, pane] = ev;
      if (pane === 'remote' && text.startsWith('banner-show:')) {
        setBanner('full', text.slice('banner-show:'.length));
        continue;
      }
      if (pane === 'remote' && text === 'banner-fold') {
        setBanner('folded');
        continue;
      }
      if (pane === 'lanes') continue;
      const el = makeRow(ev);
      if (kind === 'i') el.textContent = text;
      term!.append(el);
      activeNodes.push(el);
      void tMs;
    }
    renderedCount = script.length;
    clockMs = REPLAY_TOTAL_MS;
    if (progressBar) progressBar.style.setProperty('--p', '1');
    term!.scrollTop = term!.scrollHeight;
  }

  // Average ~32 ms/char (deterministic jitter via char index, 20..44 ms).
  function typingDurationMs(text: string): number {
    let sum = 0;
    for (let i = 0; i < text.length; i++) {
      sum += 32 + (((i * 7 + text.charCodeAt(i)) % 25) - 12);
    }
    return sum;
  }

  function typedPrefixAt(text: string, elapsedMs: number): { shown: string; done: boolean } {
    if (elapsedMs <= 0) return { shown: '', done: false };
    let acc = 0;
    for (let i = 0; i < text.length; i++) {
      const d = 32 + (((i * 7 + text.charCodeAt(i)) % 25) - 12);
      acc += d;
      if (elapsedMs < acc) return { shown: text.slice(0, i), done: false };
    }
    return { shown: text, done: true };
  }

  function syncToClock(spawnVisualTokens: boolean): void {
    while (renderedCount < script.length && script[renderedCount][0] <= clockMs) {
      const ev = script[renderedCount];
      const [tMs, kind, text, pane, step] = ev;
      if (step && step > lastAnnouncedStep && live) {
        lastAnnouncedStep = step;
        announce(live, STEP_ANNOUNCE[lang][step - 1]);
      }
      if (pane === 'remote') {
        if (text.startsWith('banner-show:')) setBanner('full', text.slice('banner-show:'.length));
        else if (text === 'banner-fold') setBanner('folded');
      } else if (pane === 'lanes') {
        if (text === 'file-pulse') {
          filePulseUntil = tMs + 600;
          flashMobileChip(chipFile);
        }
      } else {
        const node = makeRow(ev);
        term!.append(node);
        activeNodes.push(node);
        if (kind === 'i') {
          activeTypingIndex = activeNodes.length - 1;
          // Store metadata on dataset for typing progress
          node.dataset.fullText = text;
          node.dataset.startMs = String(tMs);
          node.dataset.durMs = String(typingDurationMs(text));
        } else if (spawnVisualTokens) {
          if (kind === 'o') spawnToken('out', text);
          else if (kind === 'e') spawnToken('err', text);
          else if (kind === 'x') spawnToken('exit', `exit ${text}`);
        }
        term!.scrollTop = term!.scrollHeight;
      }
      renderedCount += 1;
    }

    // Update active typing line
    if (activeTypingIndex >= 0 && activeNodes[activeTypingIndex]) {
      const node = activeNodes[activeTypingIndex];
      const full = node.dataset.fullText ?? '';
      const start = Number(node.dataset.startMs ?? '0');
      const { shown, done } = typedPrefixAt(full, clockMs - start);
      if (node.textContent !== shown) {
        node.textContent = shown;
        term!.scrollTop = term!.scrollHeight;
      }
      if (done) activeTypingIndex = -1;
    }

    // Update FILE/DATA pulse
    if (laneFile) {
      const pulsing = clockMs >= 0 && clockMs <= filePulseUntil;
      laneFile.classList.toggle('is-pulsing', pulsing);
    }

    // Update flying tokens (500 ms linear right -> left)
    for (let i = tokens.length - 1; i >= 0; i--) {
      const tok = tokens[i];
      const p = (clockMs - tok.startMs) / tok.durMs;
      if (p >= 1 || p < 0) {
        tok.el.remove();
        tokens.splice(i, 1);
      } else {
        const x = (1 - p) * tok.travelPx;
        tok.el.style.transform = `translate3d(${x.toFixed(1)}px, 0, 0)`;
        tok.el.style.opacity = p > 0.85 ? String((1 - p) / 0.15) : '1';
      }
    }

    if (progressBar) {
      progressBar.style.setProperty('--p', String(Math.min(1, Math.max(0, clockMs / REPLAY_TOTAL_MS))));
    }
  }

  let loop: Loop | null = null;

  const target = {
    play() {
      if (reducedMotion()) {
        applyEndState();
        return;
      }
      if (clockMs >= REPLAY_TOTAL_MS) {
        clockMs = 0;
        resetReplayVisuals();
      } else if (renderedCount === 0 && term!.children.length > 0) {
        // First play replaces SSR snapshot cleanly from t=0.
        resetReplayVisuals();
      }
      running = true;
      if (lanes) lanes.dataset.playing = 'true';
      syncToClock(true);
      loop?.start();
    },
    pause() {
      running = false;
      if (lanes) delete lanes.dataset.playing;
      loop?.stop();
    },
    get paused() {
      return !running;
    },
  };

  const unbindPause = bindPause(playBtn, target, {
    pause: c.controls.pause,
    play: c.controls.play,
  });
  playBtn.addEventListener('click', () => {
    syncPauseBtnUI();
  });

  function syncPauseBtnUI(): void {
    const paused = target.paused;
    const labelEl = playBtn!.querySelector<HTMLElement>('[data-label]');
    const text = paused ? c.controls.play : c.controls.pause;
    if (labelEl) labelEl.textContent = text;
    playBtn!.setAttribute('aria-label', text);
    playBtn!.setAttribute('aria-pressed', String(paused));
    playBtn!.dataset.state = paused ? 'paused' : 'playing';
    if (lanes) {
      if (paused) delete lanes.dataset.playing;
      else lanes.dataset.playing = 'true';
    }
  }

  loop = rafLoop(
    root,
    (dtMs) => {
      if (!running) return;
      clockMs = Math.min(REPLAY_TOTAL_MS, clockMs + dtMs * speed);
      syncToClock(true);
      if (clockMs >= REPLAY_TOTAL_MS) {
        running = false;
        if (lanes) delete lanes.dataset.playing;
        loop?.stop();
        syncPauseBtnUI();
      }
    },
    { threshold: 0.05 },
  );

  replayBtn.addEventListener('click', () => {
    if (reducedMotion()) {
      applyEndState();
      return;
    }
    clockMs = 0;
    resetReplayVisuals();
    target.play();
    syncPauseBtnUI();
  });

  stepBtn.addEventListener('click', () => {
    target.pause();
    syncPauseBtnUI();
    if (renderedCount === 0 && clockMs === 0) {
      resetReplayVisuals();
    } else if (clockMs >= REPLAY_TOTAL_MS && renderedCount === script.length) {
      clockMs = STEP_END_MS[0];
      resetReplayVisuals();
      syncToClock(true);
      return;
    }
    const nextEnd = STEP_END_MS.find((ms) => ms > clockMs + 5) ?? REPLAY_TOTAL_MS;
    clockMs = nextEnd;
    syncToClock(true);
  });

  for (const btn of speedBtns) {
    btn.addEventListener('click', () => {
      const s = Number(btn.dataset.agentSpeed) === 2 ? 2 : 1;
      speed = s;
      for (const b of speedBtns) b.setAttribute('aria-pressed', String(b === btn));
    });
  }

  // Claude Code | Codex tab switch (changes only the pane title)
  for (const tab of agentTabs) {
    tab.addEventListener('click', () => {
      for (const t of agentTabs) {
        const sel = t === tab;
        t.setAttribute('aria-selected', String(sel));
        t.tabIndex = sel ? 0 : -1;
      }
      const name = tab.dataset.agentTab ?? c.tabs[0];
      if (paneTitle) paneTitle.textContent = `${name} · ${c.paneAgent}`;
    });
    tab.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
      e.preventDefault();
      const idx = agentTabs.indexOf(tab);
      const next = agentTabs[(idx + (e.key === 'ArrowRight' ? 1 : -1) + agentTabs.length) % agentTabs.length];
      next.click();
      next.focus();
    });
  }

  // Mobile pane tabs (Agent | laptop)
  for (const tab of mobileTabs) {
    tab.addEventListener('click', () => {
      const which = tab.dataset.agentPaneTab === 'remote' ? 'remote' : 'agent';
      for (const t of mobileTabs) {
        const sel = t === tab;
        t.setAttribute('aria-selected', String(sel));
        t.tabIndex = sel ? 0 : -1;
      }
      if (panesWrap) panesWrap.dataset.mobilePane = which;
    });
    tab.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
      e.preventDefault();
      const idx = mobileTabs.indexOf(tab);
      const next = mobileTabs[(idx + (e.key === 'ArrowRight' ? 1 : -1) + mobileTabs.length) % mobileTabs.length];
      next.click();
      next.focus();
    });
  }

  // Keyboard shortcuts on control row: Space toggles play, ArrowRight steps
  ctrlRow?.addEventListener('keydown', (e) => {
    if (e.target instanceof HTMLButtonElement && e.key === ' ') return; // native button click handles Space
    if (e.key === ' ') {
      e.preventDefault();
      playBtn.click();
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      stepBtn.click();
    }
  });

  // Autoplay once when >= 50% visible (unless reduced motion)
  const offVis = onVisible(
    root.querySelector('.agent-panes') ?? root.querySelector('.agent-stage') ?? root,
    (v) => {
      if (v && !autoplayed && !reducedMotion()) {
        autoplayed = true;
        target.play();
        syncPauseBtnUI();
      }
    },
    { threshold: 0.5 },
  );

  if (reducedMotion()) {
    if (lanes) delete lanes.dataset.playing;
    applyEndState();
    syncPauseBtnUI();
  }
  const offRm = onReducedMotionChange((rm) => {
    if (rm) {
      target.pause();
      if (lanes) delete lanes.dataset.playing;
      applyEndState();
      syncPauseBtnUI();
    }
  });

  // ---------------- Exit-code explorer ----------------
  const expRoot = root.querySelector<HTMLElement>('[data-explorer]');
  if (expRoot) {
    const expTabs = [...expRoot.querySelectorAll<HTMLButtonElement>('[data-exp-tab]')];
    const expRun = expRoot.querySelector<HTMLButtonElement>('[data-exp-run]');
    const expTerm = expRoot.querySelector<HTMLElement>('[data-exp-term]');
    const expPopup = expRoot.querySelector<HTMLElement>('[data-consent]');
    const expBar = expPopup?.querySelector<HTMLElement>('[data-consent-bar]');
    const expCount = expPopup?.querySelector<HTMLElement>('[data-consent-count]');
    const expAllow = expPopup?.querySelector<HTMLButtonElement>('[data-consent-answer="allow"]');
    const expDeny = expPopup?.querySelector<HTMLButtonElement>('[data-consent-answer="deny"]');
    const expHint = expRoot.querySelector<HTMLElement>('[data-exp-hint]');
    const expStatus = expRoot.querySelector<HTMLElement>('[data-exp-status]');
    const expBadge10 = expRoot.querySelector<HTMLElement>('[data-exp-badge10]');
    const expLive = expRoot.querySelector<HTMLElement>('[data-exp-live]');

    let activeCase: ExplorerCase = 0;
    let popupActive = false;
    let popupStartPerf = 0;
    let popupRemainMs = 30_000;
    let timeoutTimer: number | null = null;

    const countdownLoop = rafLoop(
      expRoot,
      (dt) => {
        if (!popupActive) return;
        popupRemainMs = Math.max(0, popupRemainMs - dt);
        const ratio = popupRemainMs / 30_000;
        if (expBar) expBar.style.setProperty('--left', ratio.toFixed(4));
        if (expCount) expCount.textContent = String(Math.ceil(popupRemainMs / 1000));
        if (popupRemainMs <= 0) {
          finishTrusted(false, 'timeout');
        }
      },
      { threshold: 0.05 },
    );

    function setPopupDisabled(disabled: boolean): void {
      if (expAllow) expAllow.disabled = disabled;
      if (expDeny) expDeny.disabled = disabled;
    }

    function stopExplorerTimers(): void {
      if (timeoutTimer !== null) {
        clearTimeout(timeoutTimer);
        timeoutTimer = null;
      }
      countdownLoop.stop();
      popupActive = false;
      expPopup?.removeAttribute('data-active');
      setPopupDisabled(true);
      expBadge10?.setAttribute('hidden', '');
    }

    function appendExpLine(cls: string, text: string): void {
      if (!expTerm) return;
      const el = document.createElement('span');
      el.className = cls;
      el.textContent = text;
      expTerm.append(el);
      expTerm.scrollTop = expTerm.scrollHeight;
    }

    function appendExpExit(code: number): void {
      if (!expTerm) return;
      const wrap = document.createElement('span');
      wrap.className = 'agent-exit-row';
      const chip = document.createElement('span');
      chip.className = `agent-exit ${code === 0 ? 'agent-exit--ok' : 'agent-exit--err'}`;
      chip.textContent = `exit ${code}`;
      wrap.append(chip);
      expTerm.append(wrap);
      expTerm.scrollTop = expTerm.scrollHeight;
    }

    function renderIdleCase(idx: ExplorerCase): void {
      stopExplorerTimers();
      activeCase = idx;
      if (expTerm) {
        expTerm.innerHTML = '';
        appendExpLine('t-in', EXPLORER_COMMANDS[idx]);
      }
      expRoot!.dataset.case = String(idx);
      if (expPopup) {
        if (expBar) expBar.style.setProperty('--left', '1');
        if (expCount) expCount.textContent = '30';
      }
      if (expHint) expHint.textContent = '';
      if (expStatus) expStatus.textContent = '';
    }

    function finishTrusted(allowed: boolean, reason?: 'enter' | 'timeout' | 'deny'): void {
      if (!popupActive) return;
      popupActive = false;
      countdownLoop.stop();
      if (expHint) expHint.textContent = '';
      expPopup?.removeAttribute('data-active');
      setPopupDisabled(true);
      if (allowed) {
        appendExpLine('t-out', 'DESKTOP');
        appendExpExit(0);
        if (expStatus) expStatus.textContent = 'exit 0';
        if (expLive) announce(expLive, 'DESKTOP, exit 0', 300);
      } else {
        appendExpLine('t-err', explorerRefusedText(lang));
        appendExpExit(255);
        if (expStatus) expStatus.textContent = c.refusedNote;
        if (expLive) announce(expLive, `${c.refusedNote} (exit 255)`, 300);
        void reason;
      }
    }

    function startTrustedCountdown(): void {
      popupActive = true;
      popupStartPerf = performance.now();
      popupRemainMs = 30_000;
      expPopup?.setAttribute('data-active', '');
      setPopupDisabled(false);
      if (expHint) expHint.textContent = c.popupHint;
      if (expStatus) expStatus.textContent = '';
      if (reducedMotion()) {
        if (expCount) expCount.textContent = '30';
        if (expBar) expBar.style.setProperty('--left', '1');
        return;
      }
      countdownLoop.start();
    }

    function runCase(): void {
      renderIdleCase(activeCase);
      if (activeCase === 0) {
        appendExpLine('t-err', explorerWaitingText(lang));
        startTrustedCountdown();
        if (expLive) announce(expLive, explorerWaitingText(lang), 300);
      } else if (activeCase === 1) {
        appendExpExit(3);
        if (expLive) announce(expLive, 'exit 3', 300);
      } else {
        appendExpLine('t-note', c.waiting15);
        if (reducedMotion()) {
          appendExpLine('t-err', explorerTimeoutText(lang));
          appendExpExit(255);
          if (expLive) announce(expLive, 'exit 255', 300);
        } else {
          expBadge10?.removeAttribute('hidden');
          timeoutTimer = window.setTimeout(() => {
            timeoutTimer = null;
            expBadge10?.setAttribute('hidden', '');
            appendExpLine('t-err', explorerTimeoutText(lang));
            appendExpExit(255);
            if (expLive) announce(expLive, 'exit 255', 300);
          }, 1500);
        }
      }
    }

    for (let i = 0; i < expTabs.length; i++) {
      const tab = expTabs[i];
      tab.addEventListener('click', () => {
        for (const t of expTabs) {
          const sel = t === tab;
          t.setAttribute('aria-selected', String(sel));
          t.tabIndex = sel ? 0 : -1;
        }
        renderIdleCase(i as ExplorerCase);
      });
      tab.addEventListener('keydown', (e) => {
        if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
        e.preventDefault();
        const nextIdx = (i + (e.key === 'ArrowRight' ? 1 : -1) + expTabs.length) % expTabs.length;
        expTabs[nextIdx].click();
        expTabs[nextIdx].focus();
      });
    }

    expRun?.addEventListener('click', runCase);

    expAllow?.addEventListener('click', () => {
      if (!popupActive) return;
      // Mirror consent.rs COOLDOWN: ignore Allow clicks during the first 300 ms
      if (performance.now() - popupStartPerf < 300) return;
      finishTrusted(true);
    });

    expDeny?.addEventListener('click', () => {
      if (!popupActive) return;
      finishTrusted(false, 'deny');
    });

    expRoot.addEventListener('keydown', (e) => {
      if (!popupActive) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        finishTrusted(false, 'deny');
      } else if (e.key === 'Enter' && expPopup?.contains(e.target as Node)) {
        // consent.rs: Enter does nothing (no accidental accept)
        e.preventDefault();
        if (expStatus) expStatus.textContent = c.enterNote;
        if (expLive) announce(expLive, c.enterNote, 300);
      }
    });

    // Show case 0 ready state on load (with popup visible for immediate inspection)
    renderIdleCase(0);
    if (reducedMotion()) {
      appendExpLine('t-err', explorerWaitingText(lang));
      expPopup?.setAttribute('data-active', '');
      setPopupDisabled(false);
      popupActive = true;
      popupStartPerf = 0;
      if (expHint) expHint.textContent = c.popupHint;
      if (expCount) expCount.textContent = '30';
    }
  }

  void offVis;
  void offRm;
  void unbindPause;
  void lanes;
}

onReady(() => {
  const root = document.getElementById('agent');
  if (!root) return;
  nearViewport(root, () => setupAgent(root), '600px 0px');
});
