# scripts/

QA and tooling scripts for the site. The checks implement DESIGN.md section 6; the budgets come
from DESIGN.md section 5. All scripts are plain Node 24 ES modules with no build step.

| npm script | Script | Checks | Needs |
|---|---|---|---|
| `check:strings` | `check-replay-strings.mjs` | quoted app strings exist in the upstream source at the pinned tag | upstream git checkout |
| `check:claims` | `lint-claims.mjs` | copy contains no denied product claims | `src/` only |
| `check:html` | `lint-html.mjs` | built pages: ports, demo caveat, badges, headings, landmarks, ids, DOM size | `dist/` |
| `check:size` | `size-gate.mjs` | gzip budgets for JS chunks, pages and CSS | `dist/` |
| `test` | `node --test` | unit tests in `tests/` and `src/sections/`, including the tests for these scripts | none |
| `verify` | all of the above, then `astro check` | | build first |
| `shot` | `shot.mjs` | screenshots for visual QA (usage in its header) | dev server, Chrome |

Exit codes are the same everywhere: `0` pass, `1` a check failed, `2` the input is missing or the
arguments are wrong. Every script takes `--help`.

CI runs `npm run build && npm run verify`. Before that it needs the upstream source at the tag
for `check:strings`; a shallow, no-checkout clone is enough:

```sh
git clone --depth 1 --branch v0.5.6 --no-checkout https://github.com/Peteroooooooo/remote-control upstream-src
RC_UPSTREAM=upstream-src npm run verify
```

## Copy files must be importable by Node

`check-replay-strings` and `lint-claims` import `src/sections/*/copy.ts` and
`src/lib/ui-copy.ts` with Node's built-in type stripping. Keep these files plain data:
`as const`, `String.raw`, type-only imports and imports of other `.ts` modules are fine
(extensionless relative imports such as `'../../lib/i18n'` are resolved by `lib/load-ts.mjs`).
Enums, namespaces, `.astro` or CSS imports, and top-level use of `import.meta.env` will fail the
import, and an import failure fails the check.

Missing section folders are not an error, so the scripts pass while sections are still being
written. A stub copy file (`export const copy = { zh: {}, en: {} } as const;`) is fine too.

## check-replay-strings.mjs

For each copy file that exports `appStrings` (`{ shown, source, file, tag? }[]`, see
`AppString` in DESIGN.md 4.7), runs `git -C <upstream> show tags/<tag>:<file>` and fails when
`source` is not a substring of that file. The file is searched as written and again after
unescaping Rust string escapes (`\"`, `\\`, `\n`, `\r`, `\t`, `\0`, `\'`, `\u{…}`, `\xNN`, and
`\` line continuations), so `source` is written the way the text reads, with real quotes.
Results are cached per tag and file.

It also checks the coverage section 6 asks for: `agent` quotes `term.rs`, `network` quotes
`doctor.rs` (the doctor titles) and `fleet` quotes `cli.rs` (the `set` error). When one of those
copy files is missing or still a stub, this is a warning; when the file has real copy, it is an
error.

| Flag | Default | Meaning |
|---|---|---|
| `--root <dir>` | repo root | project root that holds `src/sections` |
| `--upstream <dir>` | `$RC_UPSTREAM`, else `D:/AI/github/remote-control-ios` | upstream git checkout |
| `--tag <tag>` | `SOURCE_TAG` from `src/lib/sources.ts`, else `v0.5.6` | tag for entries without `tag` |
| `--strict` | off | missing coverage fails even for missing or stub copy files |
| `--verbose` | off | list every string that was found |

Exit `2` means the upstream is not a git repository or a file could not be read at the tag
(for a shallow clone, fetch the tag: `git fetch --depth 1 origin tag <tag>`).

## lint-claims.mjs

Walks every string exported by `src/sections/*/copy.ts` and `src/lib/ui-copy.ts` (all exports,
including `appStrings[].shown`), skipping the keys `id`, `file`, `href` and `source` and
everything under them. Whitespace runs, including no-break spaces, match as one space. A string
fails on any of:

- case-insensitive substrings: `App Store`, `TestFlight`, `macOS`, `Mac 版`, `虚拟显示`,
  `virtual display`, `自动更新`, `automatic update`, `auto-update`, `始终优先`, `always wins`,
  `always preferred`, `延迟最低`, `lowest-latency`, `lowest latency`, `无缝`, `seamless`,
  `never stops`, `零知识`, `zero-knowledge`, `TLS 1.3`, `5.2 MB`, `游戏串流`, `game streaming`,
  `软件编码`, `software encod`, `multi-touch`, `首次弹窗确认`, `prompt once`;
- case-sensitive whole words: `MIT`, `Apache`, `Cursor`, `Copilot`, `Gemini` (ASCII word
  boundaries, so `MIT许可` matches and `SUBMIT` does not);
- user counts: `/\d[\d,.]*\s*(万|\+)?\s*(用户|users)/i`.

unless the exact string is listed in `claims-allow.json`. The allow-list holds the 18 strings
section 6 names: `shared.demoCaveat` (zh, en), the FAQ `macos`, `appstore` and `update`
questions and answers, and the download iOS `steps[1]` and `note`. Entries are
`{ "where": "...", "text": "..." }`; only `text` is matched, `where` is for people. To allow a
new string, ask the lead, then copy the string exactly. Port wording is checked on the built HTML
by `lint-html.mjs`.

| Flag | Default | Meaning |
|---|---|---|
| `--root <dir>` | repo root | project root that holds `src/sections` and `src/lib` |
| `--allow <file>` | `<root>/scripts/claims-allow.json`, else this repo's | allow-list |
| `--verbose` | off | also list allowed hits and allow-list entries that matched nothing |

## lint-html.mjs

Parses every `dist/**/*.html` except `demo/` (the upstream demo, copied verbatim) with parse5.
Text of `<script>`, `<style>` and `<template>` is ignored; `<noscript>` content is checked. Rules,
with the tag printed in each failure line:

| Rule | Check |
|---|---|
| `ports` | every `7842/UDP` has a `7843/UDP` within 120 characters of the page text (markup does not count) |
| `demo-link` | every `<a>` to `…/demo/` (any base path) or to the upstream demo URL (`DEMO_URL` in `src/lib/release.ts`) has the demo caveat inside its parent element; the caveat is `shared.demoCaveat` from `src/lib/ui-copy.ts` (either language) or the DESIGN.md 2.7 text |
| `img` | no `<img>` or `<picture><source>` whose `src`, `srcset`, `alt` or `title` mentions App Store or TestFlight |
| `h1` | exactly one `<h1>` per page (this includes `404.html`) |
| `section` | every `<section>` has `aria-labelledby`, and every id it lists exists |
| `ids` | no duplicate ids, no empty `id=""` |
| `dom` | at most 2,500 elements per page and 400 per `<section>` (`#network`: 500), from section 5 |

| Flag | Default | Meaning |
|---|---|---|
| `--dist <dir>` | `<root>/dist` | built site |
| `--exclude <prefix>` | `demo/` | skip pages whose dist-relative path starts with this; repeatable; replaces the default |
| `--root <dir>` | repo root | where `src/lib/ui-copy.ts` and `src/lib/release.ts` are read from |
| `--port-window <n>` | `120` | characters allowed between the two ports |
| `--caveat-depth <n>` | `1` | `1` = parent element, `2` = grandparent, … |
| `--verbose` | off | list pages that passed |

## size-gate.mjs

Gzips every `dist/_astro/*.js` (zlib default level; 1 KB = 1000 bytes, as Vite reports), prints
one table of chunks, one of budget rows and one of pages, and fails when:

- the total of `dist/_astro/*.js` is above 350 KB;
- a budget row from section 5 is over its budget by more than 10%;
- a page's inline `<head>` script is over 0.7 KB, its critical-path JS over 17 KB, or its CSS
  over 45 KB, with the same 10% tolerance.

The critical path of a page is its inline scripts plus the `/_astro/` chunks it loads through
`<script src>` or `<link rel="modulepreload">`, plus their static imports, followed
recursively. Dynamic `import()` targets are not on it, so section code that loads near the
viewport stays off. CSS per page is the linked `/_astro/*.css` files plus inline `<style>`.

A chunk goes into the first row whose name list contains its first name token
(`Hero.astro_astro_type_script_index_0_lang.Ab12Cd34.js` → `hero`, `pathlab-gl.Ab12Cd34.js` →
`pathlab-gl`). Chunks whose names do not match are recognised by content when they are vendor
code (three.js, GSAP, ScrollTrigger, Lenis). Name lazy modules after their section (or one of
the aliases below) so they land in the right row; anything else only counts toward the total and
is listed as "not in a budget row".

| Row | Budget | Chunk name tokens |
|---|---|---|
| `base` | 8 KB | `base`, `page`, `nav`, `footer`, `mobiledownloadbar`, `downloadcta`, `motion`, `cursor`, `reveal(s)`, `release-client`, `copy-button`, `ui-copy`, `i18n`, `sources` |
| `hero` | 8 KB | `hero` |
| `desktop` | 10 KB | `desktop`, `loupe` |
| `resilience` | 9 KB | `resilience`, `rs` |
| `agent` | 9 KB | `agent`, `replay` |
| `mobile` | 8 KB | `mobile` |
| `connect` | 12 KB | `connect`, `codes`, `blake3`, `_blake` |
| `network` | 10 KB | `network` |
| `pathsim` | 6 KB | `pathsim`, `engine`, `select`, `topology`, `scenarios`, `constants` |
| `pathlab` | 148 KB | `pathlab-gl`, `pathlab`, `three`, or three.js content |
| `relay` | 9 KB | `relay` |
| `fleet` | 4 KB | `fleet` |
| `faq` | 0.5 KB | `faq` |
| `scrolltrigger` | 16.5 KB, warn only | `scrolltrigger`, or ScrollTrigger content |
| `gsap` | 26.8 KB, warn only | `gsap`, `gsap-core`, or GSAP content |
| `lenis` | 5.9 KB, warn only | `lenis`, or Lenis content |

GSAP, ScrollTrigger and Lenis are measured library sizes in section 5, not budgets, so going over
them prints a warning.

| Flag | Default | Meaning |
|---|---|---|
| `--dist <dir>` | `<repo>/dist` | built site |
| `--limit <KB>` | `350` | total limit for `dist/_astro/*.js` |
| `--tolerance <fraction>` | `0.10` | allowed overshoot for rows and page budgets |
| `--exclude <prefix>` | `demo/` | pages to leave out of the page table; repeatable |
| `--skip <check>` | none | stop enforcing a page budget: `inline-head`, `critical` or `css`; repeatable |
| `--json` | off | print all measurements, failures and warnings as JSON |

## lib/load-ts.mjs

Shared helpers for the scripts above: the `.ts` resolver hook (`module.registerHooks`),
`listCopyFiles`, `importTs` (returns `{ mod }` or `{ error }`), `walkStrings` and `listFiles`.

## Fixtures and tests

`tests/qa-scripts.test.mjs` (run by `npm test`) runs each script against `fixtures/` and against
small dist folders it generates in the OS temp folder:

- `fixtures/replay/pass`: real v0.5.6 strings for agent, network and fleet, a quoted string whose
  Rust source escapes the quotes, an extensionless import, and a stub; `replay/fail`: a reworded
  string, an entry without `file`, and a network copy file without doctor titles;
  `replay/stub`: only stubs (warnings; errors with `--strict`).
- `fixtures/claims/pass`: allow-listed strings, near-misses (`SUBMIT`, lowercase `cursor`) and
  denied words under skipped keys; `claims/fail`: one denied pattern per string.
- `fixtures/html/pass`: zh and en pages that pass, plus a broken `demo/index.html` that the
  default exclude skips; `html/fail`: one page that breaks every rule.

The upstream tests are skipped when no upstream checkout with the `v0.5.6` tag is found
(`RC_UPSTREAM` or the default path).

`npm test` passes globs (`"tests/**/*.test.{ts,mts,mjs,js}"`, `"src/sections/**/*.test.{ts,mts,mjs,js}"`)
because Node 24's `--test` treats a directory argument as a file and fails on it.
