# Concept: EXIT 0 — the executable spec

Angle: developer / agent-first. Author: concept pass, 2026-12-01.
Inputs: `ARCHITECTURE.md`, `research/facts.md` (fact IDs such as `A4`, `R5` refer to its rows),
the app's real tokens read from `research/assets/index.html` (`demo-notes.md` and `inspiration.md`
did not exist when this was written, so tokens were taken from the demo's `:root` directly), the
icon colours in `research/assets/icon.svg`, and upstream source at tag `v0.5.6`.

Some details this concept uses (CLI output strings, path-selector and FEC constants, the `rc1`
byte layout) are in the source but not yet in `facts.md`. They are listed with sources in
**Appendix A** so the lead can add them before builders use them. Nothing else in this document
goes beyond `facts.md`.

---

## 1. Name and rationale

**EXIT 0 · 可执行的规格书 / The Executable Spec**

Remote Control is the only tool in its own README comparison table with a built-in remote shell
and an AI Skill, so the site opens on what nobody else has: an agent running `remote-control exec`
against a second Windows PC and getting a real exit code back. Its first audience (LINUX DO
readers, Claude Code / Codex users, people who batch-deploy a `.bat` to a lab of PCs) trusts
transcripts, constants and source files more than adjectives, so every section is laid out as a
spec row with the number, the command you can paste, and a link to the upstream file at the
released tag. The art direction follows from that: a Swiss grid, two typefaces, two paper stocks,
and motion only where data actually moves (typed input, packets, shards, path switches, exit
codes), which also keeps the page light.

---

## 2. Art direction

### 2.1 Palette

Two stocks. **Night** is the default and continues the app's own dark surfaces. **Paper** is an
inverted stock for reference material (man page, datasheet, `set` table, comparison table), like
the printed manual next to the machine. Section edges between stocks are hard 1 px rules, never
gradients.

Night stock. App tokens are used verbatim (from the demo `:root`), plus one new page colour.

| Token | Hex | Origin | Use | Contrast |
|---|---|---|---|---|
| `--night` | `#0E0F12` | new, one step below app chrome | page background | n/a |
| `--chrome` | `#1B1C20` | app `--chrome` | nav bar, terminal window frames | n/a |
| `--layer` | `#222428` | app `--layer` | sidebar-like panels, TUI panes | n/a |
| `--card` | `#2A2C31` | app `--card` | cards, table row hover | n/a |
| `--raised` | `#2D2F34` | app `--raised` | popovers, consent replica | n/a |
| `--border` | `#313338` | app `--border` | hairlines, inactive paths in diagrams | n/a |
| `--text` | `#E6E7EA` | app `--text` | body and display text | 15.50 on night |
| `--dim` | `#8F939B` | app `--dim` | secondary text, captions | 6.22 on night, 5.52 on chrome |
| `--faint` | `#6B6F77` | app `--faint` | non-text and ≥24 px text only | 3.80 on night |
| `--accent` | `#3B7FE0` | app `--accent` | focus rings, chosen path stroke, rules | 4.84 on night, **4.29 on chrome: no small text on chrome** |
| `--accent-hover` | `#4B8BE6` | app `--accent-hover` | hover states | 5.60 on night |
| `--link` | `#8DB6F0` | app `--link` | inline text links | 9.20 on night |
| `--sky` | `#7DB8FF` | icon back screen | data highlights, packets, cursor, source chips on hover | 9.28 on night |
| `--cobalt` | `#2563C9` | icon gradient start | primary CTA fill (white text 5.67) | n/a |
| `--deep` | `#153B80` | icon gradient end | CTA pressed (white 10.66), paper headings | n/a |
| `--navy` | `#0B1A36` | icon screen | terminal glass tint, OG image ground | text on it 13.97 |
| `--green` | `#3FB950` | app `--green` | `exit 0`, Online, Direct, `[OK]` | 7.54 on night |
| `--amber` / `--amber-text` | `#D29922` / `#E3B34A` | app | Relay, `[WARN]`, prerelease badge | 9.87 on night |
| `--red` / `--danger` | `#E5534B` / `#FF8A83` | app | lost shards, `[ERR]`, `exit 255` text | 8.41 on night |
| `--term-fg` | `#CCCCCC` | demo `.term-body` | terminal output text | 11.93 on night |

Paper stock.

| Token | Hex | Use | Contrast on paper |
|---|---|---|---|
| `--paper` | `#ECEEF1` | background | n/a |
| `--ink` | `#111318` | text | 15.99 |
| `--ink-dim` | `#4A4E56` | captions, source chips | 7.18 |
| `--ink-faint` | `#5A5E66` (= app `--gone`) | table meta | 5.60 |
| `--rule` | `#C9CDD3` | hairlines | non-text |
| accent on paper | `#2563C9` (cobalt) | links, index numbers | 4.87 |
| headings accent | `#153B80` (deep) | numerals, H2 | 9.17 |
| status on paper | `#116329` / `#7D5300` / `#B42318` | OK / WARN / ERR | 6.36 / 5.81 / 5.66 |

`#3B7FE0` on paper is 3.41, so the app accent never sets text on paper. No light/dark toggle:
the site is dark by design and the paper bands give the light. A toggle would double visual QA for
little gain.

### 2.2 Typography

| Role | Font | Package | Weight file | Why |
|---|---|---|---|---|
| Latin display + text | **Inter Tight Variable** (wght 100–900) | `@fontsource-variable/inter-tight` | latin woff2 44,872 B | Neo-grotesk with tight default spacing; holds Swiss display sizes and pairs with YaHei / PingFang. |
| Mono | **Cascadia Mono Variable** (wght 200–700, no ligatures) | `@fontsource-variable/cascadia-mono` | latin 28,812 B + `symbols2` 10,644 B | Windows Terminal's font family, and the app's own terminal stack names "Cascadia Mono" right after Consolas. The `symbols2` subset carries box drawing U+2500–259F for the relay TUI replica and loads only when those glyphs appear (unicode-range). |
| CJK | system | none | 0 B | `"PingFang SC", "Microsoft YaHei UI", "Microsoft YaHei", "Noto Sans SC", "Source Han Sans SC", sans-serif`, placed after Inter Tight so Latin comes from Inter Tight and Han from the system. Mono falls back to the same stack for Chinese strings inside transcripts. |

Measured font payload: 84.3 KB if all three files load; only Inter Tight latin is preloaded.
Alternative considered: Geist + Geist Mono (29.4 KB display). Rejected for this angle because
Cascadia ties transcripts to the platform the product targets.

Type scale (8 px baseline; Latin sizes, zh adjustments after the table):

| Step | Size / line | Weight / tracking | Use |
|---|---|---|---|
| `numeral` | `clamp(64px, 10vw, 168px)` / 0.9 | 620, −0.045em, `tnum` | spec numerals: 144, 4:4:4, 11 ms, 192 kHz |
| `display` | `clamp(40px, 5.4vw, 84px)` / 0.98 | 600, −0.035em | H1 |
| `h2` | `clamp(30px, 3.4vw, 52px)` / 1.06 | 600, −0.025em | section titles |
| `h3` | 22 / 28 | 600, −0.01em | sub-heads, card titles |
| `lead` | 19 / 30 | 400 | section intros, max 56ch |
| `body` | 16 / 26 | 400 | prose |
| `small` | 13 / 20 | 450 | captions, sidenotes |
| `label` | mono 11.5 / 16 | 500, +0.08em, uppercase (Latin only) | section index `§04 / desktop`, table heads |
| `code` | mono 14 / 22 (13 / 20 under 600 px) | 400; prompt 500 | transcripts, snippets |

zh rules: headings use weight 700 (YaHei has 400/700 only) at 0.92× the Latin size with +0.1
line-height; no letter-spacing on Han text; `line-break: strict`; `text-autospace: normal` as
progressive enhancement for Latin–Han spacing. Numbers inside Chinese prose stay in Inter Tight via
the font stack order.

### 2.3 Grid, texture and light

- 12 columns, max content width 1280 px, 24 px gutters, 48 px side margins; 4 columns and 20 px
  margins under 720 px. Every section starts on a full-width 1 px rule with a mono index on the
  left (`§06 / network`) and source chips on the right.
- **Source chips** are the signature typographic device: after every number, a small mono chip
  (`select.rs ↗`) links to the upstream file at the released tag, e.g.
  `https://github.com/Peteroooooooo/remote-control/blob/v0.5.6/crates/rc-proto/src/select.rs`.
  Caveats sit in Swiss sidenotes in the margin column (for example "11 ms: one developer
  measurement on a 120 Hz laptop, 2026-11-20").
- Light: one radial glow only, cobalt `#2563C9` fading to navy `#0B1A36` at 18% opacity behind the
  hero scene, the way the icon's screen lights its frame. No glass blobs, no neon.
- Texture: a 64×64 blue-noise tile (about 2 KB) at 3% on night stock to stop gradient banding.
  Paper stock stays flat. A 4 px dot grid at 4% sits only behind diagrams (Path Bench, failover
  chart).

### 2.4 Iconography

Custom SVG line icons on a 20 px grid, stroke 1.6, round caps and joins, `currentColor`. That
matches the app's `svg.ic` style (16 px, stroke 1.6). No emoji anywhere.

Set: laptop, desktop, phone, tablet, relay node (a square with two arcs), path-direct (solid),
path-relay (through a node), path-public (dashed, labelled "address exchange"), data shard
(square), parity shard (square with a diagonal hatch), key, code (`rc1` tag outline), terminal
prompt (`›_`), copy, check, download arrow, mirror (two parallel arrows), pen, trackpad, keyboard,
padlock (lock-screen row only). The cursor path from `icon.svg`
(`M0 0 L0 92 L24 70 L40 106 L58 98 L42 63 L74 63 Z`) is reused as the pointer in every diagram,
so the brand mark's cursor is the thing that moves.

### 2.5 Motion principles

1. **Only data moves.** Typed characters, packets, shards, path switches, exit codes. No parallax
   on text, no floating shapes, no count-up numbers (a count-up looks like a measurement in
   progress; spec numerals are set, then shown).
2. **Time honesty.** When an animation stands for a real interval from the source (500 ms probe,
   ~2 s dead-path drop, 2.5 s UDP timeout, 2.5–3 s failover, 30 s primary return, 10 s public-only
   timeout), it runs in real time, or it shows a visible time-scale badge (`×10`).
3. Easings are the app's own: `--ease: cubic-bezier(.2,.8,.2,1)` for UI and reveals,
   `--spring: cubic-bezier(.22,1.2,.36,1)` for small pops only (exit badge, copy toast), `linear`
   for packets (constant velocity reads as transport).
4. Durations: micro 120–180 ms (same as the demo), UI 240 ms, reveal 480 ms with 40–60 ms line
   stagger, rule draw 640 ms (scaleX from the left), paper band reveal 640 ms (`clip-path: inset`).
5. Typing: commands at 32 ms per character ±12 ms jitter; stdout appears in chunks, as a real
   console prints it.
6. Scroll: Lenis (lerp 0.12) on desktop pointers only; native scroll on touch. One pinned
   scroll-scrub section at most (the failover chart). The agent section uses CSS `position: sticky`
   plus IntersectionObserver, never scroll-jacking.
7. `prefers-reduced-motion: reduce`: all transitions 0 ms, replays render their final state,
   simulators become step buttons, WebGL never initialises.

---

## 3. Information architecture

Thirteen sections. Folder IDs match `src/sections/<id>/`. Stock: N = night, P = paper.

### 01 · `hero` (N) — OS-aware download and the first command

- **Purpose:** say what it is in one sentence, show a real command running, hand over the right
  file for this visitor's OS.
- **Content:** eyebrow `v0.5.6 · Windows 10/11 · 单文件 exe · AGPL-3.0` (P1, X8); H1 and lead
  (copy in §5); terminal card looping the README examples from facts §3.3: `devices`,
  `exec laptop --cwd D:\proj "git status --short"`, `cp .\report.pdf laptop:Desktop`; path chip
  `Direct · 3 ms` (lobby demo values); exit badge `exit 0`.
- **CTA logic** (client-side, SSR default = Windows, cluster width fixed to the longest label so
  nothing shifts):

  | Detected | Primary | Secondary |
  |---|---|---|
  | Windows | `remote-control.exe` · v0.5.6 · 20.8 MB · Windows 10/11 | CNB mirror (zh shows it inline, en in "All platforms"), interactive preview |
  | Android | `remote-control.apk` · v0.5.6 · 5.4 MB · Android 10+ arm64 | "Controls PCs, cannot be controlled" (M2) |
  | iPhone / iPad (iPadOS detected as `Macintosh` + `maxTouchPoints > 1`) | IPA prerelease `ios-v0.4.2` · 5.6 MB · iOS/iPadOS 16+ · unsigned, sideload | link to sideload steps in §11 |
  | macOS / Linux / other | "All downloads" | text: desktop is Windows 10/11 only; this machine can run the private relay (Docker) or the interactive preview |

  Version, sizes and URLs come from `src/lib/release.ts` (build time) and are refreshed by
  `release-client.ts`. Sizes are decimal MB from bytes (facts §4).
- **Desktop layout:** cols 1–6 eyebrow, H1, lead (max 52ch), CTA cluster, meta line. Cols 6–12 the
  axonometric line scene (signature piece 5), bleeding off the right edge; the terminal card
  overlaps cols 6–11 at the bottom. Faint 12-column guides at 4% visible in the hero only.
- **Mobile:** eyebrow, H1 (40 px), lead, full-width CTA, terminal card full-bleed with 13 px mono
  and a right-edge fade mask on long lines. Static SVG drawing of the scene below at 60% opacity.
- **Motion:** rules draw (640 ms), H1 lines reveal (480 ms, stagger 60 ms), then the first command
  types after 600 ms. On Enter, a packet train leaves the main PC in the scene; stdout prints; the
  exit badge pops (spring, 180 ms). Loop every 8 s through the three commands; stops when the hero
  is off-screen or the tab is hidden. LCP element is the H1 text, never the canvas.

### 02 · `agent` (N) — Claude Code and Codex operating another PC

- **Purpose:** the signature claim. Show the full loop with real output strings.
- **Content:** A1 (Skill paths `~/.claude/skills`, `~/.agents/skills`; `devices`, `exec`, `cp`),
  A2 (Settings → AI Integration → AI Skills → Install), A3 (My Devices no prompt, Trusted prompt
  once, elevated with the background service), A4 (pwsh 7 else 5.1, UTF-8, separate stdout and
  stderr, remote exit code, 255 for local errors, piped stdin forwarded), A5 (`rc/term/1`, no
  desktop stream). Only Claude Code and Codex are named (facts §5.6). Note under the replay: output
  format from v0.5.6, device names and IDs are examples.
- **Replay script** (signature piece 1), three steps:
  1. User prompt: "Is the repo on the laptop clean? Copy today's build.log back here." Agent runs
     `remote-control devices`; output in the real `{name:<16} {status:<12} {id}` format:
     `laptop  online  …`, `desktop  online  …`, `work-pc  unreachable  …`.
  2. `remote-control exec laptop --cwd 'D:\proj' 'git status --short'`. Laptop is a Trusted
     Device, so stderr prints the real string
     `Waiting for the remote user to click "Allow Control" in the popup...` while the remote pane
     shows the consent popup with its 30 s countdown (D18). Allowed; stdout ` M src/main.rs`;
     card footer `exit 0`.
  3. `remote-control cp 'laptop:D:\proj\build.log' .\laptop-build.log` → stderr
     `Copied 1 file(s), 182.4 KB` (format from `size_text`, 1024-based). Agent answers in one
     plain sentence.
- **Desktop layout:** left cols 1–5 are three step blocks of prose that scroll normally; right
  cols 6–12 hold a sticky two-pane window, "agent" above and "laptop" (remote screen mock) below.
  The step in view drives the replay. Tabs on the agent pane switch the label between Claude Code
  and Codex; the transcript is the same because the Skill is the same.
- **Mobile:** no sticky. Each step block embeds its own excerpt of the transcript, tap to play.
  Agent and laptop panes become two tabs.
- **Motion:** typing per §2.5; consent countdown ring on the laptop pane (real 1 s ticks, skipped
  after 3 s with a `×10` badge); copy buttons on every input line (toast "Copied", spring 160 ms).

### 03 · `commands` (P) — the man page

- **Purpose:** the reference a developer bookmarks. Printed-manual look on paper stock.
- **Content:** man-page headings in mono labels: NAME, SYNOPSIS, COMMANDS (all 12 rows of the
  facts §3.3 table), EXIT STATUS, FILES, EXAMPLES, NOTES.
  - EXIT STATUS: `0` success; `N` for `exit N`, or the failing program's code (or 1); `255` local
    or connection error with the reason on stderr (A4, Appendix A F4).
  - FILES: `%APPDATA%\remote-control` (S3, X2); Skill folders (A1).
  - NOTES: not on PATH, use the full path or `.\remote-control.exe` (A6); `<command> --help`;
    `cp` remote side as `device:path`, swap arguments to download (T2); terminal uses its own
    connection (A5).
- **Interaction:** an **exit status explorer**, three tabs running a command against three
  devices: `laptop` → `exit 0`; `laptop` with `exit 3` in the command → `exit 3`; `work-pc` →
  stderr "Could not connect to peer: no response (device may be powered off, offline, asleep, or
  unreachable)" → `exit 255`. A site-wide **quoting toggle** `PowerShell | bash` rewrites every
  snippet's quoting (double quotes vs single quotes, following the Skill's advice to single-quote
  in bash so `$` is not expanded); the choice persists in `localStorage`.
- **Desktop layout:** label column cols 1–2, content cols 3–12; command names at 20 px mono in the
  left of each row, descriptions right; rows separated by `--rule` hairlines.
- **Mobile:** definition list; command name above description; snippets scroll horizontally.
- **Motion:** row hover shows a 2 px cobalt bar on the left (120 ms). Nothing else.

### 04 · `desktop` (N → P) — picture quality as a datasheet

- **Purpose:** prove the remote desktop is serious with mechanisms and constants.
- **Content (night part):**
  - Numeral strip, four columns: **144** fps menu maximum, auto follows the viewer's refresh rate
    (D2, D3, §5.12 caveat); **4:4:4** = HEVC Main 4:4:4 when both ends support it (D5); **11 ms**
    Present-to-screen full screen, 0 drops, vs 15 ms and 11% windowed, sidenote with the
    measurement caveat (D7); **192 kHz** 24-bit PCM lossless audio (U3).
  - Pipeline ruler, six ticks with module names as source chips: capture (`wgc.rs`, DXGI on
    lock/login/UAC, D13) → encode (H.264/HEVC on NVENC, Quick Sync via oneVPL, AMF, D4) → FEC
    (Reed-Solomon, D8) → QUIC + BBR with bitrate floor (D10) → decode (Media Foundation on D3D11,
    D6) → present (flip-model swap chain, D7).
  - Chroma Loupe (signature piece 4) in cols 1–6 and Shard Lab (signature piece 3) in cols 7–12.
    Above Shard Lab, a picture-menu replica (D2 values: resolution, fps, bitrate cap) acts as the
    **frame budget calculator**: average bytes per frame = bitrate ÷ fps ÷ 8; data shards =
    ⌈bytes ÷ 1,384⌉; parity = max(2, ⌈data × fec% ÷ 100⌉). Worked example shown by default:
    20 Mbps at 60 fps ≈ 41,667 B → 31 data + 4 parity shards at the 10% floor. Label: "average
    frame; a still desktop sends far smaller frames".
- **Content (paper part, the datasheet):** all D-rows as a two-column table: Input Age Guard ~2 s
  (D11), HDR tone-mapped to SDR sRGB (D12, stated plainly so nobody reads it as HDR streaming),
  Wi-Fi media streaming mode (D9), clipboard text/images/files/folders with Explorer's own progress
  (D14), multi-monitor numbering (D15), viewer shortcuts as mono keycaps (D16), audio rows U1–U6
  with "Windows viewer only" (U6), per-device settings (D2, U5).
- **Desktop layout:** numerals across 12 columns (3 each); ruler full width; demos 6 + 6; paper
  datasheet with label cols 1–4 and value cols 5–12.
- **Mobile:** numerals 2×2; ruler turns vertical; demos stacked; datasheet becomes `<dl>`.
- **Motion:** ruler ticks draw in sequence (640 ms total); the paper band reveals by clip-path.

### 05 · `mobile` (N) — Android and the iOS prerelease

- **Purpose:** controllers for phones and tablets, with their limits stated.
- **Content:** "Phones and tablets control PCs. They cannot be controlled." (M2, I1).
  - Android column: v0.5.6, 5.4 MB, Android 10+ arm64 (M3); PC Hub with live preview and window
    cards, `android-hub.jpg` in a thin SVG device outline (M5); top bar `Direct / Relay · ms`
    (M6); trackpad and direct-touch modes, 0.35 s long-press right click, two-finger scroll even
    when zoomed, pan wheel bottom-left, scroll wheel bottom-right (M1, facts §3.7); full PC
    keyboard with F1–F12 and sticky modifiers (M9); stylus with eraser (M10); 3 min background
    keep-alive (M1); Chinese UI only (M12).
  - iOS column with an amber `预发布 / Prerelease` badge: `ios-v0.4.2`, 5.6 MB, iOS/iPadOS 16+
    (I13); same Rust engine as Android through a C ABI, VideoToolbox decode (I2); hub with dock
    and monitor switch (I4); Apple Pencil with pressure and tilt, Magic Keyboard trackpad and
    mouse, hardware keyboard (I8); Liquid Glass on iOS 26 (I11); suspends after ~30 s, resumes
    within 3 min (I10); LAN discovery sweeps up to a /23 and needs Local Network permission
    (I12); unsigned IPA, free Apple ID signature lasts 7 days (facts §4); Chinese UI only (I14).
  - No audio on either app in current releases (facts §5.4), written once under both columns.
- **Interaction (P2):** **Gesture Pad**, a landscape phone-shaped area over a simplified desktop.
  Toggle trackpad / direct touch. Real thresholds from facts §3.7: tap = left click (white
  ripple), hold 0.35 s = right click (yellow ripple when the hold is reached), two-finger slide =
  scroll, pinch = local zoom, three-finger tap = key bar. An event log prints in mono
  (`right click @ 412,233`). With a mouse: click = tap, hold = long press, Shift+drag = two-finger
  scroll.
- **Desktop layout:** two equal columns (cols 1–6, 7–12) with a shared baseline; Gesture Pad
  full width below.
- **Mobile:** Android first, iOS second; Gesture Pad uses real touch and is the natural place to
  try it.
- **Motion:** ripple 240 ms; nothing on scroll. No iOS screenshot exists upstream, so the iOS
  column is a typographic spec card. Do not mock up an iPhone screen.

### 06 · `network` (N) — direct first, NAT traversal, connection codes

- **Purpose:** explain how two PCs meet, and when a private relay is needed.
- **Content:** iroh over QUIC, no account, hole-punching by default (N1); LAN 1–5 ms (N2); public
  assist only exchanges addresses, picture pauses and session ends after 10 s if only that path is
  left, can be turned off (N3); path selection by RTT + loss, direct preferred (N4); 500 ms
  probes, ~2 s drop, no reconnect (N5); LAN discovery on UDP 47821 every 2 s (N6); the
  connectivity matrix verbatim from facts §3.1; `rc1` anatomy (N7); `rcr1` relay code (N8) linked
  to §07.
- **Interactions:** Path Bench (signature piece 2). Each matrix row is a button that loads its
  scenario into the bench. **rc1 Anatomy (P1):** a generated sample code (random key, documentation
  IPs `203.0.113.7` and `2001:db8::7`) set at 28 px mono and split into labelled segments: `rc1`
  prefix, then Base58 of version byte `2`, 32-byte key, 8-byte token, find tag (relay URLs or
  public relay number), up to 3 addresses, and the 4-byte BLAKE3 checksum (Appendix A F9). The
  code is editable; every keystroke re-runs the real check (BLAKE3 over prefix + payload) and shows
  "checksum OK" or "checksum mismatch". Visitors are never asked to paste their own code, because
  a live code carries their IP addresses and a one-time token.
- **Desktop layout:** matrix cols 1–5, Path Bench cols 6–12 (sticky while the matrix scrolls);
  rc1 Anatomy full width below on its own rule.
- **Mobile:** bench first, matrix rows as a horizontal chip list, anatomy wraps one field per
  line.
- **Motion:** per signature piece 2; rc1 segment highlight 120 ms on hover/focus.

### 07 · `relay` (N) — self-hosted relay and multi-relay failover

- **Purpose:** the path for strict NAT and UDP-blocked networks, in three steps.
- **Content:** when it is needed (facts §3.1 last two rows, §5.9); one image
  `ghcr.io/peteroooooooo/rc-relay:latest` for linux/amd64 and linux/arm64 (R1); forwards only
  end-to-end encrypted traffic of your devices (R2); compose file verbatim (facts §3.5) with copy;
  ports as three mono tags **7843/TCP · 7843/UDP · 7842/UDP** (R7, facts §6.1; never the README's
  two-port wording); steps (facts §3.5); zero config with self-signed cert, fingerprint in the
  relay code, `RC_RELAY_PUBLIC` for dynamic IP (R8); Raspberry Pi / SBC, IPv4 vs IPv6-only reach
  (R11); members, groups, guests (R3); 10 min temporary relaying after a consumed code (R10);
  idle with no session (R4); up to 8 relay URLs tried at once (N7); systemd build alternative
  (R12).
- **Interactions:**
  - **Relay TUI replica (P1):** DOM text grid in Cascadia Mono with box drawing, laid out after
    `relay-tui.png`, with mock data (as `rc-relay ui --demo` does, R9). Keyboard: ↑↓ navigate, Tab
    switches panel, `n` new code, `c` copy, `r` rename, `d` delete or kick, `u` undo. Kicking a
    guest removes it with a sidenote "takes effect within 1 s" (R9). Device names stay ASCII so
    columns align.
  - **Failover chart:** an event chart on a 0–45 s axis. Primary `relay-a` carries data; at t = 5 s
    its loss rises to 25% (≥20% threshold); about 2.5–3 s later data moves to `relay-b`; `relay-a`
    recovers at t = 10 s; after 30 s stable it takes the data back at t = 40 s (R5). A second lane
    shows UDP going quiet and the switch to TCP after 2.5 s (R6). Scroll-scrubbed with
    ScrollTrigger on desktop (the only pin on the site, 150vh), play button on mobile; `×10`
    badge whenever it runs faster than real time.
- **Desktop layout:** steps + compose in cols 1–5, TUI replica cols 6–12; failover chart full
  width below.
- **Mobile:** TUI at 11 px mono in a horizontal scroller (it needs about 64ch); chart axis turns
  vertical.
- **Motion:** chart lanes draw with linear time; event labels pop at their timestamps.

### 08 · `fleet` (P) — batch deploy, background service, network doctor

- **Purpose:** for whoever sets up ten PCs at once.
- **Content:** the 9-key `set` table verbatim (facts §3.4); `deploy.bat` / `部署.bat` verbatim
  (facts §3.6) with the `%~dp0` explanation; only given keys change, wrong value changes nothing
  and exits non-zero (B3); same relay code for every PC, `name Finance-01` (B2); Host Only hides
  Control, Terminal and AI Integration (B4); background service: boot, close-to-tray, lock screen /
  sign-in / UAC (lock screen only for My Devices), keep-awake on AC (S1–S5); `doctor` with its 4
  one-click fixes (G2) and checks (G3), sanitized report (X7); updates via
  `remote-control update --check` / `-y` (P3).
- **Interactions:** **.bat builder (P1):** select controls for the 9 keys produce the exact `set`
  line and the 4-line file, downloadable as `deploy.bat` via Blob. The relay value stays the
  placeholder `rcr1…`; the page never asks for a real relay code (it contains a 16-byte group
  key, N8). **Doctor transcript:** a static night-stock code block inset on paper, built from the
  real report format (Appendix A F10): `Checking network environment (3–5 s)…`, header
  `Remote Control 0.5.6 — Network Diagnostics (… ms)`, `[OK]   Cone NAT (eligible for P2P
  hole-punching)`, `[OK]   Windows Firewall allows this app`, `[WARN] Proxy TUN / VPN virtual
  adapter detected` with its `Fix:` line, `[OK]   LAN environment OK`.
- **Desktop layout:** `set` table cols 1–5, builder and generated file cols 6–12; doctor block
  full width.
- **Mobile:** stacked; builder controls as a `<fieldset>` list.
- **Motion:** the generated file lines update with a 120 ms highlight on the changed token.

### 09 · `trust` (N) — keys, tiers, consent, signed updates

- **Purpose:** answer "who can reach my PC and what passes through whom".
- **Content:** no account, local keys + codes (X1); device key Ed25519 in
  `%APPDATA%\remote-control`, ephemeral session key with an `rcd1…` proof valid 12 h (X2); public
  nodes never carry video or input (X3, with the §5.8 wording); relay forwards only end-to-end
  encrypted traffic (X4); three tiers as a three-column table (X5); codes single-use, 1 h (X6);
  consent popup ignores Enter, refuses on Esc, close or timeout (D18); update chain: `latest.json`
  Ed25519 signature over version + SHA-256 → HTTPS download → SHA-256 check; GitHub and CNB
  fetched in parallel, first valid wins; manual only (P2, §5.16); AGPL-3.0 (X8). No cipher-suite
  claims of the project's own (facts §5.7).
- **Interactions:** **Consent replica (P1):** the host popup with a 30 s countdown. Pressing Enter
  does nothing and a readout says so; Esc or letting it expire shows "Refused". The popup
  never takes focus by itself: a "Try it" button opens it and moves focus into it.
  The update chain is a four-node horizontal diagram whose links light in order when in view.
- **Desktop layout:** tiers table full width; consent replica cols 1–5; update chain cols 6–12.
- **Mobile:** tiers as three stacked cards; replica full width.

### 10 · `compare` (P) — the README table

- **Purpose:** position against RustDesk and ToDesk / 向日葵 (Sunlogin in en) without new claims.
- **Content:** facts §3.2 verbatim, five rows. Platform row adds "iOS / iPadOS 16+ 主控（预发布）" /
  "iOS / iPadOS 16+ controller (prerelease)" as a separate line; caption "adapted from the README
  comparison table" (facts §3.2 note, §5.19). Plain text cells, no ticks or crosses.
- **Desktop layout:** first column cols 1–3, three product columns of 3 each; Remote Control column
  carries a 2 px cobalt top rule.
- **Mobile:** horizontal scroll with the row-label column sticky.
- **Motion:** none.

### 11 · `download` (N) — every platform, both mirrors, checksums

- **Purpose:** the full download manifest.
- **Content:** four cards, detected platform first and outlined in `--accent`:
  1. Windows: `remote-control.exe`, v0.5.6, 20.8 MB, Windows 10/11, single portable exe, needs a
     hardware H.264/HEVC encoder on the host in v0.5.6 (§5.13); GitHub + CNB links; SHA-256 from
     `latest.json` at build time.
  2. Android: `remote-control.apk`, v0.5.6, 5.4 MB, Android 10+, arm64-v8a; GitHub + CNB;
     SHA-256.
  3. iOS / iPadOS: `remote-control.ipa`, `ios-v0.4.2` prerelease, 5.6 MB, iOS/iPadOS 16+; pinned
     tag URL (GitHub `latest` skips prereleases); steps: sign with a free Apple ID in Sideloadly or
     AltStore, install over USB, enable Developer Mode and trust the certificate, re-sign every 7
     days (facts §4). No App Store badge.
  4. Relay: `ghcr.io/peteroooooooo/rc-relay:latest`, amd64/arm64, ports, link to §07.
  - Verify snippet: `Get-FileHash .\remote-control.exe -Algorithm SHA256`.
  - Links: all releases (GitHub), CNB releases, online demo `/demo/?lang=`.
- **Desktop layout:** 4 columns of 3; verify snippet and mirror links below on one rule.
- **Mobile:** detected card first, others stacked; checksum truncated to `7e97c9e9…091e0f` with a
  copy button for the full value.
- **Motion:** detected card outline draws (480 ms) on first view.

### 12 · `faq` (N)

- **Purpose:** short answers to the questions that block a download.
- **Content** (each answer cites its fact rows): macOS or Linux (no, Windows 10/11; Linux for the
  relay, §5.1); account (none, X1); does a public node see my screen (no, address exchange, N3);
  both ends on campus or corporate networks (private relay, facts §3.1); iOS on the App Store (no,
  prerelease unsigned IPA, §5.3); audio on phones (not in current releases, §5.4); can my phone be
  controlled (no, M2); which agents (Claude Code and Codex, §5.6); exe on PATH (no, A6); relay ports
  (7843/TCP, 7843/UDP, 7842/UDP); GPU needed (hardware encoder on the host in v0.5.6, §5.13); game
  streaming (no gamepad passthrough or HDR streaming, §5.11); updates (manual, signed manifest,
  P1, P2); license (AGPL-3.0).
- **Desktop layout:** questions cols 1–5, answers cols 6–12, native `<details>` with deep links
  (`#faq-macos`).
- **Mobile:** single column `<details>` list.
- **Motion:** `<details>` height transition 240 ms via `interpolate-size: allow-keywords` where
  supported, instant elsewhere.

### 13 · Footer (N, owned by lead)

- Wordmark `REMOTE CONTROL` at 12vw in `--faint`, flush left on the grid.
- Columns: Product (downloads, interactive preview, GitHub releases, CNB mirror); Docs (Android
  guide, home relay guide, relay README, CLI §03); Project (repository, AGPL-3.0 license, LINUX DO
  in zh); language switch 中文 / English.
- Last line in mono: `PS> exit` then `exit 0 · built 2026-12-01 from v0.5.6 · ios-v0.4.2`.
- The 404 page reuses the real error string: `exit 255 · Could not connect to peer: no response…`
  and a link home.

### Global: nav and the site shell

Sticky 56 px bar on `--chrome`: icon + `REMOTE CONTROL`, section anchors in mono (Agent · Desktop
· Mobile · Network · Relay · Download), 中/EN, GitHub link, compact download button. **Site shell
(P2):** pressing `/` (when focus is not in a field) opens a one-line prompt `PS rc>`. `devices`
lists the sections in the real `devices` format (`agent  online  §02`), `cd relay` scrolls there,
`download` starts the OS-matched download, `lang en` switches language, `help` lists commands,
Esc closes. Plain links stay the primary navigation; the shell is an extra.

---

## 4. Signature interactive pieces

Priority: 1 and 2 are P0, 3 is P0, 4 and 5 are P1 (the site works and looks finished without
them). Total JS estimate in §6.

### 4.1 Agent Replay (section 02, hero reuses the engine)

- **What:** a scrubbable two-pane terminal replay of an agent using `devices`, `exec`, `cp`,
  with output strings that exist in the v0.5.6 binary.
- **Data:** `src/sections/agent/replay.ts` exports events in an asciicast-v2-like shape
  `[t_ms, kind, text]` with `kind` = `i` (typed), `o` (stdout), `e` (stderr), `ui` (our chrome:
  exit badge, path chip, consent popup state). `scripts/check-replay-strings.mjs` greps each `o`/`e`
  string that comes from the app against `git show tags/v0.5.6:apps/remote-control/src/term.rs`
  and fails the build if one is missing, so transcripts cannot drift from the source.
- **Rendering:** plain DOM, `<pre>` with line spans, no xterm.js (about 300 KB). Time advances in
  one rAF loop that sleeps when the section is off-screen or `document.hidden`.
- **Controls:** play/pause (Space), step (→), restart (Home), 1×/2×, copy on every input line.
  The replay region is `role="log"` with `aria-live="off"`; a visually hidden summary per step is
  announced when the step changes.
- **Perf:** ~6 KB gzip JS + ~3 KB data per language; zero canvas; zero work off-screen.
- **Reduced motion:** the complete transcript renders statically with step headings; controls
  hidden.
- **Mobile:** one pane at a time (agent / laptop tabs), lines wrap with a 2ch hanging indent, tap
  to step.
- **Trade dress:** generic pane design. Claude Code and Codex appear as text labels only, no logos
  and no copy of either product's TUI styling.

### 4.2 Path Bench — the real path selector, running in the page (section 06)

- **What:** an interactive NAT traversal and path-selection simulator whose decision function is
  a line-by-line TypeScript port of `choose()` and `clearly_better()` from
  `crates/rc-proto/src/select.rs` at v0.5.6.
- **Model:** candidates Direct (LAN), Direct (hole-punched IPv4), IPv6 direct, Relay A (primary),
  Relay B, Public assist. Score = RTT × (1 + 10 × loss) (N4). Switch only when clearly better: by
  10% of the current score and at least 5 ms. Direct wins when scores are close. Public relays
  never carry data while anything else is open; if only public is left, a "picture paused" banner
  starts a 10 s countdown to "session ended" (N3). Probes every 500 ms; a session path with no
  reply for 1.5 s is stale; loss over a 4 s window with at least 20 samples; primary fails at ≥20%
  loss and returns after 30 s healthy (R5, Appendix A F7).
- **Scenarios:** the 7 connectivity-matrix rows, plus "primary relay loses 25%" and "UDP blocked"
  (direct paths disappear, relay path moves to TCP after 2.5 s, R6). Symmetric NAT on both ends
  removes the hole-punched path, so the bench lands on the relay or, with none configured, on
  public-only and the pause banner. That shows why §07 exists.
- **Visual:** SVG topology (two PC glyphs, path curves; direct solid, relay through relay nodes,
  public dashed and labelled "address exchange only"); chosen path 2 px `--accent`, others 1 px
  `--border`. Packets on one Canvas2D overlay as 4×4 px `--sky` squares at constant velocity. A
  mono score table below re-sorts with FLIP (240 ms). Sliders per path: RTT 1–400 ms, loss 0–50%,
  up/down.
- **Proof of fidelity:** `select.test.ts` transcribes the Rust unit tests, for example "a 3 s
  direct path does not beat a 200 ms relay", "about as good: direct", "no flapping between direct
  paths", and runs them in `npm test`. A footnote links the source file at the tag.
- **Perf:** ~9 KB gzip; sim tick 100 ms; ≤120 packets; rAF only while visible and running;
  DPR ≤ 2.
- **Accessibility:** native range inputs with labels; `aria-live="polite"` readout updated only on
  a path change, e.g. "Data on Relay B, score 52 ms. Relay A: 25% loss, primary failed."
- **Reduced motion:** no packets; the chosen path is thicker, state changes are instant, the 30 s
  return is a "skip 30 s" button.
- **Mobile:** vertical topology (PCs top and bottom); scenario chips in a horizontal row; sliders
  inside a `<details>`.

### 4.3 Shard Lab — real Reed-Solomon on real pixels (section 04)

- **What:** a frame of the lobby screenshot is cut into shards, parity is added, a lossy link
  drops some, and the receiver rebuilds the exact pixels in the browser.
- **Mechanism (from source, Appendix A F8):** datagram 1,400 B, shard header 15 B, so shards of up
  to 1,384 B; parity share = clamp(10 + 3 × loss% + burst, 10, 50)%; at least 2 parity shards; each
  frame that fails despite FEC adds 10 points of burst parity (max 30), fading 2 points per second.
  If lost shards ≤ parity, the frame is rebuilt with no retransmission. If more are lost, the
  viewer asks for the missing ones again (one round trip), which the lab shows as a "resend"
  lane, and the next frames carry more parity.
- **Implementation:** systematic Cauchy RS over GF(2^8) in TypeScript (log/exp tables, encode =
  matrix multiply, decode = invert the k×k submatrix of received rows), about 2 KB. Input bytes
  are the RGBA of a 320×180 crop of `lobby-devices(-en).png`. Encode/decode of 40 shards × 1.4 KB
  takes well under 1 ms, so no worker. Footnote: "The app uses `reed-solomon-simd` 3.1; this page
  uses GF(2^8) with the same any-k-of-n property."
- **Visual:** Canvas2D. Each frame is a row of cells (data in `--cobalt`, parity hatched `--sky`),
  lost cells outlined `--red` with ×. On the right, the image reassembles stripe by stripe;
  stripes rebuilt from parity flash `--sky` for 160 ms. Counter in mono:
  `frame 0412 · 31 data + 4 parity · lost 3 · rebuilt · no resend`.
- **Controls:** loss 0 / 1 / 2 / 5 / 10 / 20%, burst length 1 / 4 / 8, play/pause, "send one
  frame". The frame budget calculator above sets k from bitrate and fps.
- **Perf:** ~7 KB gzip; 10 visual frames per second; stops off-screen.
- **Reduced motion:** a stepper that sends one frame per click and shows before/after.
- **Mobile:** 160×90 crop and k capped at 12 so cells stay tappable; same logic.

### 4.4 Chroma Loupe — why 4:4:4 matters for text (section 04)

- **What:** a magnifier over a line of syntax-coloured code (plus a red-on-blue worst case)
  rendered at device pixels; left of a draggable split is 4:2:0, right is 4:4:4.
- **Implementation:** raw WebGL2, no three.js. Pass 1 converts RGB to Y′CbCr (BT.709) and writes
  half-resolution chroma by 2×2 box average; pass 2 reconstructs with bilinear chroma upsampling
  for the 4:2:0 side and passes full chroma for the 4:4:4 side. The loupe samples nearest-neighbour
  at 4× so individual pixels show the colour fringes. Canvas2D CPU fallback computes the same once
  (~30 ms for 512×256) if WebGL2 is missing. ~4 KB gzip.
- **Copy:** "4:4:4 crisp text mode = HEVC Main 4:4:4, offered when both ends support it" (D5,
  D2). Caveat: "This shows chroma subsampling only; it is not a capture of the app's encoder and
  does not simulate compression."
- **Perf:** renders on pointer move only, no loop.
- **Reduced motion:** nothing animates anyway; the loupe moves with arrow keys and starts over the
  worst-case token.
- **Mobile:** split view by default; the loupe follows a drag.

### 4.5 Axonometric line scene (hero, three.js)

- **What:** two Windows machines drawn as a technical drawing in true isometric projection, 1.25 px
  lines, the main PC screen showing the real lobby screenshot, the laptop screen showing the
  terminal. A single path joins them; packets travel when the hero terminal sends a command and
  return with stdout.
- **Implementation:** `OrthographicCamera`; boxes → `EdgesGeometry` → `LineSegments2` +
  `LineMaterial` for screen-space hairlines; screens are planes with `ImageBitmap` textures (AVIF
  source); packets are one `InstancedMesh` of 48 quads moved in the vertex shader from a `uTime`
  uniform along a baked path texture, so the CPU only updates uniforms. Hero terminal events
  (`input-enter`, `stdout`) come over a tiny event bus. Render on demand: rAF runs only during a
  burst or pointer motion and stops after. Pointer adds ±2.5° yaw with a critically damped spring
  (400 ms), desktop only.
- **Loading:** dynamic `import('three')` after `load` + `requestIdleCallback`, only when viewport
  ≥ 900 px, WebGL2 is available, reduced motion is off and Save-Data is off. DPR ≤ 2,
  `powerPreference: 'low-power'`, ≤ 6 draw calls, < 3k vertices.
- **Fallback:** `scripts/export-axono.mjs` projects the same geometry into an inline SVG at build
  time. The SVG is what LCP-era visitors see; the canvas crossfades over it (240 ms) with
  identical line positions, so there is no jump.
- **Perf:** three.js tree-shaken, estimated 110–140 KB gzip (measure with
  `rollup-plugin-visualizer`; if it lands above 140 KB, drop `LineSegments2` and use the SVG with
  CSS `offset-path` packets instead, which costs about 1 KB).
- **Mobile:** SVG only; packets via CSS `offset-path`, disabled under reduced motion.

---

## 5. Draft copy (zh + en)

Rules followed: mechanism and number in each claim, no "not X but Y", no rhetorical questions, no
stacked adjectives, one term per concept (facts §6.2).

### 5.1 Hero

zh

- Eyebrow: `v0.5.6 · Windows 10/11 · 单文件 exe · AGPL-3.0`
- H1: 让 Claude Code 和 Codex 操作你的其他 Windows 电脑
- Lead: Remote Control 是一个约 20 MB 的单文件 exe，免安装、免账号，默认 P2P 直连。远程桌面最高
  144 fps；远程 PowerShell 和文件传输不用开桌面画面；装好 Skill 后，Agent 用 `devices`、`exec`、`cp`
  三条命令操作你的其他电脑。
- Primary CTA: 下载 Windows 版 · meta `v0.5.6 · 20.8 MB · Windows 10/11`
- Secondary: 国内镜像（CNB） · 在线试一试（网页交互预览） · 全部平台
- Android visitor: 下载 Android 主控端 · `v0.5.6 · 5.4 MB · Android 10+（arm64）` · 手机只做主控，不能被控
- iOS visitor: 下载 iOS 预发布版 · `ios-v0.4.2 · 5.6 MB · iOS / iPadOS 16+` · 未签名 IPA，需用 Apple ID 自行签名侧载
- macOS / Linux visitor: 桌面端只支持 Windows 10/11。这台电脑可以用 Docker 运行自建中转，或者先试网页交互预览。

en

- Eyebrow: `v0.5.6 · Windows 10/11 · single exe · AGPL-3.0`
- H1: Let Claude Code and Codex operate your other Windows PCs
- Lead: Remote Control is a single ~20 MB exe with no installer and no account, connecting
  directly over P2P by default. Remote desktop runs at up to 144 fps. Remote PowerShell and file
  copy work without opening the desktop stream. With the Skill installed, an agent works on your
  other PCs through three commands: `devices`, `exec` and `cp`.
- Primary CTA: Download for Windows · meta `v0.5.6 · 20.8 MB · Windows 10/11`
- Secondary: Try the interactive preview · All platforms
- Android visitor: Download the Android controller · `v0.5.6 · 5.4 MB · Android 10+ (arm64)` · The phone controls PCs; it cannot be controlled
- iOS visitor: Download the iOS prerelease · `ios-v0.4.2 · 5.6 MB · iOS / iPadOS 16+` · Unsigned IPA: sign and sideload it with your Apple ID
- macOS / Linux visitor: The desktop app runs on Windows 10/11 only. On this machine you can run the private relay in Docker, or try the interactive preview.

Alternative H1 if testing shows remote-desktop visitors bounce: zh「远程桌面、远程终端和 AI Agent，
都在一个约 20 MB 的 exe 里」/ en "Remote desktop, remote shell and AI agents in one ~20 MB exe".

### 5.2 Section 02 · Agent

zh

- Index: `§02 / agent`
- H2: Agent 用的是你已有的连接和权限
- Body: 在「设置 → AI 集成 → 配置 AI Skills → 安装」一键写入 Skill，位置是 `~/.claude/skills` 和
  `~/.agents/skills`。Claude Code 和 Codex 读到 Skill 后，先用 `devices` 查看在线设备，再用 `exec`
  在其中一台上运行 PowerShell 命令，用 `cp` 传文件或文件夹。它们复用大厅里的连接和设备权限：「我的设备」
  免确认；「信任设备」第一次会在对方屏幕上弹窗确认；对方装了后台服务时，命令以管理员权限运行。
- Spec rows:
  - `exec` 在远程 PowerShell 中运行：装了 PowerShell 7 用 pwsh，否则用 Windows PowerShell 5.1，输出为 UTF-8。
  - stdout 和 stderr 分开回传。退出码与远程命令一致，本地或连接错误返回 255。
  - 本地 stdin 是管道时，内容会转发给远程命令。
  - 终端走独立连接（ALPN `rc/term/1`），不需要打开桌面画面。
- Replay note: 回放按 v0.5.6 的命令行输出格式编写，设备名和 ID 为示例。

en

- Index: `§02 / agent`
- H2: The agent uses the connections and permissions you already have
- Body: Settings → AI Integration → AI Skills → Install writes the Skill to `~/.claude/skills`
  and `~/.agents/skills`. Claude Code and Codex then call `devices` to see which PCs are online,
  `exec` to run a PowerShell command on one of them, and `cp` to copy files or folders. They reuse
  the lobby's connections and device permissions. My Devices run commands without a prompt.
  Trusted Devices show a prompt on the remote screen the first time. When the target has the
  background service installed, commands run as administrator.
- Spec rows:
  - `exec` runs in remote PowerShell: pwsh if PowerShell 7 is installed, otherwise Windows
    PowerShell 5.1, with UTF-8 output.
  - stdout and stderr come back separately. The exit code is the remote command's; local or
    connection errors exit with 255.
  - When local stdin is a pipe, it is forwarded to the remote command.
  - The terminal uses its own connection (ALPN `rc/term/1`), so no desktop stream is needed.
- Replay note: This replay follows the v0.5.6 CLI output format. Device names and IDs are
  examples.

### 5.3 Section 06 · Network

zh

- Index: `§06 / network`
- H2: 先直连，打不通再走你自己的中转
- Body: 连接基于 iroh（QUIC）。同一局域网直连延迟 1~5 ms。跨网络时，默认由 iroh 公共节点帮两端交换地址、
  协助打洞，画面和键鼠不经过公共节点。如果只剩公共节点这一条路，画面暂停，10 秒后结束会话。「公网辅助连接」
  可以在「设置 → 网络与发现」里关闭。
- Path Bench intro: 下面的模拟器使用 v0.5.6 选路代码（`select.rs`）的规则：每 1% 丢包按 10% 往返时间计入
  得分，得分接近时直连优先。活跃会话每 500 ms 探测全部路径，约 2 秒内踢掉失效路径，不需要重连。
- rc1 intro: 连接码 `rc1…` 单次有效，1 小时后过期。里面有对方公钥、8 字节一次性令牌、最多 8 个自建中转地址
  （或公共节点编号）和最多 3 个直连地址，用 Base58 编码，末尾 4 字节是 BLAKE3 校验。改错一个字符，校验就不通过。
- Bench readout example: 数据走「中转 B」，得分 52 ms。「中转 A」丢包 25%，已判定首选中转失效。

en

- Index: `§06 / network`
- H2: Direct first, then your own relay
- Body: Connections run on iroh (QUIC). On the same LAN a direct connection takes 1–5 ms. Across
  networks, public iroh nodes help the two ends exchange addresses and punch through NAT by
  default. Video and input never pass through them. If a public node is the only path left, the
  picture pauses and the session ends after 10 s. You can turn Public Relay Assist off in
  Settings → Network & Discovery.
- Path Bench intro: The simulator below uses the rules of the v0.5.6 path selector
  (`select.rs`). Each 1% of packet loss adds 10% to a path's round-trip score, and a direct path
  wins when scores are close. Active sessions probe every path every 500 ms and drop a dead one in
  about 2 s without reconnecting.
- rc1 intro: A connection code `rc1…` works once and expires after 1 hour. It holds the peer's
  public key, an 8-byte one-time token, up to 8 private relay URLs (or a public relay number) and
  up to 3 direct addresses, encoded in Base58 with a 4-byte BLAKE3 checksum at the end. Change one
  character and the checksum fails.
- Bench readout example: Data on Relay B, score 52 ms. Relay A: 25% loss, primary failed.

### 5.4 Section 07 · Relay

zh

- Index: `§07 / relay`
- H2: 一个 Docker 镜像，部署自建中转
- Body: 两端都在严格的公司或校园网（对称 NAT），或者防火墙屏蔽了所有 UDP 时，需要自建中转。rc-relay 是一个
  Docker 镜像，支持 linux/amd64 和 linux/arm64，也能跑在家里的树莓派上。它只转发你自己设备之间端到端加密的流量。
- Steps:
  1. 服务器放行 7843/TCP、7843/UDP 和 7842/UDP。
  2. 运行 `docker compose up -d`，再从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui` 复制中转码 `rcr1…`。
  3. 在每台电脑的「设置 → 自建中转」里粘贴中转码。
- Zero config: 默认自动探测公网 IP 并生成自签证书，地址和证书指纹写进中转码。动态 IP 用 `RC_RELAY_PUBLIC` 指定域名。
- Failover: 可以同时配置多个中转。首选中转断开或丢包达到 20% 时，约 2.5~3 秒切到备用中转；首选中转恢复稳定
  30 秒后切回。UDP 2.5 秒没有回包就改走 TCP。没有活跃会话时，中转不占带宽。
- TUI: `docker exec -it rc-relay ui` 打开终端管理界面。移除设备或踢出访客，1 秒内生效。

en

- Index: `§07 / relay`
- H2: Your own relay from one Docker image
- Body: When both ends sit behind strict corporate or campus networks (symmetric NAT), or a
  firewall blocks all UDP, you need a private relay. rc-relay is one Docker image for linux/amd64
  and linux/arm64, and it also runs on a Raspberry Pi at home. It forwards only end-to-end
  encrypted traffic between your own devices.
- Steps:
  1. Open 7843/TCP, 7843/UDP and 7842/UDP on the server.
  2. Run `docker compose up -d`, then copy the relay code `rcr1…` from `docker logs rc-relay` or
     `docker exec -it rc-relay ui`.
  3. Paste the relay code into Settings → Private Relays on each PC.
- Zero config: By default it detects its public IPs and creates a self-signed certificate; the
  address and certificate fingerprint go into the relay code. For a dynamic IP, set
  `RC_RELAY_PUBLIC` to a domain name.
- Failover: You can configure several relays. If the primary relay breaks or loses 20% of
  packets, traffic moves to a backup in about 2.5–3 s and returns once the primary has been stable
  for 30 s. If UDP gets no reply for 2.5 s, the relay connection switches to TCP. With no active
  session, relays use no bandwidth.
- TUI: `docker exec -it rc-relay ui` opens the terminal admin UI. Removing a member or kicking a
  guest takes effect within 1 s.

---

## 6. Risks and how to keep it fast

### 6.1 Performance budget (gzip estimates, to be measured in CI)

| Chunk | Loads | Estimate |
|---|---|---|
| Base: motion bootstrap, Lenis, GSAP core + ScrollTrigger, nav, release-client | eager, deferred | ~56 KB |
| Agent Replay engine + data | near viewport | ~9 KB |
| Path Bench | near viewport | ~9 KB |
| Shard Lab (incl. GF(256) RS) | near viewport | ~7 KB |
| Chroma Loupe (raw WebGL2) | near viewport | ~4 KB |
| rc1 Anatomy (Base58 + BLAKE3 from `@noble/hashes`) | near viewport | ~8 KB |
| Relay TUI replica, consent replica, .bat builder, site shell | near viewport | ~8 KB |
| three.js + hero scene | idle, desktop only | ~115–145 KB |
| **Total if everything loads** | | **~216–246 KB** (budget 350 KB) |

Other measures: preload only `inter-tight-latin-wght-normal.woff2`; fallback metrics with
`size-adjust` (Astro fonts API if stable in 7.x, otherwise capsize-generated) so the swap causes
no CLS; screenshots through `astro:assets` to AVIF/WebP (`android-hub.jpg` is 125 KB as JPEG);
`content-visibility: auto` with `contain-intrinsic-size` on sections below the fold; every
canvas loop behind IntersectionObserver and `visibilitychange`; DPR capped at 2. LCP is the H1
text in both languages (the zh H1 uses system fonts, so it has no font wait). A Lighthouse CI
budget file fails the build at LCP > 2.0 s (fast 4G desktop) or JS > 350 KB.

### 6.2 Risks

| Risk | Mitigation |
|---|---|
| Facts drift: 31 releases in 12 days. Versions, sizes and checksums go stale. | Build-time release fetch with fallback constants (already in `release.ts`), runtime refresh, scheduled weekly rebuild. Source chips pin tags. If the runtime version differs from the build version, hide the checksum unless the GitHub API returns an asset `digest` field (verify it is present before relying on it). |
| Copy claims something §5 forbids (macOS, App Store, auto-update, virtual display, the two-port relay wording). | `scripts/lint-claims.mjs` greps all `copy.ts` files for a deny list built from facts §5 and §6.1 and fails the build. |
| Transcripts invent output. | `check-replay-strings.mjs` (§4.1) checks every app string against the tagged source. |
| Agent-first H1 underserves visitors who want a ToDesk replacement. | The lead's second sentence states remote desktop and 144 fps; §04 comes third; an alternative H1 is drafted in §5.1. |
| Simulators misrepresent behaviour. | Path Bench runs a port of `choose()` with the Rust tests transcribed; Shard Lab uses the source's constants and shows the resend case; every simulator is labelled as a model with its source file and time scale. |
| Trade dress: Claude Code / Codex names and UI. | Text names only, generic agent pane, no logos. |
| Third-party app icons (VS Code, Edge, WeChat, QQ) in `android-hub.jpg`. | Use the screenshot inside the mobile section at moderate size; never crop it for the hero or OG image. |
| Inviting visitors to paste secrets (connection codes carry IPs and a token; relay codes carry a group key). | rc1 Anatomy edits only a generated sample; the .bat builder keeps the `rcr1…` placeholder. |
| CJK in mono columns breaks alignment (Han glyphs are not exactly 2ch in the fallback font, and Rust pads by char count). | ASCII device names in all transcripts and the TUI replica; Chinese only in prose lines and notices. |
| OS detection is wrong (iPadOS as Mac, unknown UAs). | Detection only reorders; "All platforms" is always one click away; SSR default is Windows. |
| Lenis and pinning fight touch scrolling on low-end Android. | Lenis off on coarse pointers; the one pin becomes a play button under 900 px. |
| GitHub API limit (60 requests/h unauthenticated) for runtime refresh. | Cache the response in `localStorage` for 1 h; on 403 keep build-time values silently. |
| Canvas demos inaccessible to screen readers. | Each has native controls, a text readout with `aria-live="polite"` on state changes only, and a static description. |
| Scope: five signature pieces plus secondary interactions. | Priority tags (P0/P1/P2) in §3 and §4; the P0 set alone is a complete site. |

---

## Appendix A. Proposed additions to facts.md

All read from upstream at tag `v0.5.6` with `git -C /d/AI/github/remote-control-ios show
tags/v0.5.6:<path>`. The lead should add them to facts.md before builders use them.

| ID | Fact | Source |
|---|---|---|
| F1 | `devices` prints one line per device as `{name:<16} {status:<12} {id}`; status is `checking`, `online`, `offline`, `unreachable` or `refused:<reason>`; empty list prints `no devices`. | `apps/remote-control/src/cli.rs` `devices()`; `src/node.rs` `fn row` |
| F2 | While a Trusted Device's user is asked, the CLI prints to stderr: zh `等对方在弹窗里点【允许控制】……` / en `Waiting for the remote user to click "Allow Control" in the popup...` | `src/term.rs` (WAITING frame handler) |
| F3 | `cp` prints `已复制 {n} 个文件，共 {size}` / `Copied {n} file(s), {size}`; size uses 1024-based KB / MB / GB with one decimal. | `src/term.rs` `size_text` |
| F4 | Unreachable target: `Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)` / `连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）`, exit 255. | `src/term.rs` (connect error), `EXEC_HELP` |
| F5 | Skill text written by the app: each `exec` starts a fresh PowerShell (no state between calls, default folder = remote user's home); non-interactive; the consent prompt waits up to 30 s; commands within 60 s do not prompt again; a banner on the remote screen shows it is being controlled and the remote user can disconnect; bash users should single-quote commands. | `src/term.rs` `const SKILL` |
| F6 | `cp`: `~` = remote home; a single letter + colon is a local drive; an existing destination folder receives the items; folders copy recursively; same-name files are overwritten. | `src/term.rs` `CP_HELP` |
| F7 | Path selector: switch only when better by 10% of the current score and ≥5 ms (`SWITCH_SHARE`, `SWITCH_MIN`); session paths stale after 1.5 s without data (`STALE_AFTER_SESSION`), others after 8 s; loss needs ≥20 packets in the 4 s window; public relays never carry data while another path is open; direct wins unless a relay is clearly better. | `crates/rc-proto/src/select.rs` |
| F8 | FEC: max datagram 1,400 B; shard header 15 B; parity share = clamp(10 + 3 × loss% + burst, 10, 50)%; at least 2 parity shards (more after long loss runs); each frame failing despite FEC adds 10 points (max 30), fading 2 points/s; when parity is not enough the viewer requests the missing shards again (`T_RESEND`, up to 256). Crate `reed-solomon-simd` 3.1.0. | `apps/remote-control/src/video_tx.rs` `MAX_DATAGRAM`; `crates/rc-stream/src/wire.rs` `SHARD_HDR`, `RESEND_MAX`; `rate.rs` `fec_pct`, `MIN_PARITY`, `BURST_*`; `fec.rs` `wanted`; `crates/rc-stream/Cargo.toml` |
| F9 | `rc1` payload v2: version byte `2`, 32-byte key, 8-byte token, find tag (`0` nowhere; `1` relay: URL count, then length + UTF-8 per URL; `2` public relay number), address count, then per address `4`/`6`, IP, port big-endian. Text = prefix + Base58(payload ‖ first 4 bytes of BLAKE3(prefix ‖ payload)). | `crates/rc-ident/src/conn_code.rs`, `text.rs` |
| F10 | `doctor` CLI prints `正在检测网络环境，请稍候（约 3~5 秒）…` / `Checking network environment (3–5 s)…`, then `Remote Control {version} — Network Diagnostics ({ms} ms)`, a headline (e.g. `Network looks great — ready for direct P2P`), and items tagged `[OK]`, `[WARN]`, `[ERR]`, `[INFO]` with `Fix:` lines. Item titles include `Cone NAT (eligible for P2P hole-punching)`, `Symmetric NAT (IPv4 P2P limited)`, `Windows Firewall allows this app`, `Public assist relay reachable over UDP`, `Proxy TUN / VPN virtual adapter detected`, `LAN environment OK`. The plain-text report never includes device keys or relay certificate pins / tokens. | `apps/remote-control/src/doctor.rs` `run_cli`, `to_plain_text`, check items |
| F11 | `exec` help examples: `remote-control exec laptop "Get-ComputerInfo \| Select-Object OsName, OsVersion"`; `Get-Content a.ps1 \| remote-control exec laptop "$input \| Out-String \| Invoke-Expression"`. | `src/term.rs` `EXEC_HELP` |
