// Client behaviour for section `connect` (DESIGN.md 3.6):
// 1. Interactive ConsentPopup (300 ms click cooldown, Enter ignored, Esc/close/30 s timeout refuse).
// 2. Lazy-loads `./codes.ts` (+ BLAKE3) near the viewport to drive the live rc1/rcr1 encoder,
//    byte-strip hover/focus inspection, and typo test.

import { announce, nearViewport, onReady, rafLoop, reducedMotion } from '../../lib/motion.ts';
import type { ConnFieldKind, RelayFieldKind } from './codes.ts';

type Lang = 'zh' | 'en';

interface ConnectConfig {
  lang: Lang;
  seconds: number;
  consentReadout: {
    enter: string;
    esc: string;
    timeout: string;
    deny: string;
    allow: string;
    early: string;
  };
  code: {
    fields: Record<ConnFieldKind, string>;
    fieldNotes: Record<ConnFieldKind, string>;
    ok: string;
    checksum: string;
    notBase58: string;
    prefix: string;
    relayFields: Record<RelayFieldKind, string>;
  };
}

const COOLDOWN_MS = 300;
const HEX_TABLE = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, '0'));

function readConfig(root: HTMLElement): ConnectConfig | null {
  const el = root.querySelector<HTMLScriptElement>('[data-connect-config]');
  if (!el?.textContent) return null;
  try {
    return JSON.parse(el.textContent) as ConnectConfig;
  } catch {
    return null;
  }
}

function initConsent(root: HTMLElement, cfg: ConnectConfig): void {
  const openBtn = root.querySelector<HTMLButtonElement>('[data-consent-open]');
  const stage = root.querySelector<HTMLElement>('[data-consent-stage]');
  const popup = stage?.querySelector<HTMLElement>('[data-consent]');
  const countEl = popup?.querySelector<HTMLElement>('[data-consent-count]');
  const barEl = popup?.querySelector<HTMLElement>('[data-consent-bar]');
  const closeEl = popup?.querySelector<HTMLElement>('.consent__close');
  const denyBtn = popup?.querySelector<HTMLButtonElement>('[data-consent-answer="deny"]');
  const allowBtn = popup?.querySelector<HTMLButtonElement>('[data-consent-answer="allow"]');
  const readoutEl = root.querySelector<HTMLElement>('[data-consent-readout]');

  if (!openBtn || !stage || !popup || !countEl || !barEl || !denyBtn || !allowBtn || !readoutEl) return;

  const totalSec = Number(popup.dataset.seconds) || cfg.seconds || 30;
  const totalMs = totalSec * 1000;
  let openedAt = 0;
  let remainingMs = totalMs;
  let lastShownSec = totalSec;
  let isOpen = false;

  const setProgress = (leftMs: number) => {
    const ratio = Math.max(0, Math.min(1, leftMs / totalMs));
    const sec = Math.max(0, Math.ceil(leftMs / 1000));
    barEl.style.setProperty('--left', ratio.toFixed(4));
    if (sec !== lastShownSec) {
      lastShownSec = sec;
      countEl.textContent = String(sec);
    }
  };

  const setStatus = (msg: string) => {
    announce(readoutEl, msg, 0);
  };

  let closePopup = (_reason: keyof ConnectConfig['consentReadout'], _restoreFocus = true) => {};

  const timerLoop = rafLoop(
    stage,
    (dtMs) => {
      if (!isOpen) return;
      remainingMs -= dtMs;
      if (remainingMs <= 0) {
        setProgress(0);
        closePopup('timeout', false);
        return;
      }
      setProgress(remainingMs);
    },
    { fps: 30 },
  );

  closePopup = (reason, restoreFocus = true) => {
    if (!isOpen) return;
    isOpen = false;
    timerLoop.stop();
    stage.hidden = true;
    openBtn.setAttribute('aria-expanded', 'false');
    setStatus(cfg.consentReadout[reason]);
    if (restoreFocus) openBtn.focus({ preventScroll: true });
  };

  const openPopup = () => {
    timerLoop.stop();
    isOpen = true;
    openedAt = performance.now();
    remainingMs = totalMs;
    lastShownSec = totalSec;
    countEl.textContent = String(totalSec);
    barEl.style.setProperty('--left', '1');
    readoutEl.textContent = '';
    stage.hidden = false;
    openBtn.setAttribute('aria-expanded', 'true');
    if (!popup.hasAttribute('tabindex')) popup.setAttribute('tabindex', '-1');
    popup.focus({ preventScroll: true });
    if (!reducedMotion()) {
      timerLoop.start();
    } else {
      openedAt = performance.now() - COOLDOWN_MS - 1;
    }
  };

  if (reducedMotion()) {
    isOpen = true;
    openedAt = performance.now() - COOLDOWN_MS - 1;
    openBtn.setAttribute('aria-expanded', 'true');
  } else {
    stage.hidden = true;
    openBtn.setAttribute('aria-expanded', 'false');
  }

  openBtn.addEventListener('click', () => {
    openPopup();
  });

  const handleAnswer = (answer: 'allow' | 'deny', e: Event) => {
    if (!isOpen) return;
    if (performance.now() - openedAt < COOLDOWN_MS) {
      e.preventDefault();
      setStatus(cfg.consentReadout.early);
      return;
    }
    closePopup(answer);
  };

  allowBtn.addEventListener('click', (e) => handleAnswer('allow', e));
  denyBtn.addEventListener('click', (e) => handleAnswer('deny', e));

  if (closeEl) {
    closeEl.setAttribute('role', 'button');
    closeEl.setAttribute('tabindex', '0');
    closeEl.setAttribute('aria-label', cfg.lang === 'zh' ? '关闭弹窗' : 'Close popup');
    closeEl.addEventListener('click', () => closePopup('deny'));
    closeEl.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        closePopup('deny');
      }
    });
  }

  popup.addEventListener('keydown', (e) => {
    if (!isOpen) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      closePopup('esc');
    } else if (e.key === 'Enter') {
      e.preventDefault();
      setStatus(cfg.consentReadout.enter);
    }
  });
}

async function initCodeLab(root: HTMLElement, cfg: ConnectConfig): Promise<void> {
  const lab = root.querySelector<HTMLElement>('[data-code-lab]');
  if (!lab) return;

  const {
    DEMO_ADDRS,
    DEMO_RELAYS,
    decodeConnCode,
    encodeConnCode,
    encodeRelayCode,
  } = await import('./codes.ts');

  const rc1CodeEl = lab.querySelector<HTMLElement>('[data-rc1-code]');
  const rc1StripEl = lab.querySelector<HTMLElement>('[data-rc1-strip]');
  const rc1NoteTitleEl = lab.querySelector<HTMLElement>('[data-rc1-note-title]');
  const rc1NoteBodyEl = lab.querySelector<HTMLElement>('[data-rc1-note-body]');
  const typoInput = lab.querySelector<HTMLInputElement>('[data-typo-input]');
  const typoStatus = lab.querySelector<HTMLElement>('[data-typo-status]');
  const typoText = lab.querySelector<HTMLElement>('[data-typo-text]');
  const typoLive = lab.querySelector<HTMLElement>('[data-typo-live]');
  const restoreBtn = lab.querySelector<HTMLButtonElement>('[data-typo-restore]');
  const rcr1CodeEl = lab.querySelector<HTMLElement>('[data-rcr1-code]');
  const rcr1StripEl = lab.querySelector<HTMLElement>('[data-rcr1-strip]');
  const segTpl = lab.querySelector<HTMLTemplateElement>('[data-seg-template]');
  const keyRestTpl = lab.querySelector<HTMLTemplateElement>('[data-key-rest-template]');
  const keyEllipsisTpl = lab.querySelector<HTMLTemplateElement>('[data-key-ellipsis-template]');
  const twinSegTpl = lab.querySelector<HTMLTemplateElement>('[data-twin-seg-template]');
  const relayChips = Array.from(lab.querySelectorAll<HTMLButtonElement>('[data-relay-chip]'));
  const noRelayChip = lab.querySelector<HTMLButtonElement>('[data-no-relay]');
  const addrChips = Array.from(lab.querySelectorAll<HTMLButtonElement>('[data-addr-chip]'));

  if (
    !rc1CodeEl ||
    !rc1StripEl ||
    !rc1NoteTitleEl ||
    !rc1NoteBodyEl ||
    !typoInput ||
    !typoStatus ||
    !typoText ||
    !typoLive ||
    !restoreBtn ||
    !rcr1CodeEl ||
    !rcr1StripEl ||
    !segTpl?.content.firstElementChild ||
    !keyRestTpl?.content.firstElementChild ||
    !keyEllipsisTpl?.content.firstElementChild ||
    !twinSegTpl?.content.firstElementChild
  ) {
    return;
  }

  const segProto = segTpl.content.firstElementChild;
  const keyRestProto = keyRestTpl.content.firstElementChild;
  const keyEllipsisProto = keyEllipsisTpl.content.firstElementChild;
  const twinSegProto = twinSegTpl.content.firstElementChild;

  const key = new Uint8Array(32);
  const token = new Uint8Array(8);
  const claim = new Uint8Array(16);
  crypto.getRandomValues(key);
  crypto.getRandomValues(token);
  crypto.getRandomValues(claim);

  const selectedRelays = new Set<string>([DEMO_RELAYS[0].url, DEMO_RELAYS[1].url]);
  let usePublic = false;
  const selectedAddrs = new Set<string>([DEMO_ADDRS[0], DEMO_ADDRS[1]]);

  let currentCode = '';
  let activeField: ConnFieldKind = 'find';
  let userEditedTypo = false;

  const formatHexRange = (bytes: Uint8Array): string => {
    const out: string[] = [];
    for (let i = 0; i < bytes.length; i++) out.push(HEX_TABLE[bytes[i]]);
    return out.join(' ');
  };

  const renderSegBytes = (el: Element, bytes: Uint8Array, isKey: boolean) => {
    if (isKey && bytes.length === 32) {
      const restSpan = keyRestProto.cloneNode(true) as HTMLElement;
      restSpan.textContent = ` ${formatHexRange(bytes.subarray(4))}`;
      const ellipsisSpan = keyEllipsisProto.cloneNode(true) as HTMLElement;
      el.replaceChildren(document.createTextNode(formatHexRange(bytes.subarray(0, 4))), restSpan, ellipsisSpan);
    } else {
      el.textContent = formatHexRange(bytes);
    }
  };

  const syncNote = (kind: ConnFieldKind) => {
    activeField = kind;
    rc1NoteTitleEl.textContent = cfg.code.fields[kind];
    rc1NoteBodyEl.textContent = ` — ${cfg.code.fieldNotes[kind]}`;
    for (const btn of rc1StripEl.querySelectorAll<HTMLButtonElement>('[data-seg-kind]')) {
      btn.setAttribute('aria-pressed', btn.dataset.segKind === kind ? 'true' : 'false');
    }
  };

  const evaluateTypo = () => {
    const res = decodeConnCode(typoInput.value);
    let state: 'ok' | 'err' = 'err';
    let msg: string;
    if (res.ok) {
      state = 'ok';
      msg = cfg.code.ok;
    } else if (res.error === 'prefix') {
      msg = cfg.code.prefix;
    } else if (res.error === 'notBase58') {
      msg = cfg.code.notBase58;
    } else {
      msg = cfg.code.checksum;
    }
    typoStatus.dataset.state = state;
    typoText.textContent = msg;
    announce(typoLive, msg, 2000);
  };

  const renderCodes = (crossfade: boolean) => {
    const relayUrls = DEMO_RELAYS.filter((r) => selectedRelays.has(r.url)).map((r) => r.url);
    const find =
      usePublic || relayUrls.length === 0
        ? ({ kind: 'public', index: 1 } as const)
        : ({ kind: 'relay', urls: relayUrls } as const);
    const addrs = DEMO_ADDRS.filter((a) => selectedAddrs.has(a));

    const rc1 = encodeConnCode({ key, token, find, addrs });
    currentCode = rc1.code;

    const applyText = () => {
      rc1CodeEl.textContent = rc1.code;
    };
    if (crossfade && !reducedMotion()) {
      rc1CodeEl.classList.add('is-updating');
      window.setTimeout(() => {
        applyText();
        rc1CodeEl.classList.remove('is-updating');
      }, 90);
    } else {
      applyText();
    }

    const rc1Frag = document.createDocumentFragment();
    for (const seg of rc1.segments) {
      const btn = segProto.cloneNode(true) as HTMLButtonElement;
      btn.classList.add(`seg--${seg.kind}`);
      btn.dataset.segKind = seg.kind;
      btn.setAttribute('aria-pressed', seg.kind === activeField ? 'true' : 'false');
      const labelEl = btn.querySelector('.seg__label');
      const bytesEl = btn.querySelector('.seg__bytes');
      if (labelEl) labelEl.textContent = cfg.code.fields[seg.kind];
      if (bytesEl) renderSegBytes(bytesEl, seg.bytes, seg.kind === 'key');
      btn.addEventListener('mouseenter', () => syncNote(seg.kind));
      btn.addEventListener('focus', () => syncNote(seg.kind));
      btn.addEventListener('click', () => syncNote(seg.kind));
      rc1Frag.appendChild(btn);
    }
    rc1StripEl.replaceChildren(rc1Frag);
    syncNote(activeField);

    if (!userEditedTypo) {
      typoInput.value = rc1.code;
      typoStatus.dataset.state = 'ok';
      typoText.textContent = cfg.code.ok;
    }

    const twinUrls = relayUrls.length > 0 ? relayUrls : [DEMO_RELAYS[0].url];
    const rcr1 = encodeRelayCode(twinUrls, claim);
    rcr1CodeEl.textContent = rcr1.code;

    const rcr1Frag = document.createDocumentFragment();
    for (const seg of rcr1.segments) {
      const div = twinSegProto.cloneNode(true) as HTMLElement;
      div.classList.add(`seg--relay-${seg.kind}`);
      const labelEl = div.querySelector('.seg__label');
      const bytesEl = div.querySelector('.seg__bytes');
      if (labelEl) labelEl.textContent = cfg.code.relayFields[seg.kind];
      if (bytesEl) renderSegBytes(bytesEl, seg.bytes, false);
      rcr1Frag.appendChild(div);
    }
    rcr1StripEl.replaceChildren(rcr1Frag);
  };

  const syncChips = () => {
    for (const btn of relayChips) {
      const url = btn.dataset.relayChip ?? '';
      btn.setAttribute('aria-pressed', !usePublic && selectedRelays.has(url) ? 'true' : 'false');
    }
    if (noRelayChip) {
      noRelayChip.setAttribute('aria-pressed', usePublic || selectedRelays.size === 0 ? 'true' : 'false');
    }
    for (const btn of addrChips) {
      const addr = btn.dataset.addrChip ?? '';
      btn.setAttribute('aria-pressed', selectedAddrs.has(addr) ? 'true' : 'false');
    }
  };

  for (const btn of relayChips) {
    btn.addEventListener('click', () => {
      const url = btn.dataset.relayChip ?? '';
      if (usePublic) {
        usePublic = false;
        selectedRelays.clear();
        selectedRelays.add(url);
      } else if (selectedRelays.has(url)) {
        selectedRelays.delete(url);
        if (selectedRelays.size === 0) usePublic = true;
      } else {
        selectedRelays.add(url);
      }
      userEditedTypo = false;
      syncChips();
      renderCodes(true);
    });
  }

  noRelayChip?.addEventListener('click', () => {
    usePublic = true;
    userEditedTypo = false;
    syncChips();
    renderCodes(true);
  });

  for (const btn of addrChips) {
    btn.addEventListener('click', () => {
      const addr = btn.dataset.addrChip ?? '';
      if (selectedAddrs.has(addr)) selectedAddrs.delete(addr);
      else if (selectedAddrs.size < 3) selectedAddrs.add(addr);
      userEditedTypo = false;
      syncChips();
      renderCodes(true);
    });
  }

  typoInput.addEventListener('input', () => {
    userEditedTypo = true;
    evaluateTypo();
  });

  restoreBtn.addEventListener('click', () => {
    userEditedTypo = false;
    typoInput.value = currentCode;
    evaluateTypo();
    typoInput.focus({ preventScroll: true });
  });

  syncChips();
  renderCodes(false);
}

onReady(() => {
  const root = document.getElementById('connect');
  if (!root) return;
  const cfg = readConfig(root);
  if (!cfg) return;

  initConsent(root, cfg);
  nearViewport(root, () => initCodeLab(root, cfg));
});
