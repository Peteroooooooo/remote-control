// @ts-check
import { defineConfig, fontProviders } from 'astro/config';

const site = process.env.SITE_URL || 'https://peteroooooooo.github.io';
const base = process.env.BASE_PATH || '/';

// unicode-range values copied from the @fontsource-variable CSS files of the same files.
const LATIN_RANGE = [
  'U+0000-00FF', 'U+0131', 'U+0152-0153', 'U+02BB-02BC', 'U+02C6', 'U+02DA', 'U+02DC', 'U+0304',
  'U+0308', 'U+0329', 'U+2000-206F', 'U+20AC', 'U+2122', 'U+2191', 'U+2193', 'U+2212', 'U+2215',
  'U+FEFF', 'U+FFFD',
];
// Box drawing and block elements for the relay TUI replica; downloaded only when used.
const SYMBOLS2_RANGE = ['U+2000-2001', 'U+2004-2008', 'U+200A', 'U+23B8-23BD', 'U+2500-259F'];

export default defineConfig({
  site,
  base,
  trailingSlash: 'always',
  output: 'static',
  build: { inlineStylesheets: 'auto' },
  i18n: {
    locales: ['zh', 'en'],
    defaultLocale: 'zh',
    routing: { prefixDefaultLocale: false },
  },
  // DESIGN.md 1.3: Latin display + mono, self-hosted. CJK text uses system fonts.
  // Emit with <Font cssVariable="--font-mona" /> and <Font cssVariable="--font-cascadia" />.
  fonts: [
    {
      provider: fontProviders.local(),
      name: 'Mona Sans',
      cssVariable: '--font-mona',
      fallbacks: ['sans-serif'],
      optimizedFallbacks: true,
      options: {
        variants: [
          {
            // wght axis only (200-900); the 98 KB wdth file is not used.
            src: ['@fontsource-variable/mona-sans/files/mona-sans-latin-wght-normal.woff2'],
            weight: '200 900',
            style: 'normal',
            display: 'swap',
            unicodeRange: /** @type {[string, ...string[]]} */ (LATIN_RANGE),
          },
        ],
      },
    },
    {
      provider: fontProviders.local(),
      name: 'Cascadia Mono',
      cssVariable: '--font-cascadia',
      fallbacks: ['monospace'],
      optimizedFallbacks: true,
      options: {
        variants: [
          {
            src: ['@fontsource-variable/cascadia-mono/files/cascadia-mono-latin-wght-normal.woff2'],
            weight: '200 700',
            style: 'normal',
            display: 'swap',
            unicodeRange: /** @type {[string, ...string[]]} */ (LATIN_RANGE),
          },
          {
            src: ['@fontsource-variable/cascadia-mono/files/cascadia-mono-symbols2-wght-normal.woff2'],
            weight: '200 700',
            style: 'normal',
            display: 'swap',
            unicodeRange: /** @type {[string, ...string[]]} */ (SYMBOLS2_RANGE),
          },
        ],
      },
    },
  ],
  vite: {
    build: { target: 'es2022' },
  },
});
