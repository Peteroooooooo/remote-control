# Concept: SIGNAL PATH (信号路径)

Angle: network-first. Author: concept pitch for the lead. Date: 2026-12-01.
Every product number below carries its `facts.md` row ID (A1, N5, R5 …). Numbers that are not yet in
`facts.md` are marked **[new]** and listed with their upstream source in section 7. They must be added to
`facts.md` before any of them appear in visible copy.

---

## 1. Concept name and rationale

**Signal Path / 信号路径.** The page is drawn as the route a session takes between two Windows PCs:
the hero is a live network in which packets take the lowest-latency path, and the page scrolls like a
traceroute, one hop per section, from the host (`laptop`) to your screen (`main-pc`).

Rationale (3 sentences): Apart from the AI agent CLI, Remote Control differs from RustDesk and ToDesk
mainly in how it connects (direct first, public nodes only exchange addresses, dead paths replaced in
about 2 s; N3, N4, N5, R5), and the clearest proof is to let visitors break a path and watch the session
recover. The visualisations run a TypeScript port of the product's own path selector (`select.rs
choose()` with the same constants), so every switch time on screen comes out of that code instead of
being typed into the copy. The look stays inside the app's tokens and icon colours (dark chrome, sky blue
for the chosen path, the app's green, amber and red for state), so the site reads as the lobby window
opened up to show the network behind it.

---

## 2. Art direction

### 2.1 Palette

Base tokens are taken verbatim from the upstream demo `:root` (`research/assets/index.html`, which
mirrors the app) and from `icon.svg`. Only `--cta*` and the `--path-*` aliases are new, and both are
built from those colours.

| Token | Value | Origin | Use on the site |
|---|---|---|---|
| `--bg` | `#0f1013` | demo `body` | page background |
| `--chrome` | `#1b1c20` | demo | nav, footer, code blocks |
| `--layer` | `#222428` | demo | section bands, sim panels |
| `--card` | `#2a2c31` | demo | cards (same as lobby device rows) |
| `--raised` | `#2d2f34` | demo | hover state of cards |
| `--border` | `#313338` | demo | 1 px borders |
| `--text` | `#e6e7ea` | demo | body text (15.4:1 on `--bg`) |
| `--dim` | `#8f939b` | demo | secondary text (6.2:1) |
| `--faint` | `#6b6f77` | demo | decoration and ≥24 px labels only (3.8:1) |
| `--accent` | `#3b7fe0` | demo | focus ring, active tab underline (4.8:1) |
| `--link` | `#8db6f0` | demo | links |
| `--sky` | `#7DB8FF` | icon rear screen | **the chosen path**, packet halos, highlights (9.2:1) |
| `--icon-hi` / `--icon-lo` | `#2563C9` / `#153B80` | icon gradient | primary CTA fill (white label 5.7:1 at the light end) |
| `--navy` | `#0B1A36` | icon screen | sim canvas background, terminal well |
| `--green` | `#3fb950` | demo | online dots, "Direct" badge, rebuilt FEC frame |
| `--amber` / `--amber-text` | `#d29922` / `#e3b34a` | demo | path degrading, loss above threshold, prerelease badge |
| `--red` / `--danger` | `#e5534b` / `#ff8a83` | demo | dead path, failed checksum, dropped shard |
| `--violet` | `#b6a8ff` | demo (trusted-device tint) | **Trusted Devices tier only** |

Path-state aliases, so colour means one thing everywhere:
`--path-chosen: var(--sky)`, `--path-candidate: rgb(230 231 234 / .18)`, `--path-signal: var(--dim)` drawn
dashed (public assist, addresses only, never media), `--path-failing: var(--amber)`,
`--path-dead: var(--red)`. Violet is kept for the Trusted tier, as in the lobby, and is never used for a
network path.

CTA: `background: linear-gradient(135deg, #2563C9, #153B80)`. White label, 1 px inner top highlight
`rgb(255 255 255 / .18)`. Hover lifts the light end to `#3471c9` (still ≥4.8:1).

### 2.2 Typography

- **Latin display + UI:** `@fontsource-variable/mona-sans`, Latin subset, `wght` file only (41.8 KB
  woff2). It is a technical grotesque with good tabular figures. Headings use `wght 640` and
  `letter-spacing -0.025em`. Rejected: Inter (generic), Space Grotesk (overused), Geist (reads as a
  Vercel template). The `wdth` file is 105 KB, so it is skipped.
- **Mono:** `@fontsource-variable/jetbrains-mono`, Latin, `wght` (43 KB). It is close to the Cascadia
  Mono/Consolas the app and relay TUI use. Settings: `font-variant-ligatures: none` (so `->`, `!=` and `--`
  in commands stay literal), `wght 450`, and `font-size: .92em` relative to the surrounding text.
- **CJK (system, never downloaded):**
  `"Mona Sans Variable", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei UI", "Microsoft YaHei", "Noto Sans SC", "Source Han Sans SC", sans-serif`.
  Mona Sans comes first so that Latin words inside Chinese sentences use it. CJK headings use
  `font-weight: 600` (PingFang has 600; YaHei rounds to bold). zh body `line-height: 1.75`,
  en `1.6`. Measure: zh `max-width: 36em`, en `max-width: 66ch`.
- **Type scale (fluid, 360–1440 px):**

| Token | Size | Use |
|---|---|---|
| `--step--1` | `0.8125rem` | mono labels, hop headers, table meta |
| `--step-0` | `1rem` | body |
| `--step-1` | `1.125rem` | lead paragraphs |
| `--step-2` | `clamp(1.25rem, 1.1rem + .6vw, 1.5rem)` | h3, card titles |
| `--step-3` | `clamp(1.75rem, 1.4rem + 1.6vw, 2.5rem)` | h2 |
| `--step-4` | `clamp(2.5rem, 1.6rem + 4vw, 4.5rem)` | spec-rail numbers |
| `--step-5` | en `clamp(2.75rem, 1.5rem + 5.6vw, 6rem)` / zh `clamp(2.25rem, 1.3rem + 4.4vw, 4.75rem)` | hero h1 (CJK one notch smaller because the glyphs fill the em box) |

All numbers use `font-variant-numeric: tabular-nums`, so live counters in the sims do not jitter.

### 2.3 Texture and lighting

- **Address grid:** the page background has a 1 px dot every 24 px at `rgb(255 255 255 / .035)`, as one
  CSS `radial-gradient` and no image. It reads as address space, and the sims sit on the same grid.
- **Key light:** one cool radial glow from the top left (`--sky` at 6%), the same direction as the icon's
  gradient (light top left, dark bottom right). There are no other light sources.
- **Grain:** a 128×128 noise PNG (about 4 KB) at 2% with `mix-blend-mode: overlay`, used on static layers
  only and never over text or canvases.
- **Glow:** packets and the chosen path are the only emissive things on the page, drawn as additive
  sprites with a white core and a sky halo. There are no bloom passes or lens flares.
- **Surfaces:** cards copy the lobby's device rows (`--card`, 1 px `rgb(255 255 255 / .05)` border,
  10 px radius as in the demo, and a 1 px top highlight). No glassmorphism, except the sticky nav, which
  uses `backdrop-filter: blur(12px)` over 80% `--bg`.
- **Composition motif:** the icon's two offset screens. The frames of section media (screenshots, sim
  panels) sit with a second frame behind them, offset 12 px up and right in `--sky` at 12%, the way the
  icon's rear screen sits behind the front one.

### 2.4 Iconography

Custom SVG line icons on a 24 px grid: 1.5 px stroke, round caps and joins, 2 px corner radius,
`currentColor`. An icon can carry one optional `--sky` "signal dot" (3 px) to mark the active part. No
emoji and no icon font; icons are inlined as Astro components (`src/components/icons/*.astro`).

Set: `pc`, `laptop`, `phone`, `tablet`, `router-nat`, `relay`, `public-node`, `firewall`, `ipv6`, `lan`,
`tunnel` (virtual LAN), `terminal`, `agent`, `clipboard`, `monitors`, `lock`, `audio`, `shards` (FEC),
`key`, `code-rc1`, `docker`, `download`, `github`, `mirror`, `check`, `warn`, `pen`, `gesture`.
The topology nodes in the sims use the same drawings at 48 px with a 2 px stroke.

### 2.5 Motion principles

- **Protocol time is real time.** Every protocol event plays at its real duration: 500 ms probes (N5),
  1.5 s stale detection [new], about 2 s dead-path drop (N5), 2.5 s UDP fast-path timeout (R6), about
  2.5–3 s primary-relay failover (R5). The only exception is a time multiplier the visitor turns on, shown
  as a visible `×10` badge.
- **Packet flight is slowed down, and says so.** One-way delays of a few ms are invisible, so packet
  flight is slowed 100× and labelled 「模拟视图 · 包速放慢 100×」 / "Simulated · packets slowed 100×".
  Relative speed is kept, so a relay path is visibly slower than a direct one. Packets move linearly,
  because propagation does not ease.
- **Nothing moves without a cause.** Every animated element is a packet, a probe, or a state change caused
  by one. There are no decorative floating blobs or parallax.
- **Easings:** the app's own. `--ease: cubic-bezier(.2,.8,.2,1)` for UI state and `--spring:
  cubic-bezier(.22,1.2,.36,1)` for toggles, chips and the CTA swap. For scroll-scrubbed diagram moves,
  `power2.inOut` with `scrub: 0.6`.
- **Durations:** 120 ms for hover and press, 180 ms for toggles, 240 ms for chip and state colour
  changes, 400 ms for canvas fade-in, 600 ms for section reveals (opacity plus 16 px rise, 60 ms stagger,
  once only), 900 ms for diagram scene changes. A dead path flickers three times in 450 ms and then fades
  over 600 ms.
- **The 2 Hz heartbeat.** Faint probe rings pulse along every open path every 500 ms. This is the
  protocol's real probe interval (N5) and the page's only ambient motion.
- **Reduced motion:** no continuous animation anywhere. Sims become steppers with buttons, diagrams show
  their final states, and Lenis and ScrollTrigger pinning are disabled. State text still updates.

---

## 3. Information architecture

Thirteen blocks. The order follows a session's life: meet (code) → find a path → survive failures → what
the path carries (pixels, commands, phones) → roll out → compare → download.

**Shared chrome (lead-owned):**
- **Nav** (56 px, sticky, blurred): the icon at 24 px with "Remote Control", links (连接 / 网络 / 中转 /
  功能 / 下载 / FAQ), a zh/EN switch, a GitHub link with the star count fetched at build time (hidden
  when the fetch fails, never hardcoded), and an OS-aware download button (short label, same logic as
  the hero).
- **Traceroute rail** (desktop ≥1280 px): a fixed 1 px vertical line at the left edge with 12 hop dots.
  Scroll progress is a sky packet sliding along it, and the active hop lights up. Hover or focus shows the
  hop label. Each section header is printed like a traceroute line in mono, for example
  `06  rc/desktop/3   远程桌面`. Below 1280 px the rail becomes a 2 px sky progress bar under the nav.
  Hop numbers are generated from section order, so reordering costs nothing.

### 01 `hero` · hop label `laptop`

- **Purpose:** say what it is, start the download, and show the connection working within 3 s.
- **Content:** eyebrow 「Windows 远程桌面 · 远程终端 · AI Agent」; h1; sub-line built from P1, N2, N1,
  N5; primary CTA (OS-aware, below); secondary 「在线试一试」 → `/demo/?lang=` (labelled 网页交互预览,
  rule 5.20); meta row 「免账号 · AGPL-3.0 开源 · 主控端：Windows / Android 10+ / iOS 16+（预发布）」
  (X1, X8, M3, I13). The live sim is signature piece S1.
- **OS-aware CTA:** the server HTML renders the Windows variant. An inline script of about 0.6 KB swaps the
  label before first paint, inside a reserved fixed-size box, so there is no layout shift. Detection order:
  `navigator.userAgentData.platform`, then UA; an iPad reporting `Macintosh` with `maxTouchPoints > 1`
  counts as iOS.
  - Windows → 「下载 Windows 版」 · `v0.5.6 · 20.8 MB · 单 exe，免安装`, with a CNB mirror link beside
    it (§4 URLs).
  - Android → 「下载 Android 版」 · `v0.5.6 · 5.4 MB · Android 10+，arm64` (M3).
  - iOS / iPadOS → 「下载 iOS 版（预发布）」 · `ios-v0.4.2 · 5.6 MB · 未签名，需自签侧载`, plus a link
    to the install steps in `#download`. The IPA URL is pinned to the tag, because `latest` skips
    prereleases.
  - macOS / Linux / other → a note 「电脑端目前只有 Windows 10/11 版本，Linux 可以运行自建中转。」 with
    the buttons 「下载 Windows 版」 and 「部署中转」 (→ `#relay`). This follows rule 5.1.
  - A small 「其它平台」 link always goes to `#download`.
- **Desktop layout:** 12-column grid. Copy sits in columns 1–6 at the top left. The canvas is full-bleed
  behind it, with the topology weighted to the right two thirds: host `Laptop` on the right, your
  `Main PC` in the middle, two NAT routers, a public node and `relay-a`/`relay-b` floating above. A DOM
  replica of the lobby device row from `lobby-devices.png` (「Laptop · 在线 · 9 ms · 直连 · 控制」) is
  pinned above the host node and updates with the sim. Height is `min(100svh, 900px)`.
- **Mobile layout:** copy first, then the canvas at `100vw × 112vw`, rotated to a vertical topology (host
  on top, viewer at the bottom, relays to the right), then the CTA again as a full-width sticky bar after
  the hero leaves view.
- **Interaction:** click or tap any path to cut it; the sim reroutes with real timing, and a direct path
  "re-punches" after the 5 s hole-punch retry [new]. The HUD chip uses the app's strings:
  `直连 · 3 ms` / `经自建中转 · 28 ms`, with a 「示意」 tag on illustrative values. Hint: 「点一条线路，
  把它切断」.

### 02 `specs` · hop label `v0.5.6`

- **Purpose:** five checkable numbers. Each links to the section that explains it.
- **Content:** `144 fps` 帧率上限 (D2, footnote: 画面菜单最高档) · `1–5 ms` 同一局域网直连 (N2) ·
  `约 20 MB` 单 exe，免安装 (P1) · `500 ms` 会话中探测全部路径的间隔 (N5) · `免账号` 本地密钥 + 连接码
  (X1).
- **Desktop:** 5 columns divided by 1 px `--border` rules. The number is set in `--step-4` Mona Sans,
  with the label below it and a 13 px mono footnote, both in `--dim` (`--faint` fails contrast at that
  size).
- **Mobile:** a 2-column grid with the fifth item spanning both columns.
- **Animation:** numbers count up once (600 ms, `--ease`) when 50% visible. The `500 ms` cell carries a
  tiny probe dot that pulses at the real 2 Hz. Reduced motion shows final values.

### 03 `connect` · hop label `rc1… · rc/meet/1`

- **Purpose:** how two PCs meet, and who may connect.
- **Content:**
  - Three steps (D17): ① On a LAN, click 「控制」 under 临时设备 and the other side accepts. ② Across
    networks, 「复制本机连接码」 and paste it on the other PC (or `Ctrl+V`); the code is single-use and
    valid for 1 hour. ③ 「记住」 makes a 信任设备; 「···」 → 设为「我的设备」 lets you connect
    prompt-free by double-click.
  - Tier table (X5): Temporary (approve each time) / Trusted (remembered, prompt once for AI) /
    My Devices (prompt-free; lock-screen control and prompt-free AI only here). Tier colours follow the
    app: grey, violet, blue.
  - Consent popup facts (D18): Enter does nothing, and Esc, close or the 30 s countdown refuse.
  - Signature piece S4 (code anatomy), with a mini anatomy of `rcr1…` (N8: up to 4 URLs plus a 16 B group
    key).
- **Desktop:** steps as three cards in a row, each with a cropped lobby screenshot detail (from
  `lobby-devices.png`). Below them, S4 at full width.
- **Mobile:** cards stack, and S4 wraps (see S4).
- **Animation:** cards reveal with a stagger. In the step ② card, the copied code "flies" as a single sky
  packet into the paste field (one 600 ms linear move).

### 04 `paths` · hop label `select.rs`

- **Purpose:** the network story. Which networks connect directly, which need a relay, and why.
- **Content:** the seven rows of the connectivity matrix (3.1), verbatim and in order, as scrollytelling
  (signature piece S2). The section ends with a selection-rules strip and a network-doctor card:
  - Rules (N4, N5): paths are scored by RTT with loss counted in (each 1% loss counts as +10% RTT, over a
    4 s window); direct wins when about as good; public relays never carry data while anything else is
    open (`select.rs` module docs [new]).
  - Doctor (G1–G4): `remote-control doctor` or 设置 → 网络诊断. Checks NAT type, IPv6/NAT66, firewall,
    proxy/TUN, public-assist UDP, LAN discovery and relay latency plus failure reason; 4 one-click fixes;
    sanitized report. With public assist off it never contacts public relays. Mobile has a network check
    too (G5).
- **Desktop:** pinned two-column layout. A sticky SVG diagram sits on the left (7/12) and seven step cards
  scroll on the right (5/12). After the pin releases, the rules and doctor sit side by side.
- **Mobile:** no pin. Seven cards, each with its own small diagram that plays once when 60% visible, and a
  「重放」 button.
- **Doctor card animation:** a list of checks resolves top to bottom (120 ms apart, check or warn
  icons), using the check titles from G3, followed by the four fix buttons as static chips.

### 05 `relay` · hop label `7843/tcp · 7843/udp · 7842/udp`

- **Purpose:** for restricted networks, show deployment in four steps and failover live.
- **Content:**
  - R1, R2, R8 and the compose snippet (3.5), with a copy button. Ports per 6.1:
    「放行 7843/TCP、7843/UDP 和 7842/UDP」. The fast path is described as "UDP 快速通道，被屏蔽时自动回退
    TCP", without pinning it to a port number.
  - Steps (3.5): open ports → copy the relay code from `docker logs rc-relay` or the TUI → paste it into
    设置 → 自建中转 → `docker exec -it rc-relay ui`.
  - TUI (R9): `relay-tui.png` in a terminal frame, with key chips `n` `c` `r` `d` `u` and "1 s" kick
    latency. `rc-relay ui --demo` is mentioned for previewing.
  - Members and guests (R3), and the 10 min temporary relaying after a code is consumed (R10).
  - Failover (R4, R5, R6): all relays stay connected and are advertised, idle relays use no bandwidth, the
    primary fails over within about 2.5–3 s at ≥20% loss or when it breaks and returns after 30 s stable,
    and UDP is declared dead after 2.5 s and traffic moves to TCP. This is signature piece S3.
  - Home relay (R11): Raspberry Pi, SBC or mini server; IPv4 versus IPv6-only reach. Source build with
    systemd (R12) is a one-line footnote.
- **Desktop:** the left column holds the compose block and the numbered steps; the right column holds the
  TUI screenshot. Below them, the full-width S3 lab. Below that, a strip with the home-relay note.
- **Mobile:** steps, compose block (horizontal scroll inside the code block only), screenshot, then the
  lab.
- **Animation:** the port chips light up in sequence when the compose block enters view (one sky pulse
  each, 180 ms apart). There is no other decoration, because S3 carries the section.

### 06 `desktop` · hop label `rc/desktop/3`

- **Purpose:** picture, input and audio quality, with mechanisms.
- **Content:**
  - D1 headline. Picture menu (D2), rebuilt as real segmented controls with exactly the app's options:
    resolution `自动 / 原生 / 1440p / 1080p / 720p`, fps `自动 / 30 / 60 / 120 / 144`, bitrate cap
    `自动 / 5 / 10 / 20 / 40 / 80 Mbps`, plus 「文字清晰（4:4:4）」.
  - **Refresh-rate probe:** the page measures `requestAnimationFrame` intervals (median of 120 frames),
    snaps to the nearest common rate, and prints 「你的屏幕约 120 Hz，自动帧率会用 120 fps（上限 144）」
    (D3). With 「自动」 selected, a cadence strip shows one tick per frame at the chosen rate, drawn at the
    screen's real rate. It is capped at 144 and labelled 「约」.
  - Encode/decode (D4, D6): chips `H.264` `HEVC` · `NVENC` `Quick Sync (oneVPL)` `AMF` · `DXGI`.
    Footnote, rule 5.13: 「v0.5.6 需要被控端显卡支持 H.264/HEVC 硬件编码」.
  - Present path (D7): 「全屏直接上屏（flip-model），开发者在 120 Hz 笔记本上实测 Present 到上屏 11 ms、
    无丢帧；窗口模式 15 ms、丢帧 11%」. The measurement's source is always stated.
  - Signature piece S5: FEC bench (D8) and 4:4:4 loupe (D5).
  - Input and system: Input Age Guard drops input older than about 2 s (D11); BBR with a bitrate floor
    (D10); Wi-Fi media-streaming mode (D9); HDR tone-mapped to SDR (D12, rule 5.11).
  - Clipboard (D14) with Explorer's own progress; multi-monitor numbering (D15) as a small diagram of
    monitors numbered left to right, top to bottom; shortcuts (D16) as keycaps; lock-screen and
    `Ctrl+Alt+Del` with the background-service caveat (S2, rule 5.15).
  - Audio card (U1–U5): `Opus 48 kHz · 20 ms · 128/256 kbps` · `24-bit PCM · 最高 192 kHz` · RED. Caveat
    U6: 「声音只在 Windows 主控端播放」.
- **Desktop:** a bento grid of 12 columns, with the picture menu plus cadence strip (span 7) beside the
  screenshot `lobby-devices.png` in an offset double frame (span 5). Under it, S5 spans 12. Then a 3-up
  card row: input, clipboard and monitors, audio.
- **Mobile:** a single column with the menu controls scrolling horizontally within their row.
- **Animation:** the cadence strip runs only while visible. It is hidden under reduced motion and replaced
  by a static tick ruler.

### 07 `agent` · hop label `rc/term/1`

- **Purpose:** the AI Agent and CLI differentiator, shown as a session.
- **Content:** A1–A6, T1–T3 and the CLI table (3.3). The terminal replay uses the real help examples from
  `term.rs` [new]: `devices`, `exec laptop --cwd D:\proj "git status"`, `cp .\report.pdf laptop:Desktop`
  and `cp laptop:D:\logs .\laptop-logs`. The `devices` output uses the real column format
  `{name:<16} {status:<12} {id}` with status `online` / `offline` (`cli.rs`, `term.rs` [new]). Exit codes:
  the remote code is passed through, and 255 means a local or connection error (A4). No error message
  text is invented; the 255 case shows only the exit chip, unless the exact string is copied from source.
- **Stream lanes (beside the terminal):** a mini path diagram from `laptop` to `this PC` with three lanes
  for the real terminal message types `OUTPUT 20`, `STDERR 21`, `EXIT 22` [new]. As the replay prints,
  matching tokens fly back on the lanes: stdout in `--text`, stderr in `--amber`, and exit as a chip. This
  shows A4 ("stdout and stderr stream separately") and A5 (own connection, no desktop stream).
- **Install card:** 设置 → AI 集成 → 配置 AI Skills → 安装, the two skill paths, the permission tiers (A3),
  and the PATH note (A6). Rule 5.6: Claude Code and Codex only, Windows targets only.
- **Desktop:** a terminal (span 8, `--navy` well, JetBrains Mono 14 px) and the lanes (span 4). Below
  them, the command table as a two-column definition list.
- **Mobile:** the terminal is full width with the lanes collapsed into a horizontal three-chip strip
  above it (`stdout · stderr · exit`), which flashes as the tokens arrive.
- **Interaction:** replay starts when 50% visible, typing at 35–55 ms per character with output in
  chunks. Controls: pause, restart, and 「复制命令」 per line. Under reduced motion the full transcript is
  shown statically.

### 08 `mobile` · hop label `rc-android · rc-ios`

- **Purpose:** phones and tablets as controllers, stated honestly.
- **Content:**
  - Android (M1–M12): PC Hub (M5) using `android-hub.jpg` in a landscape device frame; trackpad and
    direct-touch modes; 0.35 s long-press right click; two-finger scroll even when zoomed; pan and scroll
    wheels; F1–F12 full keyboard with sticky modifiers; stylus with eraser; 3 min background keep-alive.
    Requirements: Android 10+ arm64, controller only (M2, M3), app UI Chinese only (M12).
  - iOS / iPadOS, with an amber 「预发布」 badge (I1–I14): same Rust engine; Hub with window cards and dock;
    Magic Keyboard trackpad and mouse; Apple Pencil with pressure and tilt; Liquid Glass on iOS 26+;
    VoiceOver; iOS 16.0+; unsigned IPA, sideloaded, 7-day free signature (§4). There is no iOS screenshot
    upstream, so none is faked: the iOS card is text plus a line drawing of an iPad outline with a Pencil
    stroke.
  - Cross-cutting caveats: no audio on either phone app (U6, rule 5.4), no terminal or AI (rule 5.5).
- **Gesture pad (secondary interaction):** a 16:10 rounded "screen" responds to real touch on phones and
  to mouse on desktop. One tap gives a white ripple (left click); holding 0.35 s gives a yellow ripple
  (right click, timing from 3.7); a two-finger tap gives a yellow ripple at the midpoint; a two-finger
  slide or mouse wheel scrolls a fake page; pinch or Ctrl+wheel zooms and shows the `1.0×` chip. A toggle
  switches 触控板 / 直触 and the pad behaves per the two tables in 3.7. Ripple colours and gesture names
  come straight from 3.7.
- **Pencil strip:** on the iOS card, a 60 px strip where `PointerEvent.pressure` and `tiltX/tiltY` drive
  stroke width and angle if the visitor has a pen. Otherwise a pre-drawn stroke is shown. The caption
  states the fact (I8) and that the strip is an illustration.
- **Desktop:** two columns, Android (span 7, screenshot plus gesture pad) and iOS (span 5).
- **Mobile:** stacked. The gesture pad is full width, and `touch-action: none` applies only inside the pad.

### 09 `fleet` · hop label `set · install-service`

- **Purpose:** rolling out to many PCs, and unattended access.
- **Content:** B1–B4, the `set` table (3.4, 9 keys), `deploy.bat` (3.6) with the `%~dp0` explanation,
  background service (S1–S5), keep awake on AC (S4).
- **`.bat` builder (secondary interaction):** a form with one native control per `set` key (relay code
  text box, on/off switches, language select, name field) and a checkbox 「安装后台服务」. Output is a live
  `.bat` with exactly the 3.6 syntax and a 「复制」 / 「下载 deploy.bat」 button (a client-side Blob, no
  server). The note under it is B3 verbatim: only listed keys change, a running app applies them at once,
  and any wrong value changes nothing and returns a non-zero exit code. When 只被控 is on, a line explains
  B4. Fields are validated client-side to the documented value sets only.
- **Desktop:** form (span 5) and output code block (span 7). Below them, background-service cards (lock
  screen / UAC, boot, keep awake).
- **Mobile:** form, then output.

### 10 `compare` · hop label `README`

- **Purpose:** the README's comparison, unchanged.
- **Content:** table 3.2 verbatim (zh/en), with the platform cell extended by 「iOS / iPadOS 16+ 主控（预发布）」
  and a caption 「表格改编自项目 README」 (note under 3.2, rule 5.19). In English the vendor is "Sunlogin".
- **Desktop:** a real `<table>` with a sticky header row. The Remote Control column has a 2 px `--sky` top
  border and a `--card` fill; the competitor columns use `--layer`.
- **Mobile:** one card per attribute (5 cards), each listing the three tools in order, with Remote Control
  first and highlighted. There is no horizontal table scroll.
- **Animation:** none beyond the section reveal.

### 11 `download` · hop label `releases`

- **Purpose:** every platform, every mirror, and verification.
- **Content (all from §4):**
  - **Windows** card: `remote-control.exe` · v0.5.6 · 20.8 MB · Windows 10/11 · portable. Buttons:
    GitHub (latest URL) and 「国内镜像 CNB」 (direct file URL). Full SHA-256 rendered at build time from
    `latest.json`, with a copy button and the verify line
    `Get-FileHash .\remote-control.exe -Algorithm SHA256`.
  - **Android** card: `remote-control.apk` · v0.5.6 · 5.4 MB · Android 10+ arm64. GitHub plus CNB, and the
    SHA-256 from `latest.json`. Not `android-v0.3.10`.
  - **iOS / iPadOS** card with an amber badge 「预发布」: `remote-control.ipa` · ios-v0.4.2 · 5.6 MB · iOS 16+.
    GitHub only (no CNB IPA is documented). Install steps: Sideloadly or AltStore with a free Apple ID →
    USB install → signature lasts 7 days → enable Developer Mode and trust the certificate. No App Store
    badge (rule 5.3).
  - **Relay** card: `ghcr.io/peteroooooooo/rc-relay:latest`, linux/amd64 and arm64, the port line from
    6.1, and a link to `#relay`.
  - **Updates** strip (P1–P4): manual check, Ed25519-signed `latest.json`, SHA-256 verified, HTTPS only,
    GitHub and CNB queried in parallel with the first valid answer used, `remote-control update --check`.
  - Links: all releases, CNB releases page, source (AGPL-3.0).
- **Desktop:** the Windows card spans 5 of 12 columns; Android, iOS and Relay stack as compact cards in
  the other 7. The card matching the visitor's OS gets the `--sky` ring and moves to the first slot.
- **Mobile:** stacked, with the visitor's OS first.
- **Data:** `src/lib/release.ts` at build time with fallback constants, refreshed at runtime by
  `release-client.ts` (already present). Sizes are computed from bytes in decimal MB, one decimal.

### 12 `faq` · hop label `--help`

- **Purpose:** answer what the site must not overclaim, in plain words.
- **Content (question → answer source):** 支持 macOS / Linux 吗 → 5.1 · 手机能被控制吗 → M2, I1 ·
  iOS 版在 App Store 吗 → 5.3, §4 · 手机上有声音吗 → U6 · 公共节点能看到我的画面吗 → N3, X3 ·
  什么时候需要自建中转 → 3.1 rows 6–7 · 中转要开哪些端口 → R7 · 没有独显的虚拟机能用吗 → 5.13 ·
  怎么更新 → P1–P4 · 能用来打游戏吗 → 5.11 · 命令行里为什么找不到 remote-control → A6 ·
  用什么许可证 → X8.
- **Layout:** native `<details>/<summary>` in two columns on desktop and one on mobile.
  `interpolate-size: allow-keywords` animates height where supported. FAQPage JSON-LD is emitted per
  language.

### 13 `footer` · hop label `main-pc`

- **Purpose:** destination, links and licence.
- **Content:** icon, the one-liner (§1), and links to GitHub, Releases, the CNB mirror, the online demo,
  the Android guide, the home relay guide, relay docs, the community (LINUX DO), and the AGPL-3.0 licence.
  Also a build stamp: 「版本数据来自 GitHub API · 构建于 2026-12-01」.
- **Visual:** the traceroute rail ends here. The rail packet lands on a `main-pc` node, and the footer
  prints one mono line, `12 hops · 已送达` / `12 hops · delivered`. No other animation.

---

## 4. Signature interactive pieces

All pieces share one engine and one topology file, both lead-owned:

- `src/lib/pathsim/constants.ts`: every constant with a comment citing `tag:file` (section 7).
- `src/lib/pathsim/select.ts`: a 1:1 port of `choose()` and `clearly_better()` from
  `crates/rc-proto/src/select.rs` (v0.5.6).
- `src/lib/pathsim/engine.ts`: a deterministic fixed-step simulator (10 ms ticks, seeded PRNG). Each path
  has base RTT, jitter and loss. The engine pings every path every 500 ms, keeps a 4 s loss window
  (20-sample minimum), marks a path stale after 1.5 s without packets, closes dead paths after 2 s,
  reselects every 1 s, applies the primary-relay rules (loss ≥0.2 means unhealthy, back after 30 s),
  retries hole punching every 5 s, and models the relay UDP fast path (READY every 1 s, dead after 2.5 s,
  TCP fallback, re-probe from 100 ms doubling to 5 s). It emits events (`switch`, `stale`, `dead`,
  `udp-dead`, `primary-back`) that drive every visual.
- `src/lib/pathsim/topology.ts`: node and path geometry plus a `project()` function, shared by WebGL, the
  SVG poster and S2/S3.
- **Tests:** `node --test` ports the six Rust tests in `select.rs` (`the_better_path_wins_whatever_its_kind`,
  `about_as_good_goes_direct_and_otherwise_stays`, `a_public_relay_only_while_nothing_else_is_open`,
  `without_a_primary_the_best_relay_wins`, `a_dead_path_loses_to_a_live_one`,
  `the_primary_relay_carries_the_data_while_it_works`). A scenario test asserts that pulling the primary
  relay switches within 1.5–3.0 s, and that 30% loss on it switches within 2.5–3.0 s. That is the README's
  "约 2.5~3 秒" (R5), reproduced from the constants rather than typed in.

### S1. Signal Path (hero topology, WebGL)

- **What the visitor sees:** two PCs in a 2.5D isometric network. Video shards flow host → viewer along
  the chosen path (sky); sparse input dots flow back. Faint probe rings pulse on every open path at 2 Hz.
  The public node is linked by dashed grey signalling lines that carry only small address tokens, never
  media (N3). Clicking a path cuts it: the path turns amber, then red after 1.5 s; the selector moves the
  stream to the next best path; the lobby-row card above the host changes from 「直连」 to 「经自建中转」.
  After the 5 s hole-punch retry the direct path returns and takes the stream back. Toggles under the
  canvas: 「屏蔽 UDP」 and 「两端对称 NAT」.
- **Implementation:**
  - three.js `WebGLRenderer({ antialias: false, alpha: true })` with an orthographic isometric camera
    (x −35.26°, y 45°). The camera is static, so labels are positioned once per resize.
  - **Ground:** one plane `ShaderMaterial` that draws the 24 px dot grid in world space with distance
    fade, matching the CSS background so the canvas edge is invisible.
  - **Nodes:** rounded-rect `ExtrudeGeometry` shapes in the icon's proportions (rear screen `#7DB8FF`,
    body gradient `#2563C9 → #153B80`, screen `#0B1A36`). Unlit `MeshBasicMaterial` with vertex-colour
    gradients, so no lights are needed. Labels are DOM elements (crisp, translatable, accessible).
  - **Paths:** Catmull-Rom curves sampled to 128 points and packed into one `RGBA32F` `DataTexture`
    (128 × N). Lines are instanced screen-space ribbons, one instance per segment, in a single draw call.
    The per-path state (chosen / candidate / failing / dead / signal) is a uniform array.
  - **Packets:** one `InstancedBufferGeometry` quad with a ring buffer of 600 instances. Attributes are
    `pathIndex`, `birth`, `flight`, `kind`, `lostAt`. The vertex shader samples the path texture at
    `(uTime − birth) / flight`, so movement costs nothing on the CPU; the CPU only writes new spawns via
    `addUpdateRange`. The fragment shader draws an SDF rounded square (video shard), a dot (input) or a
    ring (probe). Additive blending, plus a second halo draw of the same buffer at 3× size and 12% alpha,
    stands in for bloom.
  - **Flight time:** `oneWayDelay × 100`, from the path's simulated RTT, so slower paths are visibly
    slower.
  - **Picking:** CPU distance-to-polyline over the projected path points on `pointermove`, coalesced to
    rAF. There is no raycaster.
  - **Keyboard and screen readers:** a DOM overlay holds one `<button aria-pressed>` per path (「切断
    直连路径」 …), positioned over each path's midpoint. The canvas is `aria-hidden`. An `aria-live="polite"`
    line narrates state changes, throttled to one message per 2 s.
- **Load strategy:** the h1 is the LCP element. The hero ships a build-time SVG poster rendered by
  `Poster.astro` from `topology.ts` with the same `project()`, so geometry is identical and CLS is 0. The
  `three` chunk is imported only after `requestIdleCallback` (timeout 2 s), and only if: WebGL2 is
  present, `prefers-reduced-motion: no-preference`, `navigator.connection.saveData` is not true, and
  `deviceMemory` is ≥ 4 (or unknown). The canvas fades in over the poster (400 ms) when the first frame is
  ready.
- **Perf budget:** three chunk ≤ 120 KB gz (lazy); S1 code ≤ 14 KB gz; scene init ≤ 30 ms; CPU ≤ 1.5 ms per
  frame (sim plus spawns); 5 draw calls; GPU ≤ 3 ms on Intel UHD 620 at 1440×900, DPR 1.5. The rAF loop
  stops when the hero is off-screen or the tab is hidden; the sim clock pauses too and resumes with a
  clamped dt.
- **Adaptive quality:** a governor reads the median frame time over 60 frames. Above 18 ms it lowers the
  DPR by 0.25 (floor 1) and halves spawns; above 24 ms after that, it freezes to the poster and keeps the
  DOM HUD and buttons running on the sim.
- **Reduced motion:** no WebGL. The SVG poster shows a four-step stepper ① 直连 → ② 切断直连 → ③ 1.5 s
  无回包，改走 relay-a → ④ 打洞重试成功，切回直连. Each step recolours the SVG paths and updates the HUD.
- **Mobile:** a vertical topology variant (from the same file), DPR cap 1.5, at most 240 packets, a 22 px
  hit radius on paths, and `touch-action: pan-y` on the canvas so the page still scrolls. A tap cuts a
  path, with no hover states.

### S2. Path Finder (NAT traversal scrollytelling, SVG + GSAP)

- **What the visitor sees:** one diagram that rebuilds itself through the seven connectivity rows, using
  documentation addresses (192.168.1.20, 203.0.113.7, 198.51.100.23, 2001:db8::7, matching the relay
  TUI screenshot's 203.0.113.7 and 2001:db8::7):
  1. **Same LAN:** one router; discovery ripples every 2 s on `47821/udp` (N6); direct, 1–5 ms (N2).
  2. **Both IPv6:** NAT boxes dissolve and globally routable addresses appear; direct.
  3. **Public IP on one end:** one NAT box disappears; direct.
  4. **Home ↔ home (the long scene):** (a) each side's observed public address travels to the public
     node as a grey dashed token; (b) the node hands each side the other's address; (c) both send UDP
     toward each other. The first packet is dropped at the far NAT, but it creates the outbound mapping, so
     the reply passes. Each NAT box shows its mapping table filling row by row, e.g.
     `192.168.1.20:53012 → 203.0.113.7:41822`. (d) The direct path turns sky, and the HUD reads 「直连」.
  5. **Virtual LAN (EasyTier / Tailscale):** a tunnel overlay between the virtual adapters; direct.
  6. **Both symmetric NAT:** the mapping table shows a different external port per destination (41822
     toward the public node, 52310 toward the peer). The address the node learned does not match, and the
     punches miss with a red tick. A private relay appears and carries the stream, and the badge reads
     「需自建中转」.
  7. **UDP blocked:** a firewall wall bounces UDP packets (amber). The relay carries the stream over TCP,
     drawn as a thicker line labelled `TCP`, and the badge reads 「需自建中转（自动走 TCP）」.
- **Mechanics wording:** steps 4 and 6 describe general NAT behaviour to explain rows of 3.1. The captions
  say only what 3.1 says, and the diagram annotations are labelled 「原理示意」. A reviewer should approve
  these two scenes against the iroh docs before launch.
- **Implementation:** one inline SVG (≤ 250 elements) per language, built at build time from
  `topology.ts` scenes. GSAP ScrollTrigger pins the section (desktop ≥ 1024 px) and maps the active step
  to timeline labels. Scene changes are 900 ms tweens of transform and opacity only. Packets are ≤ 24
  `<circle>` elements moved by a custom rAF loop over precomputed `getPointAtLength` lookup tables (no
  MotionPathPlugin, which saves about 10 KB). NAT mapping tables are real HTML `<table>` elements laid over
  the SVG, so screen readers read them.
- **Perf budget:** ≤ 12 KB gz section JS (GSAP shared); 0 layout reads during scroll (positions cached on
  resize); the packet loop runs only while the section is pinned or visible.
- **Reduced motion:** no pin and no packets. Seven static diagrams in their final states, server-rendered,
  each with its caption.
- **Mobile:** no pin. Seven cards, each with a reduced diagram that plays its scene once when 60% visible,
  plus a 「重放」 button.
- **Optional, the lead decides:** 「测一下我这边的 NAT」. It is opt-in only and makes no request before the
  click. WebRTC gathers server-reflexive candidates from two public STUN servers, and the site compares the
  mapped ports to guess cone or symmetric, then highlights the matching row. The disclosure next to the
  button says it sends UDP to two named STUN servers and that the result is a browser-side estimate;
  `remote-control doctor` is the real check. Drop it if the lead does not want third-party requests.

### S3. Failover Lab (path selection live, Canvas 2D)

- **What the visitor sees:** the "two strict campus networks" scenario, with the direct path off by default
  and toggleable. Relays are `relay-a` (首选) and `relay-b`, mirroring the lobby sidebar. Controls are a
  relay-a packet-loss slider (0–50%), 「拔掉 relay-a」, 「屏蔽 UDP」, 「打洞成功」 (direct path on), time
  `×1 / ×10`, and 「重置」.
  - The readout is the app's own strings: relay-a 「已连接（首选）」 → 「连接失败」; relay-b
    「备用 · 首选不可用时接管」 → 「临时接管（首选不可用）」; the path chip reads `经自建中转 · 28 ms`
    (示意).
  - A score table per path shows RTT, loss over the last 4 s, and score = RTT × (1 + 10 × loss).
  - An event log in mono, `aria-live`: `t+2.7 s  relay-a 4 s 窗口丢包 ≥ 20%，切到 relay-b`,
    `t+32.9 s  relay-a 稳定 30 s，切回`.
- **The behaviour comes from the code:** at 30% loss the 4 s window should cross 20% after about 2.7 s
  (0.3 × t / 4 s ≥ 0.2), and at exactly 20% it takes the full window. Pulling the plug should switch
  within about 2.5 s, as `PATCHES.md` states. The scenario tests confirm the engine's actual values. The caption
  states 「下图的切换时间由 select.rs 的 TypeScript 移植实时算出，参数见源码」 and links to `select.rs`.
- **Implementation:** a Canvas 2D strip chart over a 60 s window. The y-axis is a log-scale score in ms,
  with one line per path (sky for the chosen path, faint for the others), a background band showing which
  path carries data, and vertical event markers with mono labels. The topology mini-map is SVG and shares
  `topology.ts`. The engine is the shared `pathsim`; ×10 runs ten fixed steps per frame, so it is
  deterministic and identical to ×1.
- **Perf budget:** ≤ 10 KB gz; ≤ 1 ms per frame; redraws at 30 fps while running and visible; canvas
  capped at 1600×400 device px; no allocations per frame (preallocated Float32Array ring buffers).
- **Reduced motion:** the chart redraws in discrete 500 ms steps without smooth scrolling. All controls
  work, and the event log carries the narrative.
- **Mobile:** controls stack above a full-width 220 px chart with a 30 s window; slider thumbs are 44 px;
  the score table collapses to the chosen path plus a 「展开」 toggle.
- **Accessibility:** native `<input type="range">` and `<button aria-pressed>` controls, labelled; the
  chart has an `aria-describedby` summary that is rewritten after each switch.

### S4. rc1 Code Anatomy (live encoder, DOM)

- **What the visitor sees:** a connection code generated in the browser with the exact v2 payload layout
  from `conn_code.rs`: `02` · 32-byte key · 8-byte token · find (`1`, count, length + URL…) · address
  count · (`4|6`, IP, port)… · 4-byte BLAKE3(prefix ‖ payload) · Base58, prefixed `rc1` (N7).
  - Above the code sits a byte strip of hex cells grouped and coloured by field. Hovering or focusing a
    field highlights its bytes and shows a caption: 「8 字节一次性令牌」, 「全部自建中转地址，最多 8 个，
    接收方同时尝试」, 「最多 3 个直连地址」, 「4 字节 BLAKE3 校验」.
  - Toggling `relay-a` / `relay-b` or adding a direct address re-encodes live. Most of the Base58 string
    changes, which shows that Base58 converts the whole number.
  - A "typo test" field holds the code. Editing any character turns the check red (「校验失败」), and
    restoring it turns it green. Double-clicking selects the whole code, demonstrating 「无 0、O、I、l，
    双击可整段选中」.
  - A static lifetime bar reads 「1 小时内单次有效」.
  - A smaller twin shows `rcr1…` (N8): up to 4 URLs plus a 16-byte group key.
  - Label: 「演示数据：随机密钥与文档保留地址，不能用于连接」.
- **Implementation:** vanilla TS plus `@noble/hashes/blake3` (audited, about 4 KB gz tree-shaken), a
  30-line Base58 encoder, and `crypto.getRandomValues` for the key and token. Work happens only on input,
  with no rAF. The demo relay URLs use documentation addresses (`https://203.0.113.7:7843`). A unit test
  checks decode(encode(x)) round-trips and that a one-character change fails the checksum.
- **Perf budget:** ≤ 9 KB gz; < 1 ms per re-encode.
- **Reduced motion:** the character-scramble transition on re-encode is replaced by an instant swap.
- **Mobile:** the byte strip wraps into 8-cell rows, the code uses 13 px mono with
  `overflow-wrap: anywhere`, and field captions appear under the strip on tap.

### S5. Loss & Clarity Bench (FEC shards + 4:4:4 loupe, Canvas 2D)

- **FEC (D8):** a frame (a crop of `lobby-devices.png`) is cut into 24 data shards plus parity shards
  drawn as a grid. A 丢包率 slider (0–30%) and a 冗余 slider (parity %) control it; the default parity
  follows the product's rule of at least 2 parity shards [new]. One frame per second: random shards drop
  (red), and the counter reads 「收到 27/30 ≥ 24 → 立即还原」 with a green flash, or
  「收到 22/30 < 24 → 本帧丢失」 in amber. The caption uses D8's wording: any `data` shards rebuild the
  frame, with no retransmit round trip.
- **4:4:4 loupe (D5):** a syntax-coloured code snippet on a dark background is rendered once into an
  offscreen canvas. JS converts it to BT.709 YCbCr, averages Cb/Cr over 2×2 blocks for the 4:2:0 view, and
  converts back. A draggable split divides 「4:2:0（NV12，默认）」 [new: `encode.rs` uses NV12 unless
  `yuv444`] from 「4:4:4（HEVC Main 4:4:4，文字清晰模式）」. A circular loupe (3×, nearest-neighbour)
  follows the pointer, so colour fringes on red and blue text become visible.
- **Perf budget:** ≤ 8 KB gz; one-time conversion of an 800×400 px image (about 6 ms, run in idle time);
  the loupe redraws with `drawImage` on rAF-coalesced pointer moves; FEC ticks at 1 Hz.
- **Reduced motion:** FEC advances only with 「发送下一帧」; the loupe stays still at a preset position
  (still draggable).
- **Mobile:** the split slider only (drag the divider, no hover loupe); a 6×5 FEC grid.

---

## 5. Draft copy

The copy follows ARCHITECTURE.md's rules: mechanism plus number, no filler, no rhetorical questions, no
"not X but Y". Values marked 示意 / illustrative appear only inside sims, never in headings.

### 5.1 Hero

**zh**
- Eyebrow: Windows 远程桌面 · 远程终端 · AI Agent
- H1: 远程桌面，走延迟最低的那条路。
- Sub: Remote Control 是一个约 20 MB 的单 exe，用于 Windows 10/11。同一局域网直连 1~5 ms；跨网络默认打洞直连，打不通时走你自己部署的中转。会话中每 500 ms 探测一次全部路径，失效的路径约 2 秒内被换掉，不用重连。
- CTA (Windows): 下载 Windows 版 — `v0.5.6 · 20.8 MB · 单 exe，免安装` · 国内镜像（CNB）
- CTA (Android): 下载 Android 版 — `v0.5.6 · 5.4 MB · Android 10+，arm64`
- CTA (iOS): 下载 iOS 版（预发布） — `ios-v0.4.2 · 5.6 MB · 未签名，需用 Apple ID 自签侧载` · 安装步骤
- CTA (other OS): 电脑端目前只有 Windows 10/11 版本，Linux 可以运行自建中转。[下载 Windows 版] [部署中转]
- Secondary: 在线试一试（网页交互预览）
- Meta: 免账号 · AGPL-3.0 开源 · 主控端：Windows、Android 10+、iOS 16+（预发布）
- Canvas tag: 模拟视图 · 包速放慢 100×
- Hint: 点一条线路，把它切断。

**en**
- Eyebrow: Windows remote desktop · remote terminal · AI agents
- H1: Remote desktop over the lowest-latency path.
- Sub: Remote Control is a single ~20 MB exe for Windows 10/11. On the same LAN it connects directly in 1–5 ms. Across networks it hole-punches a direct path by default and uses a relay you host when that fails. During a session it probes every path every 500 ms and replaces a dead one within about 2 s, with no reconnect.
- CTA (Windows): Download for Windows — `v0.5.6 · 20.8 MB · portable exe` · CNB mirror
- CTA (Android): Download for Android — `v0.5.6 · 5.4 MB · Android 10+, arm64`
- CTA (iOS): Download for iOS (prerelease) — `ios-v0.4.2 · 5.6 MB · unsigned, sideload with an Apple ID` · Install steps
- CTA (other OS): The desktop app runs on Windows 10/11 only. Linux can run the private relay. [Download for Windows] [Deploy a relay]
- Secondary: Try the online demo (interactive web preview)
- Meta: No account · AGPL-3.0 · Controllers: Windows, Android 10+, iOS 16+ (prerelease)
- Canvas tag: Simulated · packets slowed 100×
- Hint: Click a path to cut it.

### 5.2 `paths`: networking and hole punching

**zh**
- Hop: `04  select.rs   网络与打洞`
- H2: 能直连就直连，打不通再走中转
- Lead: Remote Control 基于 iroh（QUIC），不需要账号。每条可用路径按延迟和丢包打分，每 1% 丢包按多 10% 延迟计算，直连始终优先于中转。公网辅助节点只用来交换地址，画面和键鼠走直连或你的自建中转；这个功能可以在「设置 → 网络与发现 → 公网辅助连接」关闭。
- Step captions (3.1 verbatim, plus one line each):
  1. 同一局域网 / Wi-Fi — 局域网直连（1~5 ms）。电脑每 2 秒在 UDP 47821 端口广播一次，互相发现。
  2. 两端均有 IPv6 — IPv6 直连。
  3. 任一端有公网 IP — 直连。
  4. 普通家用宽带 ↔ 普通家用宽带 — NAT 打洞直连。公网辅助节点帮两端交换地址，两端向对方的公网地址发包，NAT 上的映射打开后就是直连。
  5. EasyTier / Tailscale 等虚拟局域网 — 经虚拟网卡直连。
  6. 两端均为严格公司 / 校园网（对称 NAT） — 需自建中转。对称 NAT 给每个目标分配不同的端口，交换来的地址对不上。
  7. 防火墙屏蔽所有 UDP — 需自建中转，自动走 TCP。
- Doctor card: 打不通时先跑一次诊断：「设置 → 网络诊断」，或命令行 `remote-control doctor`。它检查 NAT 类型（圆锥 / 对称）、IPv6 直连或 NAT66、Windows 防火墙、代理或 TUN 网卡干扰、公网辅助节点的 UDP 可达性和自建中转的延迟，失败时写明原因（超时、DNS、证书、端口拒绝、不可达）。可一键修复四项：开启公网辅助连接、开启 IPv6、放行防火墙、配置自建中转。报告可以脱敏复制。

**en**
- Hop: `04  select.rs   Networking & hole punching`
- H2: Direct when possible, a relay when not
- Lead: Remote Control is built on iroh (QUIC) and needs no account. Every open path is scored by round trip and packet loss, where each 1% of loss counts as 10% more round trip, and a direct path always wins over a relay. Public Relay Assist nodes only exchange addresses. Video and input go direct or through your private relay, and assist can be turned off in Settings → Network & Discovery → Public Relay Assist.
- Step captions:
  1. Same LAN / Wi-Fi: Direct LAN (1–5 ms). PCs find each other with a broadcast on UDP port 47821 every 2 s.
  2. Both ends have IPv6: Direct IPv6.
  3. Either end has a public IP: Direct.
  4. Home broadband ↔ home broadband: Direct NAT hole-punching. The assist node passes each side the other's address, both send packets to that address, and once the NAT mappings open the path is direct.
  5. EasyTier / Tailscale / virtual LAN: Direct over the virtual adapter.
  6. Both ends on strict corporate / campus symmetric NAT: Requires a private relay. A symmetric NAT gives each destination a different port, so the exchanged addresses do not match.
  7. Firewall blocks all UDP: Requires a private relay, which switches to TCP automatically.
- Doctor card: When a connection fails, run Settings → Network Diagnostics or `remote-control doctor`. It checks NAT type (cone or symmetric), direct IPv6 or NAT66, Windows Firewall, proxy or TUN interference, the public assist relay over UDP, and private relay latency, naming the reason when one fails (timeout, DNS, TLS, refused, unreachable). Four one-click fixes: Enable Public Assist, Enable IPv6, Allow in Firewall, Configure Private Relay. The report can be copied sanitized.

### 5.3 `relay`: private relay and failover

**zh**
- Hop: `05  7843/tcp · 7843/udp · 7842/udp   自建中转`
- H2: 一个 Docker 镜像，部署你自己的中转
- Lead: rc-relay 只为你的设备转发端到端加密的流量。镜像 `ghcr.io/peteroooooooo/rc-relay:latest` 支持 linux/amd64 和 linux/arm64。默认零配置：自动探测公网 IP、生成自签证书，并把地址和证书指纹写进中转码 `rcr1…`。
- Steps:
  1. 服务器放行 7843/TCP、7843/UDP 和 7842/UDP。
  2. 用下面的 docker-compose 启动，在 `docker logs rc-relay` 里复制中转码。
  3. 在每台电脑的「设置 → 自建中转」粘贴中转码。
  4. `docker exec -it rc-relay ui` 打开终端管理界面。移除设备或踢出访客，1 秒内生效。
- Failover block: 电脑同时连着所有已配置的中转，连接码里带上全部地址；没有会话时中转保持静默，不占带宽。设了首选中转后，它断开或丢包达到 20% 时，约 2.5~3 秒切到备用中转，恢复稳定 30 秒后切回。UDP 快速通道被屏蔽时，2.5 秒收不到回包就改走 TCP。
- Lab hint: 拖动 relay-a 的丢包率，或者直接拔掉它。下图的切换时间由 select.rs 的 TypeScript 移植实时算出。
- Home relay: 也可以跑在家里的树莓派、Linux 开发板或小服务器上。家里有公网 IPv4 时对所有网络有效；只有 IPv6 时，只能给同样有 IPv6 的外网设备中转，手机 4G/5G 几乎都有，公司网绝大多数没有。

**en**
- Hop: `05  7843/tcp · 7843/udp · 7842/udp   Private relay`
- H2: Run your own relay from one Docker image
- Lead: rc-relay forwards end-to-end encrypted traffic for your devices only. The image `ghcr.io/peteroooooooo/rc-relay:latest` runs on linux/amd64 and linux/arm64. With no configuration it detects the server's public IPs, creates a self-signed certificate and puts the address and certificate fingerprint into a relay code, `rcr1…`.
- Steps:
  1. Open 7843/TCP, 7843/UDP and 7842/UDP on the server.
  2. Start it with the docker-compose file below and copy the relay code from `docker logs rc-relay`.
  3. Paste the relay code into Settings → Private Relays on each PC.
  4. Run `docker exec -it rc-relay ui` for the terminal UI. Removing a device or kicking a guest takes effect within 1 s.
- Failover block: Each PC stays connected to every configured relay and lists all of them in its connection codes. Relays stay idle when no session is running. With a primary relay set, a primary that breaks or loses 20% of packets hands over to a standby within about 2.5–3 s, and takes traffic back after 30 s of stable operation. If UDP is blocked, the UDP fast path is declared dead after 2.5 s without replies and traffic moves to TCP.
- Lab hint: Drag relay-a's packet loss, or pull its plug. The switch times below are computed live by a TypeScript port of select.rs.
- Home relay: It also runs on a Raspberry Pi, a Linux board or a small home server. With a public IPv4 address at home it serves every network. With IPv6 only, it can relay only for outside devices that also have IPv6: mobile 4G/5G almost always does, and most corporate networks do not.

### 5.4 `agent`: AI Agent and CLI

**zh**
- Hop: `07  rc/term/1   AI Agent 与命令行`
- H2: 让 Claude Code 和 Codex 操作你的其它 Windows 电脑
- Lead: 在「设置 → AI 集成 → 配置 AI Skills」点安装，Skill 写入 `~/.claude/skills` 和 `~/.agents/skills`。Agent 用 `devices` 查看设备，用 `exec` 在远程 PowerShell 里执行命令，用 `cp` 传文件或文件夹，直接复用大厅的连接和设备权限。
- Points:
  - `exec` 的 stdout 和 stderr 分开回传，退出码与远程命令一致；本地或连接出错返回 255。
  - 终端走独立连接，不需要打开桌面画面。
  - 「我的设备」直接执行；「信任设备」首次由对方确认；装了后台服务的电脑以管理员权限运行。
  - 远程有 PowerShell 7 时用 pwsh，否则用 Windows PowerShell 5.1，输出为 UTF-8。
  - exe 不会加入 PATH：写完整路径，或在 exe 所在目录用 `.\remote-control.exe`。
- Lanes legend: stdout · stderr · 退出码

**en**
- Hop: `07  rc/term/1   AI agents & CLI`
- H2: Let Claude Code and Codex work on your other Windows PCs
- Lead: Install the Skill from Settings → AI Integration → AI Skills. It goes into `~/.claude/skills` and `~/.agents/skills`. The agent lists devices with `devices`, runs commands in remote PowerShell with `exec`, and copies files or folders with `cp`, reusing the lobby's connections and device permissions.
- Points:
  - `exec` streams stdout and stderr separately and exits with the remote command's exit code. Local or connection errors exit with 255.
  - The terminal uses its own connection and needs no desktop stream.
  - My Devices run commands without a prompt, Trusted Devices prompt once, and PCs with the background service run them as Administrator.
  - The remote side uses pwsh when PowerShell 7 is installed, otherwise Windows PowerShell 5.1, with UTF-8 output.
  - The exe is not added to PATH. Use its full path, or `.\remote-control.exe` in its folder.
- Lanes legend: stdout · stderr · exit code

---

## 6. Risks and how to keep it fast

| Risk | Mitigation |
|---|---|
| **The network story buries the features.** Sections 3–5 are technical, and casual visitors want screenshots. | The hero eyebrow and the spec rail name the terminal and AI first, and spec-rail cells link straight to `#desktop` and `#agent`. Each network section opens with one plain outcome sentence, and the labs sit below it. If the lead prefers features first, move 06–08 above 03; hop numbers are generated. |
| **Illustrative numbers read as claims.** | A rule: sim-only values carry 「示意」 / "illustrative" and never appear in headings, the spec rail or meta. Only `facts.md` numbers appear outside sims. |
| **The sim drifts from the product.** | One `pathsim` module with source-cited constants; ported Rust tests plus scenario tests in CI (`node --test`); constants pinned to tag `v0.5.6`, re-checked when the release tag changes. |
| **Port wording.** The computed task brief says "relay UDP 7842 → TCP 7843 fallback", which contradicts source (6.1). | The concept uses the source-correct wording everywhere: open 7843/TCP + 7843/UDP + 7842/UDP, and "UDP fast path with automatic TCP fallback", with no port number on the fast path. |
| **Hole-punch mechanics in S2 scenes 4 and 6 are general NAT behaviour, not repo text.** | Labelled 「原理示意」, captions limited to 3.1 wording, and a reviewer check against the iroh docs before launch. |
| **WebGL cost on integrated GPUs and phones.** | Lazy `three` import after idle, a frame-time governor, a DPR cap (2 desktop / 1.5 mobile), the rAF loop stopped off-screen, and the poster fallback. Only S1 uses WebGL; S2–S5 are SVG and Canvas 2D. |
| **LCP.** | The h1 is LCP: zh uses system fonts; en preloads one 42 KB Mona Sans file with `font-display: swap` and a metric-matched fallback (`size-adjust` computed with the installed capsize/fontace). Critical CSS is inlined. No JS before LCP except the 0.6 KB CTA swap. |
| **CLS from the CTA swap and canvas.** | The CTA box has a reserved fixed size, and the swap happens before first paint. The canvas overlays a same-geometry SVG poster. |
| **Scroll pinning jank on iOS Safari.** | No pinning below 1024 px or under reduced motion. Lenis runs only on `(pointer: fine)` and is disabled under reduced motion and inside code blocks and sims. |
| **JS budget (350 KB gz).** | Estimate: three ≈ 120 (lazy), GSAP + ScrollTrigger ≈ 45, Lenis ≈ 5, pathsim ≈ 8, S1–S5 ≈ 50, BLAKE3 ≈ 4, page glue ≈ 10, for about 242 KB gz total and under 30 KB before idle. If three grows, the S1 renderer can drop to raw WebGL2 (it draws only ribbons, quads and extrusions) for about 15 KB. |
| **Third-party requests (optional STUN probe).** | Opt-in only, disclosed, nothing sent before the click; drop it if unwanted. The site otherwise calls only the GitHub API (release refresh). |
| **Volatile data (stars, versions, sizes, SHA-256).** | Build-time fetch with fallback constants (existing `release.ts`), runtime refresh, sizes computed from bytes, the star badge hidden on fetch failure. |
| **Unreleased features leaking into copy.** | The section specs above exclude 5.14 items; builders check every bullet against the facts row IDs given here. |
| **Text expansion zh ↔ en.** | No fixed-width text boxes; CTA meta wraps to two lines on narrow screens; sims use short mono labels that are identical in both languages (`relay-a`, `TCP`, `rc1…`). |

---

## 7. Proposed `facts.md` additions (needed before the related copy ships)

| Proposed ID | Fact | Source (read 2026-12-01) |
|---|---|---|
| N9 | Path score: each 1% loss counts as 10% more round trip (`LOSS_WEIGHT 10`), measured over 4 s (`WINDOW`), at least 20 packets (`WINDOW_SAMPLE`) | `v0.5.6:crates/rc-proto/src/select.rs` |
| N10 | In a session a path with nothing received for 1.5 s counts as stale (`STALE_AFTER_SESSION`); outside sessions 8 s | same |
| N11 | A path must be better by 10% of the other's score and at least 5 ms to take over (`SWITCH_SHARE`, `SWITCH_MIN`), so the choice does not flap | same |
| N12 | Public relays never carry data while any other path is open | same, module docs |
| N13 | Direct path idle timeout in sessions is 2 s; every path (direct and relay) is pinged every 500 ms; path selection reruns every 1 s; hole punching retries every 5 s and the direct path takes over again when it recovers | `v0.5.6:vendor/iroh/PATCHES.md` |
| R13 | Relay UDP fast path: READY every 1 s while active, dead after 2.5 s without replies, then TCP; back on TCP, re-probe from 100 ms doubling to 5 s; datagrams over 1380 B go over TCP | `PATCHES.md` (2026-11-29 rewrite) |
| A7 | Session ALPNs: desktop `rc/desktop/3`, lobby `rc/meet/1`, terminal `rc/term/1` | `PATCHES.md`; `term.rs` header |
| A8 | Terminal message types: `OUTPUT 20`, `STDERR 21`, `EXIT 22` (also `FILE 30`, `DATA 31`, `DIR 32` for copies) | `v0.5.6:apps/remote-control/src/term.rs` |
| A9 | `exec`/`cp` help examples, incl. `cp laptop:D:\logs .\laptop-logs`; device names match case-insensitively and any unique partial match works | `term.rs` `EXEC_HELP`, `CP_HELP`, devices help |
| A10 | `devices` prints `{name:<16} {status:<12} {id}`, status `online` / `offline` | `v0.5.6:apps/remote-control/src/cli.rs`, `term.rs` |
| N14 | Connection code payload v2: version, 32-byte key, 8-byte token, find (0 none / 1 relays: count + length-prefixed URLs / 2 public relay number), address count, per address 4 or 6 + IP + port (big endian); text = prefix + Base58(payload ‖ first 4 bytes of BLAKE3(prefix ‖ payload)); a typo fails the check instead of decoding to something else | `v0.5.6:crates/rc-ident/src/conn_code.rs`, `text.rs` |
| D20 | Without sharp text the encoder takes NV12 (4:2:0) | `v0.5.6:apps/remote-control/src/encode.rs` (lines 133, 167) |
| D21 | FEC share rises with random loss; at least 2 parity shards per frame when FEC is on (`MIN_PARITY 2`) | `v0.5.6:crates/rc-stream/src/rate.rs`, `fec.rs` |
| UI1 | Lobby strings used by the sims: 「在线 · {ms} ms · {直连 / 经自建中转}」 / "Online · {ms} ms · {Direct / Private Relay}"; relay states 「已连接（首选）」「临时接管（首选不可用）」「备用 · 首选不可用时接管」「连接失败」 | `research/assets/index.html` i18n (upstream demo) |

---

## 8. Build map (for the lead)

- Lead-owned shared code: `src/lib/pathsim/{constants,select,engine,topology}.ts` + `tests/pathsim.test.ts`,
  `src/components/icons/*`, `src/components/TraceRail.astro`, the CTA detection in `src/lib/platform.ts`, and the
  tokens in section 2 added to `src/styles/tokens.css`.
- Sections: `hero` (S1 + `Poster.astro`), `specs`, `connect` (S4), `paths` (S2), `relay` (S3),
  `desktop` (S5 + picture menu), `agent` (terminal replay), `mobile` (gesture pad), `fleet` (.bat
  builder), `compare`, `download`, `faq`. One builder per folder, as ARCHITECTURE.md describes.
- New dependency: `@noble/hashes` (S4), plus the two `@fontsource-variable` packages. Nothing else.
