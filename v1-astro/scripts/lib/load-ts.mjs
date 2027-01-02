// Shared helpers for the QA scripts (DESIGN.md section 6).
//
// - `installTsResolver()` lets Node 24 import the site's TypeScript modules directly. Node strips
//   types on its own; this hook only adds the resolution that Vite/Astro allow and Node does not:
//   extensionless relative imports (`../../lib/i18n`) and `.js` specifiers that point at `.ts`.
// - `listCopyFiles()` finds `src/sections/*/copy.ts` (and optionally `src/lib/ui-copy.ts`).
// - `importTs()` imports one module and returns `{ mod }` or `{ error }` instead of throwing.
// - `walkStrings()` visits every string leaf of a value with a readable path.

import { registerHooks } from 'node:module';
import { existsSync, readdirSync, statSync } from 'node:fs';
import { join, relative, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

/** Project root (the folder that holds package.json). */
export const PROJECT_ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

let resolverInstalled = false;

/** Add `.ts` / `/index.ts` fallbacks for relative imports that Node cannot resolve. */
export function installTsResolver() {
  if (resolverInstalled) return;
  resolverInstalled = true;
  registerHooks({
    resolve(specifier, context, nextResolve) {
      try {
        return nextResolve(specifier, context);
      } catch (err) {
        const isPath = /^(\.{1,2}\/|\/|file:)/.test(specifier);
        if (!isPath || err?.code !== 'ERR_MODULE_NOT_FOUND') throw err;
        const candidates = /\.(m?js)$/.test(specifier)
          ? [specifier.replace(/\.(m?js)$/, '.ts')]
          : [`${specifier}.ts`, `${specifier.replace(/\/$/, '')}/index.ts`];
        for (const candidate of candidates) {
          try {
            return nextResolve(candidate, context);
          } catch {
            // try the next candidate
          }
        }
        throw err;
      }
    },
  });
}

/** Forward-slash path relative to `root`, for messages. */
export function rel(root, file) {
  return relative(root, file).split(sep).join('/');
}

/**
 * Section copy files under `<root>/src/sections/<id>/copy.ts`, sorted by id.
 * Returns `[{ id, file }]`; ui-copy is added as id `ui-copy` when `includeUiCopy` is set.
 */
export function listCopyFiles(root, { includeUiCopy = false } = {}) {
  const out = [];
  const sectionsDir = join(root, 'src', 'sections');
  if (existsSync(sectionsDir)) {
    for (const id of readdirSync(sectionsDir).sort()) {
      const file = join(sectionsDir, id, 'copy.ts');
      if (existsSync(file) && statSync(file).isFile()) out.push({ id, file });
    }
  }
  if (includeUiCopy) {
    const file = join(root, 'src', 'lib', 'ui-copy.ts');
    if (existsSync(file)) out.push({ id: 'ui-copy', file });
  }
  return out;
}

/** Import a TypeScript (or JS) module; never throws. */
export async function importTs(file) {
  installTsResolver();
  try {
    return { mod: await import(pathToFileURL(file).href) };
  } catch (error) {
    return { error };
  }
}

/** One-line description of an import error. */
export function describeError(error) {
  const msg = String(error?.message ?? error).split('\n')[0];
  return error?.code ? `${error.code}: ${msg}` : msg;
}

/**
 * Call `visit(text, path, key)` for every string leaf in `value`.
 * Subtrees under a key in `skipKeys` are not visited. Paths look like `copy.zh.items[3].a`.
 */
export function walkStrings(value, path, visit, skipKeys = new Set(), seen = new WeakSet()) {
  if (typeof value === 'string') {
    visit(value, path);
    return;
  }
  if (value === null || typeof value !== 'object') return;
  if (seen.has(value)) return;
  seen.add(value);
  if (Array.isArray(value)) {
    value.forEach((item, i) => walkStrings(item, `${path}[${i}]`, visit, skipKeys, seen));
    return;
  }
  for (const [key, item] of Object.entries(value)) {
    if (skipKeys.has(key)) continue;
    const childPath = /^[A-Za-z_$][\w$]*$/.test(key) ? `${path}.${key}` : `${path}[${JSON.stringify(key)}]`;
    walkStrings(item, childPath, visit, skipKeys, seen);
  }
}

/** Number of string leaves in a value (0 means a stub such as `{ zh: {}, en: {} }`). */
export function countStrings(value) {
  let n = 0;
  walkStrings(value, '', () => {
    n += 1;
  });
  return n;
}

/** Recursively list files under `dir` whose name passes `filter`; forward-slash paths relative to dir. */
export function listFiles(dir, filter) {
  const out = [];
  const walk = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const full = join(current, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && filter(entry.name)) out.push(rel(dir, full));
    }
  };
  if (existsSync(dir)) walk(dir);
  return out.sort();
}
