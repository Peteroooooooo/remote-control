# Concept: 屏中屏 / Window Within

Angle: product-first. Author: creative direction pass, 2026-12-01.
Inputs: `ARCHITECTURE.md`, `research/facts.md` (fact IDs such as `D2`, `N7` below point to its rows),
the upstream demo `research/assets/index.html` (design tokens read from its `:root`), the icon, and the
four upstream screenshots. `research/demo-notes.md` and `research/inspiration.md` did not exist when
this was written, so the app tokens below were read directly from the demo's CSS.

---

## 1. Concept and rationale

**屏中屏 / Window Within.** The icon is two overlapping screens and a pointer: a sky-blue screen
behind, a cobalt screen in front, a white cursor between them. The site stages that picture with
the product's own UI: the real lobby sits on the front screen, the cursor double-clicks a device,
and the other PC's desktop arrives inside it. Every later scene is the same act at a different
scale (a desktop inside a phone hub, a terminal inside a desktop, a relay inside a network), so a
visitor sees the product work before reading a feature list.

Three rules carry the concept everywhere:

1. **Sky is remote, cobalt is local.** Anything belonging to the other PC is tinted `#7DB8FF`;
   anything on the visitor's side is cobalt `#2563C9 → #153B80`. Colour tells you which side you
   are looking at.
2. **The cursor causes every reaction.** Nothing animates on its own. The scripted cursor (the
   icon's pointer path) clicks, drags or types first, and the scene reacts 60–90 ms later. When the
   visitor's own pointer enters a scene, the scripted cursor fades out and hands over control.
3. **Carry, don't cut.** The object that ends one section starts the next (section 3.0 lists
   these carries). Hard cuts are used only between the four acts.

---

## 2. Art direction

### 2.1 Palette

App tokens are reused verbatim (from `index.html :root`); the page adds two darker grounds and the
icon colours. Contrast ratios were computed with the WCAG formula.

| Token | Hex | Role | Contrast notes |
|---|---|---|---|
| `--desk` | `#0b0c0f` | page ground (the desk at night) | |
| `--desk-2` | `#131417` | alternating section ground (demo uses it) | |
| `--chrome` | `#1b1c20` | app chrome, nav bar | app token |
| `--layer` | `#222428` | panels | app token |
| `--card` | `#2a2c31` | cards, table cells | app token |
| `--raised` | `#2d2f34` | hover/raised | app token |
| `--border` | `#313338` | 1 px borders | app token |
| `--text` | `#e6e7ea` | body text | 15.8:1 on desk |
| `--dim` | `#8f939b` | secondary text | 6.35:1 desk, 4.53:1 on card (AA floor) |
| `--faint` | `#6b6f77` | decoration and ≥24 px text only | 3.88:1, fails AA for body text |
| `--accent` | `#3b7fe0` | app accent: focus rings, active tab, My Devices | 4.93:1 on desk; never as small text on `--card` (3.52:1) |
| `--link` | `#8db6f0` | inline links | 9.39:1 |
| `--sky` | `#7DB8FF` | icon back screen = **remote side** | 9.47:1 |
| `--cobalt` | `#2563C9` | icon front screen = **local side** | white on it 5.67:1 |
| `--cobalt-deep` | `#153B80` | gradient end of the front screen | |
| `--ink` | `#0B1A36` | icon screen ink; "inside the remote screen" grounds | `--ink` on `--sky` 8.37:1 |
| `--green` | `#3fb950` | online, **direct path** | 7.70:1 |
| `--amber` / `--amber-text` | `#d29922` / `#e3b34a` | **relay path** (demo's amber dot), warnings | 7.75 / 10.07:1 |
| `--red` / `--danger` | `#e5534b` / `#ff8a83` | lost packets, failed paths; text uses `--danger` | 5.28 / 8.58:1 |
| `--violet` | `#b6a8ff` on `rgba(139,124,246,.16)` | Trusted Devices avatar (demo `.av.trusted`) | 9.35:1 |
| hairlines | `rgba(255,255,255,.04–.14)` | inner top highlight and dividers (demo uses this ladder) | |

Buttons:

- Primary CTA: fill `--sky`, label `--ink` (8.37:1), hover `#96C6FF`, pressed `#6AA9F5`. The
  download button is literally the remote screen's colour.
- Secondary: transparent, 1 px `rgba(255,255,255,.14)`, label `--text`, hover fill `--raised`.
- In-app replicas keep the app's own button styles (`.primary` blue, `.ghost`), so recreated UI
  looks like the screenshots.

Semantic map used by every diagram: direct = green, relay = amber, address exchange via public
iroh node = `--dim` dotted, lost/failed = red, local = cobalt, remote = sky.

### 2.2 Typography

Both Latin families are on `@fontsource-variable` (checked with `npm view`, v5.3.0):

| Use | Family | Package / file | Weight on the wire |
|---|---|---|---|
| Display + UI (Latin) | **Mona Sans** (GitHub's open-source grotesk, OFL) with `wdth` 75–125 and `wght` 200–900 | `@fontsource-variable/mona-sans/wdth.css`, file `mona-sans-latin-wdth-normal.woff2` | 98.1 KB (latin) |
| Code, numbers, HUD | **Geist Mono** variable `wght` | `@fontsource-variable/geist-mono`, `geist-mono-latin-wght-normal.woff2` | 23.1 KB |
| CJK | system fonts | none | 0 |

Why Mona Sans: the width axis carries the concept. Headlines "open" from `wdth 80` to `wdth 100` as a
window opens, and HUD numerals use the condensed end (`wdth 75`). Fallback if 98 KB is too much:
the `wght`-only file is 39.8 KB, and the width animation becomes a letter-spacing animation.

Stacks:

```css
--font-sans: "Mona Sans Variable", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei UI",
             "Microsoft YaHei", "Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC",
             system-ui, sans-serif;
--font-mono: "Geist Mono Variable", "Cascadia Mono", Consolas, "SFMono-Regular", Menlo,
             "Microsoft YaHei UI", monospace;   /* YaHei UI last so zh comments in code render */
```

Latin glyphs inside zh text render in Mona Sans; CJK glyphs fall through to the system font. zh
pages never set `letter-spacing` below 0 and never uppercase.

Type scale (fluid, 360 → 1600 px viewport):

| Step | en | zh | Line height | Settings |
|---|---|---|---|---|
| `display` (hero h1) | `clamp(48px, 6.4vw + 8px, 112px)` | `clamp(40px, 5.2vw + 8px, 88px)` | en 0.95, zh 1.1 | en `wght 680, wdth 100`, tracking -0.035em; zh weight 700 |
| `h2` | `clamp(34px, 3.4vw + 10px, 64px)` | `clamp(28px, 2.8vw + 8px, 52px)` | en 1.0, zh 1.2 | en `wght 640, wdth 110` |
| `h3` | 24 / mobile 20 | 22 / mobile 19 | 1.3 | `wght 600` |
| `stat` (big numbers) | `clamp(44px, 4vw + 12px, 80px)` | same | 1 | Mona Sans `wdth 75, wght 650`, `tabular-nums` (verify `tnum` in the font; fallback Geist Mono) |
| `lead` | 20 / mobile 18 | 19 / mobile 17 | en 1.5, zh 1.7 | |
| `body` | 16 | 16 | en 1.6, zh 1.75 | |
| `small` | 14 | 14 | 1.55 | |
| `label` | 12 mono, uppercase, +0.08em | 12 sans, no uppercase | 1.3 | |
| `code` | 14 / mobile 13 | same | 1.6 | Geist Mono `wght 450` |

### 2.3 Texture and lighting

- **The screens are the only light.** The page is a dark desk. Each panel spills its own colour
  onto the ground below it: cobalt under the local screen, sky behind the remote one. The Android
  hub screenshot already has a coloured halo around the phone, so the site extends a look the
  product shows.
- **Panel material** comes from the app: 1 px border `--border`, a top inner highlight
  `inset 0 1px 0 rgba(255,255,255,.06)`, radius 8–10 px for UI and 20–24 px for device frames, and a
  long soft shadow `0 40px 80px -20px rgba(0,0,0,.55)`.
- **Grain**: a 64×64 noise PNG (about 2 KB) at 3% opacity, `mix-blend-mode: overlay`, on grounds only
  and never on text or UI replicas.
- **Pixel truth**: when the camera gets close to a screen, a faint 1 px pixel grid and 16×16
  macroblock lines appear, a hint that this is a decoded video frame. It shows up only at zoom
  levels where it would be visible.
- No large `backdrop-filter` areas. Blur appears only on the nav bar (`blur(12px)`) and in the iOS
  replica, where Liquid Glass is part of the product (I11).

### 2.4 Iconography

- Custom SVG line icons on a 24 px grid, `stroke-width 1.6`, round caps and joins, `currentColor`,
  matching the demo's `svg.ic` rule. No emoji, no icon font.
- Set: lobby, monitor, laptop, desktop, phone, tablet, pencil, keyboard, terminal, agent (bracket
  plus spark), relay server, direct path, relay path, key, code (`rc1`), shield-check, shard,
  waveform, clipboard, multi-monitor, download, mirror, docker whale outline, GitHub mark (official
  SVG), copy, check, external.
- The **cursor glyph** is the icon's own path `M0 0 L0 92 L24 70 L40 106 L58 98 L42 63 L74 63 Z`,
  white fill with a `--ink` 12 px rounded stroke. It is the site's only filled glyph and the actor
  in every scene.
- The **app mark** is `public/icon.svg` as is. The logo is never redrawn.

### 2.5 Motion principles

| Token | Value | Use |
|---|---|---|
| `--ease-ui` | `cubic-bezier(.2,.8,.2,1)` | app's `--ease`; hovers, presses, menus |
| `--ease-spring` | `cubic-bezier(.22,1.2,.36,1)` | app's `--spring`; arrivals, cursor landing |
| `--ease-camera` | `cubic-bezier(.65,0,.35,1)` | non-scrubbed camera moves |
| `--ease-exit` | `cubic-bezier(.4,0,1,1)` | things leaving |
| press | 90–120 ms | cursor press, button press (app uses .12 s) |
| hover/state | 150–180 ms | app values |
| menu/panel | 220–320 ms | |
| arrival | 700 ms | a screen arriving inside another |
| cursor travel | `300 + 120·log2(d/w + 1)` ms (Fitts) on a slight arc, 3 px overshoot | |
| scroll scrub | `scrub: 0.6` | camera moves tied to scroll |

Rules:

1. Cause, then effect. The cursor press lands first, and the reaction starts 60–90 ms later.
2. One major motion per viewport at a time.
3. Live data (fps tick, RTT numbers, probe pulses) is the only motion that repeats, and it stops
   when the scene is off-screen.
4. No decorative parallax. Depth comes only from the camera moving through product panels.
5. Auto-play stops within 5 s or gets a visible pause control (WCAG 2.2.2).
6. `prefers-reduced-motion: reduce` makes every scene show its end state. Demos stay operable, and
   state changes happen instantly with a 150 ms opacity fade at most.

---

## 3. Information architecture

### 3.0 Acts and carries

| Act | Sections | Stage | Carry into next |
|---|---|---|---|
| I. Arrival | 01 Hero, 02 Picture, 03 Bad Wi-Fi | one pinned 3D stage | the frame breaks into shards (02→03); the rebuilt frame shrinks into a desktop window (03→04) |
| II. Hands | 04 AI agent and CLI, 05 Mobile | desktop, then phone and iPad | the desktop shrinks into the Android hub's live preview card (04→05); the phone's **+** pastes an `rc1…` code that flies out large (05→06) |
| III. Paths | 06 Connect and trust, 07 Networking, 08 Private relay, 09 Fleet | diagrams on `--desk` | the code's address fields become the two endpoints (06→07); the symmetric-NAT case drops in a relay (07→08); the relay TUI device list grows into a grid of PCs (08→09) |
| IV. Decide | 10 Comparison, 11 Download, 12 FAQ, 13 Footer | static, no WebGL | hard cut |

Nav (sticky, `--chrome` at 80% plus blur): app mark · 功能 / Features · 下载 / Download · 文档
(GitHub docs) · 在线试一试 / Demo · language switch `中 / EN` · GitHub link with star count (build-time
value, refreshed client-side, hidden if the fetch fails) · compact OS-aware download button that
appears after the hero leaves the viewport.

---

### 01 Hero: Arrival

**Purpose.** State what the product is in one line, show it working within 3 s, and offer the
download that matches the visitor's device.

**Content.**
- Eyebrow: `Windows 远程桌面 · 远程终端 · AI Agent` / `Windows remote desktop · terminal · AI agent`.
- H1 and sub-line: section 5.1.
- OS-aware primary CTA (logic below), secondary `在线试一试` (`/demo/?lang=…`, labelled 网页交互预览
  / interactive web preview, rule 5.20), tertiary text link `其他平台与国内镜像` → #download.
- Meta line under the CTAs: `v0.5.6 · 2026-11-29 · AGPL-3.0`.
- Proof strip (four stats, pinned to the composite as HUD badges, then laid out as a row):
  - `144 fps`: 画面菜单最高档，自动帧率跟随你的屏幕刷新率 / top of the picture menu; Auto follows your
    screen's refresh rate (D2, D3, rule 5.12)
  - `1–5 ms`: 同一局域网直连 / direct on the same LAN (N2)
  - `~20 MB`: 单个 exe，免安装 / one portable exe (P1)
  - `0`: 账号。本地密钥 + 连接码 / accounts; local keys + connection codes (X1)

**OS-aware CTA.** Detection uses `navigator.userAgentData?.platform`, then UA; iPadOS reports
`MacIntel` with `maxTouchPoints > 1`. The SSR default is the Windows variant, so the page works with
no JS. JS swaps only the text and href, and the button keeps a fixed min-width, so there is no
layout shift.

| Detected | Primary label | Meta | Target |
|---|---|---|---|
| Windows | 下载 Windows 版 / Download for Windows | `v0.5.6 · 20.8 MB · 单 exe，免安装` | `releases/latest/download/remote-control.exe` |
| Android | 下载 Android 版 / Download for Android | `v0.5.6 · 5.4 MB · Android 10+ · arm64 · 只做主控` | `releases/latest/download/remote-control.apk` |
| iPhone / iPad | iOS 预发布版 / iOS prerelease | `ios-v0.4.2 · 5.6 MB · 未签名，需侧载` | scrolls to the iOS card in #download (an IPA can't be installed by tapping a link) |
| macOS / Linux / ChromeOS | 在线试一试 / Try the online demo | `电脑端目前只支持 Windows 10/11` / `The desktop app runs on Windows 10/11 only` | `/demo/` plus a "所有下载" link |

Sizes come from bytes (`src/lib/release.ts`): 20,812,800 B → 20.8 MB, 5,372,308 B → 5.4 MB,
5,599,337 B → 5.6 MB (decimal MB, one rule site-wide).

**Layout, desktop (≥ 1024 px).** 12-column grid. Copy sits in columns 1–5, vertically centred.
The composite takes columns 5–12 and bleeds off the right edge. The composite reproduces the icon
geometry at scale: the front cobalt screen (icon rect 164×132 at 18,92) holds a 1:1 HTML replica of
the zh/en lobby (`lobby-devices.png`), and the sky screen (146×114 at 92,30) sits up and to the right,
blurred and emitting light. The whole stage is tilted (`rotateY(-14deg) rotateX(6deg)`). Height is
100svh, with the proof strip on the bottom edge.

**Layout, mobile (< 768 px).** Copy first (h1, sub-line, CTA full-width). Below it, only the front
screen is shown, flat (no tilt), at 92vw. The sky screen becomes a 12% inset glow. The proof strip
becomes a 2×2 grid.

**Interaction and animation.**
1. First paint: static pose, with the lobby visible and the cursor at the icon's cursor position.
   This is the LCP state, pure HTML/CSS.
2. +600 ms (idle): the cursor travels to the `笔记本 · 在线 · 9 ms · 直连` row under 我的设备 and
   double-clicks it, because My Devices connect prompt-free on double-click (D17). The row takes the
   app's pressed style.
3. The sky screen flies forward and lands inside the front screen's content area (`--ease-spring`,
   700 ms). It shows as 16×16 macroblocks for 120 ms, like a keyframe arriving, then the remote
   desktop replica resolves. At the same time, the h1 width animates `wdth 80 → 100`.
4. The badge `直连 · 9 ms` (the screenshot's own value; the replica is labelled as an
   illustration) docks top-right, the way the viewer's stats badge does in the demo (`#rd-stats`).
5. Scroll: the camera dollies through the front screen bezel into the remote desktop, which carries
   into 02.

On mobile, the cursor is replaced by the Android app's tap feedback: a white ripple marks a left
click (section 3.7 of facts). Reduced motion shows the arrived state directly, with no cursor.

---

### 02 Picture: the remote desktop

**Purpose.** Show desktop quality with the product's real controls and real numbers.

**Content (D1–D16, U1–U5).**
- Picture menu replica (`quality.rs`): 分辨率 自动 / 原生 / 1440p / 1080p / 720p; 帧率 自动 / 30 / 60 /
  120 / 144; 码率上限 自动 / 5 / 10 / 20 / 40 / 80 Mbps; 文字清晰（4:4:4）; 只走中转 (shown greyed,
  with the note "有自建中转时提供"); `按设备保存`.
- "自动 = 你这块屏幕的刷新率": the page measures the visitor's refresh rate with rAF deltas and
  prints `检测到 120 Hz → 自动帧率 120` (cap 144, D3). This is a true statement of how Auto works,
  computed on the visitor's own screen.
- Pipeline strip, five nodes: 采集 Windows.Graphics.Capture / DXGI → 编码 H.264 · HEVC on NVENC ·
  Quick Sync (oneVPL) · AMF → FEC Reed-Solomon → 解码 Media Foundation on D3D11 → 上屏 flip-model.
  Footnote: `全屏 11 ms / 窗口 15 ms、丢帧 11%：开发者在 120 Hz 笔记本上的一次实测（present.rs，2026-11-20）`.
- 4:4:4 loupe (below).
- Clipboard: text / images / files / folders; files are streamed while Explorer copies them, with
  Explorer's own progress and cancel (D14). Multi-monitor: numbered left to right, then top to
  bottom (D15). HDR displays are tone-mapped to SDR (D12, worded as a fact, not a feature).
- Shortcut row with keycaps: `Ctrl+Alt+Shift+Q` closes the window · `Ctrl+Alt+Shift+Z` releases
  keyboard and mouse · `Ctrl+Alt+Shift+←/→/1..9` switches display · `Ctrl+Alt+End` sends
  Ctrl+Alt+Del (needs the background service) (D16). Pressing the real combo on the page lights the
  keycap (`keydown` listener; the browser cannot intercept Win or Ctrl+Alt+Del, and the copy does
  not ask for them).
- Audio card: Opus 48 kHz, 20 ms frames, 128 kbps mono / 256 kbps stereo; lossless 24-bit PCM up to
  192 kHz; RED redundancy; volume per device 0–100; `仅在 Windows 主控端播放` (U6, rule 5.4).

**Desktop layout.** Pinned stage, 300vh of scroll. The remote desktop fills 80% of the viewport. A
copy column on the left changes across four steps: menu, loupe, pipeline, clipboard and shortcuts.
The audio card sits after the pin in normal flow.

**Mobile layout.** No pin. Each step is a stacked card with its own flat replica. The loupe is a
before/after split slider.

**Interaction.**
- Step 1: the cursor clicks the stats badge, the menu opens (220 ms). The visitor can change values,
  and a 120-frame "motion bar" redraws at the chosen fps (clamped to the measured refresh), so 30 vs
  60 vs 120 is visible on the visitor's screen.
- Step 2: the cursor drags the loupe over red-on-blue text (signature S2, section 4).
- Step 3: one pulse travels the pipeline. Each node lights as the pulse passes.
- Step 4: the cursor copies a folder icon from the remote side and drops it on the local side. An
  Explorer-style progress bar appears (replica, labelled).

---

### 03 Bad Wi-Fi: frames that survive loss

**Purpose.** Explain FEC, RED, BBR floor and Input Age Guard with one live model.

**Content.**
- FEC (D8): each frame is cut into equal shards that fit one datagram, plus Reed-Solomon parity
  shards. Any `data` of the `data + parity` shards rebuild the frame, so a lost datagram costs no
  retransmit round trip.
- Parity share (to add to facts.md, see 7.2): 10% minimum, plus 3× the measured loss (5% loss
  gives 25%), capped at 50%, at least 2 parity shards per frame, 1400-byte datagrams.
- Audio RED (U4): earlier audio frames ride in the same datagram on lossy links and path switches.
- Congestion (D10): BBR with a floor at the chosen video bitrate, so the first frames after a still
  screen are not held back.
- Input Age Guard (D11): keyboard and mouse input queued for more than ~2 s is dropped, so a
  reconnect never replays stale clicks.
- Wi-Fi media-streaming mode while streaming (D9).

**Desktop layout.** Full-width canvas (signature S1, Shard Storm). Controls sit on the left (loss
slider 0–20%, burst toggle, FEC on/off for comparison). Counters sit on the right. Below: three
small cards for RED, BBR floor and Input Age Guard, each with a 2-line mechanism.

**Mobile layout.** The canvas sits on top at 4:3. Controls go in a sticky bottom sheet. The cards
stack.

**Interaction.** At the end of 02, the desktop frame splits into its shard grid, which is the
carry. The visitor drags loss, and parity shards grow according to the real formula. With FEC off,
lost shards freeze the frame until a simulated retransmit (one RTT) arrives.

---

### 04 AI agent and CLI

**Purpose.** The differentiator: Claude Code and Codex can operate the visitor's other Windows PCs.

**Content (A1–A6, T1–T3, section 3.3).**
- Install path: `设置 → AI 集成 → 配置 AI Skills → 安装`; files land in `~/.claude/skills` and
  `~/.agents/skills`.
- Agent replay transcript (signature S5) with the real commands:
  `remote-control devices` · `remote-control exec laptop --cwd D:\proj "git status"` ·
  `remote-control cp .\report.pdf laptop:Desktop`.
- Behaviour list: PowerShell 7 (`pwsh`) if installed, else Windows PowerShell 5.1; UTF-8; stdout
  and stderr separate; exit code = remote command's; 255 = local or connection error; piped stdin is
  forwarded; the terminal uses its own connection (`rc/term/1`) with no desktop stream.
- Permissions by tier: 我的设备 run with no prompt; 信任设备 prompt once on the remote screen;
  elevated when the target has the background service (A3).
- Full command table (section 3.3 of facts, 12 rows) in a collapsible `<details>`.
- Note: `exe 不在 PATH，请用完整路径或在所在目录运行 .\remote-control.exe` (A6).
- Scope line, from rule 5.6: Claude Code and Codex only; Windows targets only.

**Desktop layout.** Two windows arrive inside the remote desktop. On the left is an agent pane
(generic terminal chrome titled `Claude Code`, text only, no third-party logos). On the right is the
target laptop's PowerShell showing the same command executing there. Copy sits above as a short
heading row, so the terminals get the width.

**Mobile layout.** One terminal, full width, 13 px mono, lines wrap with a hanging indent. The
remote pane becomes a toggle tab `本机 / laptop`.

**Interaction.** The replay types itself when 50% in view (about 9 s total, pause/replay button).
After it ends, an input line accepts a whitelist (`devices`, `exec laptop "<cmd>"`, `cp …`,
`doctor`, `--help`, `exec office "hostname"` → exit 255 with the real error string) with canned
outputs. Exit-code chips: `0` green, `255` red.

---

### 05 Mobile: Android and iOS (prerelease)

**Purpose.** Phones and tablets as controllers, with the real hub and the real gesture set.

**Content.**
- Android (M1–M12): Android 10+, arm64 only, APK 5.4 MB; PC Hub with live desktop preview and
  running-window cards (tap once to bring to front, again for full screen); top bar `直连 / 中转 · 延迟`;
  trackpad and direct-touch modes; full PC keyboard with F1–F12 and sticky modifiers (tap = next key,
  double-tap = hold); stylus with eraser; foreground service keeps the session 3 min in background;
  MediaCodec hardware decode to GLES.
- iOS / iPadOS prerelease (I1–I14): iOS 16.0+, iPhone and iPad, arm64, unsigned IPA 5.6 MB (sideload;
  a free Apple ID signature lasts 7 days); same Rust engine as Android; VideoToolbox decode; Apple
  Pencil with pressure and tilt (double-tap toggles eraser); Magic Keyboard trackpad and mouse drive
  the PC pointer; hardware keyboard keys go straight through; Liquid Glass on iOS 26+, ultraThinMaterial
  earlier; VoiceOver, Reduce Motion, Button Shapes.
- Limits stated in-line, not in fine print: 手机和平板只做主控，不能被控 · 当前版本没有声音 · App 界面只有中文
  · 没有终端、AI Skill 与剪贴板同步 (rules 5.2, 5.4, 5.5, 5.18).

**Desktop layout.** The remote desktop from 04 shrinks into the live-preview card of a landscape
phone that shows the real `android-hub.jpg` (the carry). To its right is an iPad frame. The Touch Lab
(signature S4) sits between them as a trackpad-shaped surface with a mini PC desktop above it. Two
spec columns sit below (Android | iOS 预发布).

**Mobile layout.** The visitor's phone becomes the controller: the Touch Lab fills the width, and
the mini PC desktop sits above it at 16:10. The hub screenshot comes next, then the spec lists as
tabs `Android / iOS`.

**iPad visual.** No iOS screenshot exists upstream (facts section 4). Until real screenshots are
captured from a device, the iPad shows an HTML replica of the hub (I4) with a visible label
`界面示意，按 ios-v0.4.2 README 绘制 / Illustration based on the ios-v0.4.2 README`.

**Interaction.** In the Touch Lab, gestures drive the mini desktop: tap = left click (white
ripple), hold 0.35 s and lift = right click (yellow ripple), two-finger slide = scroll, pinch = zoom
the canvas, three-finger tap = key bar. A pen with pressure or tilt (Pointer Events
`pressure`/`tiltX`/`tiltY`) shows live readouts: `这些就是 App 会发给电脑的笔数据`.

---

### 06 Connect and trust

**Purpose.** How two PCs meet, and why no account is needed.

**Content (D17, D18, N7, X1–X6).**
- Three steps as lobby replicas: LAN, where the other PC appears under 临时设备 and you click 控制,
  and the other side accepts; across networks, where you paste the code from 复制本机连接码 (or
  `Ctrl+V`); and 记住, which makes it a Trusted Device, after which `···` sets 我的设备 for
  prompt-free double-click.
- Device tiers, with the app's avatar colours: 临时设备 (approve each time, grey), 信任设备
  (remembered, violet), 我的设备 (prompt-free, lock-screen control and prompt-free AI only here,
  blue).
- Consent popup replica: Enter does nothing, so it can't be accepted by accident; Esc, close or the
  30 s countdown refuse (D18, `ASK_WAIT 30 s`).
- Code anatomy (from `conn_code.rs`, to add to facts): `rc1` + Base58(payload ‖ 4-byte BLAKE3 over
  prefix and payload). Payload is version `2`, the 32-byte key, the 8-byte one-time token, where to
  find it (none / up to 8 relay URLs / public relay number), and up to 3 direct addresses. Base58
  has no `0 O I l`, so a double-click selects the whole code. Single use, valid 1 hour.
- Keys: one Ed25519 device key per PC in `%APPDATA%\remote-control`; session windows use an
  ephemeral key plus an `rcd1…` proof signed by the device key, valid 12 h (X2).

**Desktop layout.** Left: the lobby replica with the three device groups. Right: the code dissector.
A sample `rc1…` string (generated at build time from fake values) "decodes" into a byte ruler whose
blocks are sized by byte count: `ver 1 · key 32 · token 8 · find 1+N · addrs 1+7/19 each · check 4`.

**Mobile layout.** The code string runs full-width (mono, wrapping). The byte ruler becomes a vertical
stack of labelled rows. The lobby replica follows.

**Interaction.** The phone's **+** from 05 pastes the code, which flies out to full width (the
carry). Hovering or focusing a ruler block highlights its row in a legend. The visitor can edit one
character of the sample: the page recomputes BLAKE3 in the browser (`@noble/hashes/blake3`, about 5
KB) and shows `校验失败：码有错字或缺了一段`, which demonstrates why a typo can't decode into a different
device. There is deliberately no "paste your own code" field: a real code carries a live one-time
token, and the site should not train users to paste it into web pages.

---

### 07 Networking: direct first

**Purpose.** NAT traversal and path selection, with honest limits.

**Content (N1–N6, G1–G5, section 3.1).**
- iroh (QUIC), no account, hole-punching by default.
- Public Relay Assist: public iroh nodes only exchange addresses and never carry video or input. If
  only a public path is left, the picture pauses and the session ends after 10 s (N3). It can be
  turned off under 设置 → 网络与发现 → 公网辅助连接.
- The connectivity matrix, verbatim (7 rows, facts section 3.1), drives the simulator.
- Path selection: scored by RTT and loss, where each 1% loss counts as +10% RTT over a 4 s window;
  direct always beats relay; probe every 500 ms; a dead path is dropped in about 2 s with no
  reconnect (N4, N5).
- LAN discovery on UDP 47821 every 2 s (N6).
- Network Diagnostics (`remote-control doctor` or 设置 → 网络诊断): it checks NAT type (cone /
  symmetric), IPv6 direct / NAT66, Windows Firewall, proxy/TUN interference, public assist over UDP,
  LAN discovery, and private relay latency and failure reason. It has 4 one-click fixes (public
  assist, IPv6, firewall, relay setup) and exports a sanitized report. Android and iOS have a
  network check.

**Desktop layout.** Path Lab (signature S3) runs full width: endpoint A on the left (cobalt, this
PC) and endpoint B on the right (sky, the other PC), with network-type pickers under each, the path
drawn between them, the public iroh node above as a dotted lane, and a result line in plain words.
Below it sit the path-score panel and a doctor-report replica.

**Mobile layout.** Endpoints are stacked top and bottom, with the path vertical. Pickers are
segmented chips in a horizontal scroller. The score panel goes in a `<details>`.

---

### 08 Private relay and failover

**Purpose.** For networks that can't hole-punch: one Docker image, and failover between relays.

**Content (R1–R12, section 3.5).**
- `rc-relay` forwards only end-to-end encrypted traffic for your own devices. Image
  `ghcr.io/peteroooooooo/rc-relay:latest`, `linux/amd64` and `linux/arm64`. It also runs on a home
  Raspberry Pi; with public IPv4 at home it serves every network, while IPv6-only serves only
  IPv6 networks (R11).
- Compose file verbatim (facts section 3.5) with a copy button. Ports:
  `服务器放行 7843/TCP、7843/UDP 和 7842/UDP` (R7; never only the main README's two ports).
- Steps: open the ports · copy the relay code from `docker logs rc-relay` or
  `docker exec -it rc-relay ui` · paste into 设置 → 自建中转 on each PC.
- Zero config: it detects public IPs and makes a self-signed cert, with the fingerprint in the relay
  code. For a dynamic IP, set `RC_RELAY_PUBLIC` (Cloudflare: DNS-only). Custom TLS with
  `cert_mode = "Reloading"`.
- Groups: members share a relay code, and code groups are isolated from each other. Guests are a
  member's My / Trusted / active Temporary Devices. A consumed connection code grants 10 min of
  temporary relaying (R3, R10).
- Failover: PCs stay connected to every configured relay and put all of them in their codes; idle
  relays carry nothing. If the primary breaks or loses ≥ 20%, traffic moves in ~2.5–3 s and returns
  after 30 s stable. UDP fast path with TCP fallback after 2.5 s without replies (R4–R6).
- TUI: `docker exec -it rc-relay ui`; removing a device or kicking a guest takes effect within 1 s;
  keys `n c r d u`; `rc-relay ui --demo` previews with mock data (R9).

**Desktop layout.** Left column: compose block and ports as three chips. Right: the live TUI
replica (monospace grid rebuilt from `relay-tui.png`, demo data, documentation IPs
`203.0.113.7` / `2001:db8::7`). Beneath it, the failover rig: the lobby sidebar replica
(`自建中转 relay-a 已连 / relay-b 备用`, from the screenshot) wired to two relay nodes, with a loss
slider on relay-a.

**Mobile layout.** Compose block (horizontal scroll inside the code block only), then ports, then
the TUI as a 40-column scaled replica (tap the keys bar to send keys), then the failover rig.

**Interaction.**
- TUI: focusable and keyboard-driven (`↑↓ Tab n c r d u`), mirroring the real shortcuts. `d` on a
  guest removes it, and the lobby replica shows the session ending within 1 s.
- Failover: drag relay-a loss past 20%. A 2.5–3 s timer ring fills, the session pill moves to
  relay-b, and the frame counter never stops. Return to 0% and a 30 s "stable" ring counts down
  (with a clearly labelled `×10` speed toggle), then the session moves back. A `屏蔽 UDP` toggle
  shows the 2.5 s wait and the UDP → TCP label change.

---

### 09 Fleet: deploy to a room of PCs

**Purpose.** IT and family-admin use: batch config, background service, quiet signed updates.

**Content (B1–B4, S1–S5, P1–P4, sections 3.4 and 3.6).**
- `deploy.bat` / `部署.bat` verbatim (4 lines), with the `%~dp0` explanation and the admin note.
- The `set` table: 9 keys (`relay public lan name language boot lock awake host-only`). Only the
  given keys change; a running lobby applies them at once; a wrong value changes nothing and exits
  non-zero. `host-only` hides pasting codes, Control, Terminal and AI Integration, and is command
  line only.
- Background service: 设置 → 后台服务 → 安装 (admin). Start with Windows, stays online after the window
  closes, control on the lock screen, sign-in screen and UAC prompts (lock screen for My Devices
  only), prevents sleep on AC power without changing power settings. Config and keys live in
  `%APPDATA%\remote-control`.
- Updates: manual only, no popups. `latest.json` is Ed25519-signed over the version and SHA-256, the
  download is SHA-256-checked, HTTPS only, and GitHub and CNB are queried in parallel (first valid
  answer wins). `remote-control update --check` / `-y`.

**Desktop layout.** The relay TUI's device list from 08 expands into a 4×3 grid of PC tiles named
`财务-01…财务-12` / `Finance-01…`. The `.bat` sits left. Running it lights the tiles one by one and
adds each to the TUI list. Service and update cards go below.

**Mobile layout.** `.bat`, then a 3×4 tile grid at small size, then cards.

**Interaction.** A `运行` button types the `.bat` lines. One tile shows a deliberate typo
(`public of`) and stays unchanged with `exit 1`, which demonstrates the all-or-nothing rule (B3).
The tiles are illustrative and labelled.

---

### 10 Comparison

**Purpose.** Honest positioning, using the README's own table.

**Content.** The README table verbatim (facts section 3.2, zh and en; en uses "Sunlogin"). The
Platform row adds a separate line `iOS / iPadOS 16+ 主控（预发布）`. Caption: `摘自项目 README，iOS
一行为本站补充` / `Adapted from the project README; the iOS line was added by this site`. No extra
rows, no scores.

**Desktop layout.** A 4-column table. The Remote Control column is framed as a cobalt "screen"
(1 px sky top highlight, faint glow). Row headers are sticky on horizontal scroll.

**Mobile layout.** One card per row (AI Agent / CLI, 账号, 形态, 连接与中转, 平台). Inside each card, the
Remote Control answer comes first and is highlighted, followed by RustDesk and ToDesk / 向日葵.

**Interaction.** Hover or focus on a row dims the others to 60%. That's all.

---

### 11 Download

**Purpose.** Every platform and mirror, verifiable.

**Content (facts section 4).**

| Card | Content |
|---|---|
| Windows (被控 + 主控) | `remote-control.exe` · v0.5.6 · 2026-11-29 · 20.8 MB · Windows 10/11 · single portable exe, not on PATH · the host needs a GPU hardware H.264/HEVC encoder in v0.5.6 (rule 5.13) · buttons: GitHub (`releases/latest/download/remote-control.exe`), 国内镜像 CNB (`…/download/v0.5.6/remote-control.exe`) · SHA-256 from `latest.json` at build time (truncated, copy for full) |
| Android (主控) | `remote-control.apk` · v0.5.6 · 5.4 MB · Android 10+ · arm64-v8a only · GitHub + CNB · SHA-256 · "App 界面为中文" |
| iOS / iPadOS (主控, 预发布) | `remote-control.ipa` · ios-v0.4.2 · 2026-11-30 · 5.6 MB · iOS 16.0+ · unsigned. Steps: 1) download the IPA 2) sign and install over USB with Sideloadly or AltStore using a free Apple ID 3) enable Developer Mode and trust the certificate 4) re-sign every 7 days (a paid developer account removes the limit). Not on the App Store or TestFlight. GitHub only (no CNB IPA documented). |
| Relay (Linux, Docker) | `ghcr.io/peteroooooooo/rc-relay:latest` · amd64 / arm64 · ports 7843/TCP, 7843/UDP, 7842/UDP · link to the relay docs and the home relay guide |
| Try first | `/demo/` interactive preview (zh/en), labelled 网页交互预览 |

Footer links: all releases, release page for `ios-v0.4.2`, CNB releases page, AGPL-3.0 license.
Version, size and date are rendered at build time from the GitHub API with the fallback in
`src/lib/release.ts`, then refreshed client-side.

**Desktop layout.** A 3-column card grid (Windows, Android, iOS), with relay and demo as a wide
second row. The detected-OS card gets the sky border and moves first.

**Mobile layout.** A single column with the detected-OS card first. The iOS steps sit in a
`<details>`.

**Interaction.** Copy buttons for hashes and the `docker` image name. No animation beyond the
hover state.

---

### 12 FAQ

`<details>` items (keyboard and screen-reader friendly, no JS). Answers are 1–3 sentences, each
traceable:

1. 支持 macOS / Linux 吗？ Not as host or controller. Windows 10/11 only; Linux runs only the relay (5.1).
2. 能用手机控制、或控制手机吗？ Phones and tablets control PCs; they can't be controlled (M2, I1).
3. 公共节点会看到我的画面吗？ Public iroh nodes only exchange addresses; video and input never pass
   through them; it can be turned off (N3, X3).
4. 为什么有时需要自建中转？ When both ends are on strict symmetric NAT, or a firewall blocks all UDP (3.1).
5. 中转服务器要开哪些端口？ 7843/TCP, 7843/UDP, 7842/UDP (R7).
6. 连接码会过期吗？ Single use, valid 1 hour (N7, X6).
7. iOS 版为什么 7 天要重签？ Free Apple ID signatures last 7 days; a paid account removes it (section 4).
8. 手机上有声音吗？ Not in current releases; audio plays on the Windows viewer (U6, 5.4).
9. 被控电脑需要独立显卡吗？ v0.5.6 needs a hardware H.264/HEVC encoder on the host GPU, including
   Intel Quick Sync and AMD AMF (D4, 5.13).
10. 会自动更新吗？ No. Check in Settings or run `remote-control update`; the manifest is
    Ed25519-signed (P1–P3).
11. 许可证？ AGPL-3.0 (X8).
12. 锁屏时能连吗？ Yes, with the background service installed, and only for My Devices (S2, 5.15).

**Layout.** Two columns on desktop (questions left, a short "still stuck" block right with
`remote-control doctor` and links to GitHub Issues and LINUX DO). One column on mobile.

---

### 13 Footer

App mark plus `REMOTE CONTROL`; the one-liner from the README; columns for 产品 (features anchors,
demo), 下载 (GitHub releases, CNB mirror, relay image), 文档 (Android guide, home relay guide, relay
README), 社区 (GitHub, LINUX DO); the line `AGPL-3.0 · 源代码 github.com/Peteroooooooo/remote-control`;
language switch. The footer ends with the icon's two screens drawn at 40% opacity. When the footer
enters the viewport, the cursor glyph slides back to its rest position from the icon: the film ends
on the logo.

---

## 4. Signature interactive pieces

Shared infrastructure (owned by lead in `src/lib/`):

- **`stage.ts`, one WebGL context.** A single fixed, full-viewport `<canvas>` behind the content.
  Each scene registers a DOM anchor; every frame the renderer sets `scissor/viewport` to the
  anchor's rect and draws that scene's view (the drei `View` technique without React). One context
  avoids iOS Safari's context limits, and one rAF loop renders only views that are on-screen.
  three.js is split into two chunks: `three/math + CSS3DRenderer` (about 25 KB gzip, needed for the
  hero pose) and `WebGLRenderer + shaders` (about 115 KB gzip, `import()` on idle after LCP, and
  only if WebGL2 is available, `saveData` is off and the device isn't low-tier).
- **`cursor.ts`, the cursor actor.** It animates the icon-path cursor along Fitts-timed arcs and
  emits `press`/`release` events that scenes subscribe to. It's `aria-hidden`, never takes focus,
  and yields when a real pointer or keyboard focus enters the scene.
- **`quality.ts`.** Tier detection: `hardwareConcurrency`, `deviceMemory`, WebGL renderer string,
  `saveData`, a measured frame time for the first 30 frames. Tier 0 (no WebGL, reduced motion, save
  data) uses static and CSS fallbacks; tier 1 is mobile (no bloom, half-res); tier 2 is desktop.

### S0. Arrival (hero 3D composite, DOM in 3D)

**What it is.** The panels are real DOM: crisp text, translatable, selectable, accessible. They are
placed in 3D with `CSS3DRenderer` from the same three.js camera that the WebGL layer uses, so light,
glow and floor reflection line up with the HTML to the pixel.

**Implementation sketch.**
- The scene graph holds `Object3D`s for the front screen, the back screen, the cursor and the HUD
  badge. `CSS3DRenderer` writes `matrix3d` to each DOM panel. The SSR CSS transform equals frame 0
  of the camera, so JS takes over without a jump (the matrix is precomputed at build and inlined as a
  CSS custom property).
- WebGL layer, behind the DOM: (1) emissive quads with the same matrices, textured with 256 px
  thumbnails of each panel captured at build time with Playwright from the same HTML; (2) a
  quarter-res FBO and a 4-pass dual-Kawase blur for the colour spill, added onto the desk plane;
  (3) a mirrored, blurred and faded copy for the floor reflection; (4) the arrival effect, a
  fragment shader that reveals the incoming screen as 16×16 blocks over 120 ms, ordered by a hash.
- GSAP timeline: cursor travel → double-click → back screen flight (`--ease-spring` 700 ms) →
  macroblock reveal → badge dock → h1 `font-variation-settings` `wdth 80→100`. A ScrollTrigger scrub
  then dollies the camera through the bezel (`camera.position.z` and fov) into 02.

**Perf budget.** Hero JS before WebGL is ≤ 40 KB gzip (three math + CSS3D + cursor + GSAP core). GPU
≤ 2 ms/frame on an Intel Iris Xe at 1080p (bloom at quarter res, DPR capped at 2 for DOM and at 1
for the FBO). The loop stops when the hero leaves the viewport. No layout reads inside the rAF; panel
sizes are cached on resize.

**Reduced motion.** Static arrived pose, no cursor, no scrub; the CSS glow is a `radial-gradient`.

**Mobile.** No tilt, no WebGL by default (tier 1 enables only the glow quad). The tap ripple
replaces the cursor. The CSS3D transform stays flat to avoid iOS text-rasterisation blur.

### S1. Shard Storm (FEC packet-loss demo)

**What it is.** One real-looking frame (a crop of the remote desktop replica) is cut into shards
and sent across a lossy link. The visitor controls loss and sees parity grow and frames rebuild
without waiting for retransmits.

**Model** (pure function, unit-tested, every constant cited):
`fecPct = clamp(ceil(10 + 3·loss% + burstAllowance), 10, 50)`, `parity = max(ceil(data·fecPct/100), 2)`,
frame OK iff `received ≥ data`. The frame is shown as `data = 24` shards (illustrative frame size;
the real count depends on bytes / 1400). Bursts drop runs of 8 consecutive shards, the burst pattern
named in `rate.rs`. With FEC off, a failed frame holds the previous picture for one simulated RTT
(slider 20–200 ms) before a retransmit.

**Implementation sketch.** Canvas 2D (no WebGL needed). Shards are a struct-of-arrays pool (Float32
positions, Uint8 state), drawn as `fillRect` batches per state colour: data = sky, parity = cobalt,
lost = red falling with gravity, rebuilt = green flash. The frame image is drawn with `drawImage`
from 24 source rects. Counters update in DOM at 4 Hz with `aria-live="polite"` on a summary
sentence: `丢包 5%：每帧加 25% 校验分片，最近 100 帧全部还原`.

**Perf budget.** ≤ 600 live shards, 1.5 ms CPU/frame on a mid laptop, about 7 KB gzip. It runs only
while ≥ 25% visible and pauses on `visibilitychange`. A pause button sits next to the controls.

**Reduced motion.** No flying shards. A static grid shows which shards were lost and rebuilt for the
current slider value, recomputed on input, plus the same counters.

**Mobile.** `data = 12` shards and a 4:3 canvas, with controls in a bottom sheet. Touch-drag on the
slider only, so the canvas never captures scroll.

### S2. Codec loupe (4:4:4 vs 4:2:0)

**What it is.** A draggable magnifier over small coloured text on the remote desktop. Half the loupe
shows full chroma (4:4:4), the other half shows chroma averaged over 2×2 pixels (4:2:0). Red-on-blue
text visibly smears in the 4:2:0 half. The label says `原理演示：色度抽样对文字的影响；文字清晰模式 = HEVC
Main 4:4:4` (D5), so it doesn't read as a measurement of the product's encoder.

**Implementation sketch.** At build, the text tile is rendered to a PNG (Playwright, DPR 1, with no
font smoothing differences across machines). At runtime, a fragment shader in the shared context
converts RGB→YCbCr (BT.709), samples Cb/Cr at the 2×2 block centre for the 4:2:0 half, converts back,
and magnifies 6× with nearest-neighbour so pixels show. A split line follows the pointer.

**Perf budget.** One textured quad, < 0.3 ms GPU, about 2 KB of shader plus the WebGL chunk that is
already loaded.

**Reduced motion / no WebGL.** Two pre-rendered 6× crops side by side (each AVIF about 8 KB),
computed at build with the same maths in Node.

**Mobile.** The loupe is fixed in the card, and a before/after slider replaces dragging.

### S3. Path Lab (NAT traversal, path scoring, failover)

**What it is.** One simulator used in two sections. In 07 the visitor picks the network on each end
and sees the documented outcome. In 08 the same rig gains relays and failover.

**Model.** A data table copied from the README matrix (facts section 3.1) and a resolver with
documented outcomes only:
`both LAN → LAN direct 1–5 ms` · `either UDP-blocked → private relay over TCP` · `both strict
symmetric → private relay` · `both IPv6 → IPv6 direct` · `either public IP → direct` · `both virtual
LAN → over virtual adapter` · `home ↔ home → NAT hole-punch`. A combination the README doesn't list
(for example home cone ↔ strict symmetric) shows `README 未列出这种组合。运行 remote-control doctor
查看两端的 NAT 类型` instead of a guess.
Path scoring: `score = rtt · (1 + 0.1 · loss%)`, and a relay path is chosen only when no direct path
is alive. Probes pulse every 500 ms; a cut path is dropped after ~2 s.

**Implementation sketch.** SVG with GSAP: endpoints, two NAT "doors", the public iroh node, paths as
`<path>`s with `stroke-dasharray` animation. Hole-punch is animated as two packets leaving at the
same time and passing through each other's door (the door opens when the outgoing packet passes).
For symmetric↔symmetric the packets bounce off the doors and a relay node drops in, which carries
into 08. Pickers are native radio groups styled as chips, so the lab is keyboard-operable for free.
The result sentence sits in `aria-live`.

**Perf budget.** ≤ 60 SVG nodes animated, about 9 KB gzip, no canvas. Probe pulses use CSS
animations on transforms and are paused off-screen with `animation-play-state`.

**Reduced motion.** No packets; the paths appear in their final state and the result text updates.

**Mobile.** Vertical layout: A on top, B at the bottom, the public node to the side. Chips sit in a
horizontal scroller.

### S4. Touch Lab (gesture playground)

**What it is.** The Android/iOS gesture set (facts section 3.7) running in the browser, driving a mini
PC desktop: a window you can click, right-click (context menu), drag, scroll and zoom.

**Implementation sketch.** Pointer Events with a per-mode state machine (trackpad and direct),
mirroring the guide's table: one-finger slide moves the cursor (no inertia); tap = left click; tap
then press and drag = left drag; hold 0.35 s and lift = right click (never drags); two-finger tap =
right click (at the midpoint in direct mode); two-finger parallel slide = scroll; pinch = zoom the
local canvas; three-finger tap = key bar. White and yellow ripples. `touch-action: none` only inside
the pad. Mouse fallback: click = tap, hold = long press, wheel = two-finger scroll, Ctrl+wheel =
pinch. Keyboard fallback: arrows move the cursor, Enter = click, Shift+F10 = right click. The
pen readout shows `pressure`, `tiltX`, `tiltY` live when `pointerType === 'pen'`.

**Perf budget.** DOM transforms only, about 8 KB gzip, no rAF when idle.

**Reduced motion.** Ripples become 150 ms opacity flashes; everything else is unchanged (user-driven).

**Mobile.** This is where the piece is best: the visitor's real phone becomes the controller. A
mode switch `触控板 / 直触` sits above the pad, and pinch inside the pad never zooms the page.

### S5. Agent Replay (AI agent and CLI)

**What it is.** A scripted session in which an agent answers "笔记本上的 D:\proj 有没有没提交的改动？" by
calling the real CLI, with the remote laptop's side shown next to it.

**Script** (output formats from source, values illustrative):
1. The agent reads the Skill `remote-control` (its real description line from `term.rs`).
2. `remote-control devices` prints `laptop           online       <64-hex id>` (format
   `{name:<16} {status:<12} {id}` from `cli.rs`).
3. `remote-control exec laptop --cwd D:\proj "git status"` streams stdout, then shows the exit chip `0`.
4. `remote-control cp .\report.pdf laptop:Desktop` prints `Copied 1 file(s), 2.3 MB` (format from
   `term.rs`).
5. Optional failure branch: `exec office "hostname"` prints the real stderr string `Could not connect to
   peer: no response (device may be powered off, offline, asleep, or unreachable)` and the chip `255`.

**Implementation sketch.** A DOM terminal (not xterm.js) with a token-timed typewriter: commands are
typed at 30–45 ms/char with jitter, output appears in chunks. Both panes are driven from one JSON
script, so zh and en share timing. An input line accepts the whitelist after playback.

**Perf budget.** About 5 KB gzip, one `setTimeout` chain, which stops when off-screen.

**Reduced motion.** The full transcript renders statically, and the input still works.

**Mobile.** One pane with a `本机 / laptop` toggle, and lines wrap.

---

## 5. Draft copy

Copy follows `ARCHITECTURE.md`: plain, mechanism plus number, no "not X but Y", no rhetorical
questions, no stacked adjectives. Terms follow facts section 6.2.

### 5.1 Hero

| | zh | en |
|---|---|---|
| Eyebrow | Windows 远程桌面 · 远程终端 · AI Agent | Windows remote desktop · terminal · AI agent |
| H1 | 把另一台电脑放进这块屏幕 | Put your other PC on this screen |
| Sub | 单个 exe，约 20 MB，免安装、免账号。基于 Rust 与 iroh，默认打洞直连，同一局域网 1~5 ms。Claude Code 和 Codex 也能通过它在你的其他 Windows 电脑上跑命令、传文件。 | One portable exe, about 20 MB, no installer and no account. Built with Rust and iroh, it hole-punches a direct connection by default: 1–5 ms on the same LAN. Claude Code and Codex can use it to run commands and copy files on your other Windows PCs. |
| CTA (Windows) | 下载 Windows 版 | Download for Windows |
| CTA meta | v0.5.6 · 20.8 MB · 单 exe，免安装 | v0.5.6 · 20.8 MB · single exe, no installer |
| Secondary | 在线试一试 | Try the online demo |
| Secondary note | 网页交互预览 | Interactive web preview |
| Tertiary | 其他平台与国内镜像 | Other platforms and mirrors |
| macOS/Linux note | 电脑端目前只支持 Windows 10/11。手机和平板可以做主控。 | The desktop app runs on Windows 10/11 only. Phones and tablets can be controllers. |
| Stat 1 | 144 fps · 画面菜单最高档，自动帧率跟随你的屏幕刷新率 | 144 fps · top of the picture menu; Auto follows your screen's refresh rate |
| Stat 2 | 1–5 ms · 同一局域网直连 | 1–5 ms · direct on the same LAN |
| Stat 3 | 约 20 MB · 一个 exe，下载即用 | ~20 MB · one portable exe |
| Stat 4 | 0 个账号 · 靠本地密钥和连接码识别设备 | 0 accounts · devices are identified by local keys and connection codes |
| Badge | 直连 · 9 ms | Direct · 9 ms |
| Illustration label | 界面示意 | Illustration |

### 5.2 AI agent and CLI (section 04)

| | zh | en |
|---|---|---|
| Label | AI Agent 与命令行 | AI agents and CLI |
| H2 | 让 Claude Code 操作你的另一台电脑 | Let Claude Code work on your other PC |
| Lead | 在「设置 → AI 集成 → 配置 AI Skills」点安装，Skill 会写入 `~/.claude/skills` 和 `~/.agents/skills`。之后 Claude Code 和 Codex 可以调用 `devices`、`exec`、`cp`，用的是大厅里已有的连接和设备权限。 | Click Install under Settings → AI Integration → AI Skills, and the Skill is written to `~/.claude/skills` and `~/.agents/skills`. Claude Code and Codex can then call `devices`, `exec` and `cp`, using the lobby's existing connections and device permissions. |
| Point 1 title | 远程 PowerShell | Remote PowerShell |
| Point 1 | `exec` 在对方电脑的 PowerShell 里运行：装了 PowerShell 7 用 pwsh，否则用 Windows PowerShell 5.1。stdout 和 stderr 分开回传，退出码就是远程命令的退出码；本地或连接出错时返回 255。 | `exec` runs in the other PC's PowerShell: pwsh if PowerShell 7 is installed, Windows PowerShell 5.1 otherwise. stdout and stderr come back separately, and the exit code is the remote command's. Local or connection errors exit with 255. |
| Point 2 title | 权限跟着设备走 | Permissions follow the device |
| Point 2 | 「我的设备」直接执行。「信任设备」第一次会在对方屏幕上弹窗确认。对方装了后台服务时，命令以管理员权限运行。 | My Devices run commands right away. Trusted Devices show a prompt on the remote screen the first time. If the target has the background service installed, commands run as administrator. |
| Point 3 title | 不用开桌面画面 | No desktop stream needed |
| Point 3 | 终端走独立连接。传文件或文件夹用 `cp`，远程一侧写成 `设备:路径`，参数对调就是下载。 | The terminal uses its own connection. `cp` copies files or folders; write the remote side as `device:path`, and swap the arguments to download. |
| Note | exe 不会加入 PATH。命令行里请写完整路径，或在 exe 所在目录用 `.\remote-control.exe`。 | The exe is not added to PATH. Use its full path, or `.\remote-control.exe` in its folder. |
| Scope | Skill 支持 Claude Code 与 Codex，操作对象是运行 Remote Control 的 Windows 电脑。 | The Skill supports Claude Code and Codex, and works on Windows PCs running Remote Control. |
| Replay prompt | 笔记本上的 D:\proj 有没有没提交的改动？ | Does D:\proj on my laptop have uncommitted changes? |

### 5.3 Networking (section 07)

| | zh | en |
|---|---|---|
| Label | 网络 | Networking |
| H2 | 先打洞直连，必要时才走中转 | Direct first, relay only when needed |
| Lead | 连接基于 iroh（QUIC）。默认由 iroh 的免费公共节点交换双方地址、协助打洞。这些节点不转发画面与键鼠；如果只剩经过公共节点的线路，画面会暂停，10 秒后结束会话。 | Connections run on iroh (QUIC). By default, free public iroh nodes exchange the two addresses to help hole-punching. They never carry video or input: if only a path through a public node is left, the picture pauses and the session ends after 10 s. |
| Switch note | 可在「设置 → 网络与发现 → 公网辅助连接」关闭。 | Turn it off under Settings → Network & Discovery → Public Relay Assist. |
| Lab: picker A | 这台电脑的网络 | This PC's network |
| Lab: picker B | 对方电脑的网络 | Other PC's network |
| Lab: unlisted | README 未列出这种组合。运行 `remote-control doctor` 查看两端的 NAT 类型。 | The README doesn't list this combination. Run `remote-control doctor` to see each side's NAT type. |
| Lab: relay case | 两端都是严格的对称 NAT，打洞会失败，需要自建中转。 | Both ends are on strict symmetric NAT. Hole-punching fails here, so you need a private relay. |
| Selection title | 选路 | Path selection |
| Selection | 每条线路按延迟和丢包打分，1% 丢包按延迟增加 10% 计算，直连始终优先于中转。会话期间每 500 ms 探测一次所有线路，约 2 秒内踢掉失效的那条并切换，不需要重连。 | Every path is scored on latency and loss, where each 1% of loss counts as 10% more latency, and direct always wins over relay. During a session every path is probed every 500 ms; a dead path is dropped and replaced within about 2 s, with no reconnect. |
| Doctor title | 网络诊断 | Network Diagnostics |
| Doctor | 部署中转之前，先在「设置 → 网络诊断」或命令行 `remote-control doctor` 检查一次。它会测 NAT 类型、IPv6、Windows 防火墙、代理或 TUN 网卡、公共节点 UDP 可达性和自建中转延迟，提供 4 个一键修复，报告可以脱敏复制。 | Before setting up a relay, run Settings → Network Diagnostics or `remote-control doctor`. It checks NAT type, IPv6, Windows Firewall, proxy or TUN adapters, public node reachability over UDP and private relay latency, offers 4 one-click fixes, and copies a sanitized report. |

### 5.4 Private relay (section 08)

| | zh | en |
|---|---|---|
| Label | 自建中转 | Private relay |
| H2 | 一个 Docker 镜像，跑在你自己的服务器上 | One Docker image on your own server |
| Lead | rc-relay 只转发你自己设备之间端到端加密的流量。镜像支持 linux/amd64 与 linux/arm64，家里的树莓派也能跑。 | rc-relay forwards only end-to-end encrypted traffic between your own devices. The image runs on linux/amd64 and linux/arm64, including a Raspberry Pi at home. |
| Step 1 | 服务器放行 7843/TCP、7843/UDP 和 7842/UDP。 | Open 7843/TCP, 7843/UDP and 7842/UDP on the server. |
| Step 2 | 用下面的 docker-compose 启动。默认自动探测公网 IP 并生成自签证书，地址和证书指纹都编码在中转码里。 | Start it with the compose file below. It detects the public IP and creates a self-signed certificate; the address and the certificate fingerprint go into the relay code. |
| Step 3 | 从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui` 复制中转码，粘贴到每台电脑的「设置 → 自建中转」。 | Copy the relay code from `docker logs rc-relay` or `docker exec -it rc-relay ui`, and paste it into Settings → Private Relays on each PC. |
| Failover title | 多个中转，自动切换 | Several relays, automatic failover |
| Failover | 配置多个中转时，电脑同时连着全部中转，连接码里带上所有地址；没有会话时中转不占带宽。首选中转断开或丢包达到 20%，约 2.5~3 秒切到备用，恢复稳定 30 秒后切回。 | With several relays configured, each PC stays connected to all of them and puts every address in its connection code; relays use no bandwidth while no session is active. If the primary relay drops or loses 20% of packets, traffic moves to a backup in about 2.5–3 s and returns after 30 s of stable service. |
| UDP note | UDP 快速通道转发 QUIC；2.5 秒收不到 UDP 回包就改走 TCP。 | A UDP fast path carries QUIC; after 2.5 s without UDP replies, traffic switches to TCP. |
| TUI title | 终端管理界面 | Terminal admin UI |
| TUI | `docker exec -it rc-relay ui` 管理中转码分组和在线设备。移除设备或踢出访客 1 秒内生效。 | `docker exec -it rc-relay ui` manages relay-code groups and online devices. Removing a device or kicking a guest takes effect within 1 s. |
| Rig label | 拖动滑块给 relay-a 加丢包 | Drag the slider to add loss on relay-a |
| Speed toggle | ×10 快进（仅演示） | ×10 speed (demo only) |

---

## 6. Risks and how to keep it fast

### 6.1 Performance

| Risk | Mitigation |
|---|---|
| LCP held by WebGL or fonts | The hero is SSR HTML/CSS in its first pose; no image or canvas is the LCP element. Preload only the Mona Sans latin file (98 KB, or subset with `pyftsubset` to about 60 KB). zh LCP text uses system fonts. `font-display: swap` with `size-adjust` fallback metrics to avoid CLS. |
| JS over 350 KB gzip | Budget: GSAP + ScrollTrigger ~45, Lenis ~5 (desktop only), three math + CSS3D ~25, WebGLRenderer chunk ~115 (lazy, tier ≥ 1), core libs ~8, scenes ~47 (S1 7, S3 9, S4 8, S5 5, TUI 4, dissector + blake3 6, rest 8). About 245 KB if everything loads, about 85 KB before the first scroll. CI fails the build over 350 KB (gzip-size check on `dist/_astro/*.js`). |
| Many WebGL contexts, iOS limits | One shared context with scissor views (stage.ts). Scenes that don't need WebGL (S1, S3, S4, S5) use Canvas 2D, SVG or DOM. |
| Pinned scroll on mobile | Pins only on ≥ 1024 px and pointer: fine. Mobile uses normal flow with in-view triggers. No Lenis on touch or reduced motion. |
| CSS 3D text blur and layer memory | Panels sit at integer-ish transforms at rest; `will-change` is set only during motion and removed after. On iOS the hero is flat. At most 6 promoted layers at a time. |
| Low-end GPUs | `quality.ts` tiers. A 30-frame probe over 20 ms average drops to tier 0 at runtime. |
| Battery and data | `saveData` and `prefers-reduced-data` skip WebGL and autoplay. Every loop stops off-screen (IntersectionObserver) and on `visibilitychange`. |

### 6.2 Truth and content

| Risk | Mitigation |
|---|---|
| Replicas look like screenshots | Every HTML recreation and every illustrative number (9 ms badge, 2.3 MB copy, fleet tiles) carries a small `界面示意 / Illustration` label. Real screenshots are used where they exist (lobby zh/en, Android hub, relay TUI). |
| No iOS screenshots upstream | The iPad uses a labelled replica until real captures exist. Recommended: capture ios-v0.4.2 hub and full-screen views on a real iPad and iPhone and add them to `public/images/`. |
| The upstream demo shows a virtual display step | It's the upstream file, copied verbatim. The site links to it only as 网页交互预览 and never mentions virtual display (rule 5.14). Flag this to upstream if they want the demo aligned with v0.5.6. |
| New source facts not yet in facts.md | Add these rows before building (section 6.3) so the "claims trace to facts.md" rule holds. |
| Port wording | Only `7843/TCP, 7843/UDP, 7842/UDP` site-wide (R7). A lint test greps built HTML for `7842/UDP` without `7843/UDP` nearby. |
| Release drift | Version, size, date and SHA-256 are rendered at build from the GitHub API and `latest.json`, with fallback constants, and refreshed at runtime. Prose never hard-codes a version outside `release.ts`. A nightly Pages rebuild keeps the HTML fresh. |
| Unreleased features on `main` | Copy is reviewed against rule 5.14 (no Android audio, no software encoder fallback, no volume slider, no virtual display). |
| Comparison fairness | README table verbatim with the iOS line marked as added; no extra rows. |
| Security posture | No "paste your code" field (codes carry a live token). The dissector sample is generated from fake values at build. The page contacts nothing except GitHub API and optional star refresh. No analytics by default. |

### 6.3 Facts to add to `research/facts.md` first

| Proposed row | Content | Source |
|---|---|---|
| D8a | FEC share = 10% + 3 × loss% + burst allowance, clamped 10–50%; 5% loss gives 25% | `v0.5.6:crates/rc-stream/src/rate.rs` `fec_pct`, `RateConfig` defaults |
| D8b | At least 2 parity shards per frame (`MIN_PARITY = 2`); shards fit 1400-byte datagrams (`MAX_DATAGRAM`) | `rate.rs`; `v0.5.6:apps/remote-control/src/video_tx.rs` |
| D8c | Burst loss raises FEC instead of cutting bitrate (dev test: 5% loss in runs of 8) | `rate.rs` header |
| N7a | `rc1` payload: version 2, 32-byte key, 8-byte token, find (0 none / 1 relay URLs / 2 public relay number), address count, per address 4 or 6 + IP + port big-endian; checksum = first 4 bytes of BLAKE3 over prefix and payload | `v0.5.6:crates/rc-ident/src/conn_code.rs`, `text.rs` |
| A7 | `devices` prints `{name:<16} {status:<12} {id}`; statuses include `online`, `offline`, `unreachable` | `v0.5.6:apps/remote-control/src/cli.rs`, `lobby/backend.rs` |
| A8 | `cp` prints `Copied {n} file(s), {size}` / `已复制 {n} 个文件，共 {size}` | `v0.5.6:apps/remote-control/src/term.rs` |
| A9 | Connection failure text: `Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)`; waiting text: `Waiting for the remote user to click "Allow Control" in the popup...` | `term.rs` |
| A10 | Skill description line (`name: remote-control`, "Run commands on, inspect, fix, and copy files to or from the user's other Windows computers…") | `term.rs` `SKILL` |

### 6.4 Accessibility and QA

- Every demo is keyboard-operable (radio chips, focusable TUI, keyboard Touch Lab fallback) and has
  an `aria-live` result sentence. Decorative canvases are `aria-hidden`.
- Reduced motion, no-JS and no-WebGL each give a complete page; QA shoots all three with
  `scripts/shot.mjs` (`--reduced`, JS disabled, `--mobile`) per section, in zh and en.
- Lighthouse CI on `/` and `/en/` (desktop and mobile): LCP < 2.0 s on fast 4G desktop, CLS < 0.05,
  TBT < 150 ms.
- Contrast: `--faint` is never used for text under 24 px; `--accent` is never used as text on `--card`.
