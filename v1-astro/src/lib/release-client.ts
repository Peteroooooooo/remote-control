// Client-side release refresh (DESIGN.md 4.3). Elements opt in with data attributes, so sections
// stay decoupled from this module. Values are platform names (windows | android | ios):
//   data-rc-version="ios"        text  <- version ("0.4.2")
//   data-rc-size="windows"       text  <- formatSize ("20.8 MB")
//   data-rc-date="android"       text  <- formatDate ("2026-11-29")
//   data-rc-href="windows"       href  <- GitHub download URL
//   data-rc-href="windows-cnb"   href  <- CNB mirror URL (windows, android)
//   data-rc-href="ios-release"   href  <- release page of that tag (…/releases/tag/ios-v0.4.2)
//   data-rc-sha="windows"        text  <- shortHash; the element itself or its closest
//                                         [data-copy] ancestor gets the full hash in data-copy
//   data-rc-stars                text  <- star count; the element is un-hidden once known
//   data-rc-stars-label="GitHub 仓库，{n} 个 Star"   aria-label <- template with {n} filled
//   data-rc-stale (with `hidden`) un-hidden once when the live version differs from the build
// Cache: localStorage `rc-releases-v2` for 1 h. Any error or HTTP 403 keeps the build values.
// No DOM access at module top level.

import { classifyOS } from './os-inline.ts';
import {
  REPO,
  RELEASES_URL,
  PLATFORMS,
  formatDate,
  formatSize,
  pickAll,
  shortHash,
  type Asset,
  type GhRelease,
  type Platform,
} from './release.ts';

export type VisitorOS = 'windows' | 'android' | 'ios' | 'other';

/** Same rules as the inline head script (src/lib/os-inline.ts). */
export function detectOS(): VisitorOS {
  const nav = navigator as Navigator & { userAgentData?: { platform?: string } };
  return classifyOS(nav.userAgentData?.platform ?? '', nav.userAgent, nav.maxTouchPoints ?? 0);
}

interface LiveData {
  assets: Record<Platform, Asset | null>;
  stars: number | null;
}

const CACHE_KEY = 'rc-releases-v2';
const CACHE_MS = 60 * 60 * 1000;
const API = `https://api.github.com/repos/${REPO}`;

function readCache(): LiveData | null {
  try {
    const hit = localStorage.getItem(CACHE_KEY);
    if (!hit) return null;
    const parsed = JSON.parse(hit) as { at: number; data: LiveData };
    if (typeof parsed.at === 'number' && Date.now() - parsed.at < CACHE_MS && parsed.data?.assets) {
      return parsed.data;
    }
  } catch {
    /* storage unavailable or corrupt */
  }
  return null;
}

function writeCache(data: LiveData): void {
  try {
    localStorage.setItem(CACHE_KEY, JSON.stringify({ at: Date.now(), data }));
  } catch {
    /* quota or privacy mode */
  }
}

async function loadLive(): Promise<LiveData | null> {
  const cached = readCache();
  if (cached) return cached;
  try {
    const headers = { Accept: 'application/vnd.github+json' };
    const [rels, repo] = await Promise.all([
      fetch(`${API}/releases?per_page=40`, { headers }).then((r) =>
        r.ok ? (r.json() as Promise<GhRelease[]>) : Promise.reject(new Error(String(r.status))),
      ),
      fetch(API, { headers })
        .then((r) => (r.ok ? (r.json() as Promise<{ stargazers_count?: number }>) : null))
        .catch(() => null),
    ]);
    if (!Array.isArray(rels)) return null;
    const data: LiveData = {
      assets: pickAll(rels),
      stars: typeof repo?.stargazers_count === 'number' ? repo.stargazers_count : null,
    };
    writeCache(data);
    return data;
  } catch {
    return null; // offline, rate-limited (403) or blocked: keep the build values silently
  }
}

function each(selector: string, fn: (el: HTMLElement, value: string) => void, attr: string): void {
  for (const el of document.querySelectorAll<HTMLElement>(selector)) fn(el, el.getAttribute(attr) ?? '');
}

function setText(el: HTMLElement, text: string): boolean {
  if (el.textContent === text) return false;
  el.textContent = text;
  return true;
}

function apply(data: LiveData): void {
  const asset = (p: string): Asset | null =>
    (PLATFORMS as readonly string[]).includes(p) ? data.assets[p as Platform] : null;
  let changed = false;

  each('[data-rc-version]', (el, p) => {
    const a = asset(p);
    if (a && el.textContent?.trim() !== a.version) {
      el.textContent = a.version;
      changed = true;
    }
  }, 'data-rc-version');
  each('[data-rc-size]', (el, p) => {
    const a = asset(p);
    if (a) setText(el, formatSize(a.size));
  }, 'data-rc-size');
  each('[data-rc-date]', (el, p) => {
    const a = asset(p);
    if (a) setText(el, formatDate(a.publishedAt));
  }, 'data-rc-date');
  each('[data-rc-href]', (el, value) => {
    const [p, kind] = value.split('-');
    const a = asset(p);
    if (!a || !(el instanceof HTMLAnchorElement)) return;
    const href = kind === 'cnb' ? a.cnbUrl : kind === 'release' ? `${RELEASES_URL}/tag/${a.tag}` : a.url;
    if (href && el.href !== href) el.href = href;
  }, 'data-rc-href');
  each('[data-rc-sha]', (el, p) => {
    const a = asset(p);
    if (!a?.sha256) return;
    setText(el, shortHash(a.sha256));
    const holder = el.closest<HTMLElement>('[data-copy]');
    if (holder) holder.dataset.copy = a.sha256;
  }, 'data-rc-sha');

  if (data.stars !== null) {
    const n = String(data.stars);
    each('[data-rc-stars]', (el) => {
      setText(el, n);
      el.hidden = false;
    }, 'data-rc-stars');
    each('[data-rc-stars-label]', (el, tpl) => {
      el.setAttribute('aria-label', tpl.replace('{n}', n));
    }, 'data-rc-stars-label');
  }

  if (changed) {
    for (const el of document.querySelectorAll<HTMLElement>('[data-rc-stale]')) el.hidden = false;
  }
}

let started = false;

/** Idempotent. Runs on idle; never throws. */
export function initReleaseClient(): void {
  if (started || typeof document === 'undefined') return;
  started = true;
  const root = document.documentElement;
  if (!root.dataset.os) root.dataset.os = detectOS();
  const run = () => {
    void loadLive().then((d) => {
      if (d) apply(d);
    });
  };
  if ('requestIdleCallback' in window) requestIdleCallback(run, { timeout: 3000 });
  else setTimeout(run, 1200);
}
