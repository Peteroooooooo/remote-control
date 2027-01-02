// Locale helpers shared by the layout, nav and sections (DESIGN.md 4.1).
// Pure functions only: no DOM access, so `node --test` can import this file.

import { REPO_URL } from './release.ts';

export type Lang = 'zh' | 'en';
export const LANGS: readonly Lang[] = ['zh', 'en'];

export const HTML_LANG: Record<Lang, string> = { zh: 'zh-CN', en: 'en' };
export const OG_LOCALE: Record<Lang, string> = { zh: 'zh_CN', en: 'en_US' };

/** Pick the `lang` branch of a `{ zh, en }` copy object. */
export function pick<T>(copy: { zh: T; en: T }, lang: Lang): T {
  return copy[lang];
}

function baseUrl(): string {
  // Vite replaces import.meta.env at build time; plain Node (tests) has no env object.
  const env = (import.meta as ImportMeta & { env?: { BASE_URL?: string } }).env;
  return env?.BASE_URL ?? '/';
}

/** Join a site-relative path onto the configured base (e.g. "/remote-control/"). */
export function withBase(path = ''): string {
  const base = baseUrl().replace(/\/?$/, '/');
  return base + path.replace(/^\//, '');
}

/** Home page URL for a language: "/" for zh, "/en/" for en (both under the base). */
export function homePath(lang: Lang): string {
  return withBase(lang === 'zh' ? '' : 'en/');
}

/** URL of the local copy of the interactive lobby demo in the given language. */
export function demoPath(lang: Lang): string {
  return withBase(`demo/?lang=${lang}`);
}

export function otherLang(lang: Lang): Lang {
  return lang === 'zh' ? 'en' : 'zh';
}

/** Replace `{name}` placeholders; unknown placeholders are left as they are. */
export function fill(template: string, vars: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (whole, key: string) =>
    Object.prototype.hasOwnProperty.call(vars, key) ? String(vars[key]) : whole,
  );
}

const HTML_ESCAPES: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};

function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (ch) => HTML_ESCAPES[ch]);
}

/** HTML-escape a copy string, then turn `code` spans into <code>. Use with set:html. */
export function rich(text: string): string {
  return escapeHtml(text).replace(/`([^`]+)`/g, '<code>$1</code>');
}

/** Strip the backticks that mark inline code (for JSON-LD, aria labels, titles). */
export function plain(text: string): string {
  return text.replace(/`/g, '');
}

const numberFormats = new Map<string, Intl.NumberFormat>();

/** Locale number with thousands separators: fmtNumber(41667, 'zh') === '41,667'. */
export function fmtNumber(n: number, lang: Lang, maxFractionDigits = 0): string {
  const key = `${lang}:${maxFractionDigits}`;
  let nf = numberFormats.get(key);
  if (!nf) {
    nf = new Intl.NumberFormat(lang === 'zh' ? 'zh-CN' : 'en-US', {
      maximumFractionDigits: maxFractionDigits,
    });
    numberFormats.set(key, nf);
  }
  return nf.format(n);
}

/**
 * GitHub blob/main URL of a repo document. English pages get the `.en.md` sibling:
 * repoDoc('docs/guides/android.md', 'en') -> …/blob/main/docs/guides/android.en.md
 */
export function repoDoc(path: string, lang: Lang): string {
  let file = path.replace(/^\/+/, '');
  if (lang === 'en' && !/\.en\.md$/i.test(file)) file = file.replace(/\.md$/i, '.en.md');
  return `${REPO_URL}/blob/main/${file}`;
}
