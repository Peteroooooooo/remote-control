// Replay script & explorer data for section `agent` (DESIGN.md §3.4 + §8.4).
// Pure module (no DOM access) so `node --test` and size-gate can import/inspect cleanly.
// Every user-visible string comes from copy.ts and appStrings.

import type { Lang } from '../../lib/i18n.ts';

export type EventKind = 'i' | 'o' | 'e' | 'x' | 'n' | 'ui';
export type EventPane = 'agent' | 'remote' | 'lanes';

export interface ReplayCopy {
  prompt: string;
  readSkill: string;
  answer: string;
  banner: string;
}

/**
 * [tMs, kind, text, pane?, step?, meta?]
 *   i  = typed command (typing animation across preceding chars or at tMs)
 *   o  = stdout line (spawns OUTPUT 20 token)
 *   e  = stderr line (spawns STDERR 21 token)
 *   x  = exit code chip ('0' | '3' | '255') (spawns EXIT 22 token)
 *   n  = site-authored note (.t-note) or skill excerpt ('skill')
 *   ui = banner / lane state ('banner-show', 'banner-fold', 'banner-hide', 'file-pulse', 'skill-desc')
 */
export type ReplayEvent = readonly [
  tMs: number,
  kind: EventKind,
  text: string,
  pane?: EventPane,
  step?: number,
];

// Example 64-hex device IDs (deterministic; generated once for the replay).
export const DEMO_IDS = {
  laptop: '7a4c91e0b3d28f64c5a109e82f7b4d3168a2c0e5f149b7d30a6e8c24f51b9d72',
  desktop: '3e8f12c9a6b04d7581e2c4a90b7d3e6f21a8c5b4d09e6f317a2c8b4e5d10f9a3',
  workPc: '9b2d54a8e1c73f60d4b812a57c9e0f3641d7b8a2e5c309f618d4a7b2c0e35f91',
} as const;

// Columnar format matching upstream cli.rs: println!("{name:<16} {status:<12} {id}")
function fmtDeviceRow(name: string, status: string, id: string): string {
  return `${name.padEnd(16, ' ')} ${status.padEnd(12, ' ')} ${id}`;
}

export const DEVICE_ROWS = [
  fmtDeviceRow('laptop', 'online', DEMO_IDS.laptop),
  fmtDeviceRow('desktop', 'online', DEMO_IDS.desktop),
  fmtDeviceRow('work-pc', 'unreachable', DEMO_IDS.workPc),
] as const;

export const SKILL_DESC =
  "Run commands on, inspect, fix, and copy files to or from the user's other Windows computers";

const CP_OUT: Record<Lang, string> = {
  zh: '已复制 1 个文件，共 182.4 KB',
  en: 'Copied 1 file(s), 182.4 KB',
};

const WAITING_TEXT: Record<Lang, string> = {
  zh: '等对方在弹窗里点【允许控制】……',
  en: 'Waiting for the remote user to click "Allow Control" in the popup...',
};

const TIMEOUT_TEXT: Record<Lang, string> = {
  zh: 'remote-control: 连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）',
  en: 'remote-control: Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)',
};

const REFUSED_TEXT: Record<Lang, string> = {
  zh: 'remote-control: 对方拒绝了',
  en: 'remote-control: Connection was denied',
};

// Verbatim commands used in the replay (single-quoted, as the Skill instructs).
export const CMD_DEVICES = 'remote-control devices';
export const CMD_EXEC = "remote-control exec laptop --cwd 'D:\\proj' 'git status --short'";
export const CMD_CP = "remote-control cp 'laptop:D:\\proj\\build.log' .\\build.log";

export const STEP_ANNOUNCE: Record<Lang, readonly string[]> = {
  zh: [
    '步骤 1：用户向 Agent 提问',
    '步骤 2：读取 remote-control Skill',
    '步骤 3：devices 列出 3 台设备',
    '步骤 4：exec 在 laptop 上执行 git status，退出码 0',
    '步骤 5：cp 从 laptop 拷回 build.log，退出码 0',
    '步骤 6：Agent 汇报结果',
  ],
  en: [
    'Step 1: user asks the agent',
    'Step 2: reading remote-control Skill',
    'Step 3: devices lists 3 devices',
    'Step 4: exec runs git status on laptop, exit 0',
    'Step 5: cp copies build.log from laptop, exit 0',
    'Step 6: agent reports the result',
  ],
};

/**
 * Build the ~14 s replay event timeline for one language.
 * Typing speed ~32 ms/char; output chunks 60 ms apart; banner slides down at exec and folds 1.5 s later.
 */
export function buildReplayScript(lang: Lang, c: ReplayCopy): readonly ReplayEvent[] {
  const cpOut = CP_OUT[lang];
  const bannerLabel = `${c.banner} 00:01`;

  return [
    // Step 1: user prompt (0 ms)
    [0, 'n', c.prompt, 'agent', 1],

    // Step 2: reading Skill (~1.1 s)
    [1100, 'n', c.readSkill, 'agent', 2],
    [1360, 'ui', SKILL_DESC, 'agent', 2],

    // Step 3: devices (~2.4 s -> typing ~700 ms -> output at ~3.2 s)
    [2400, 'i', CMD_DEVICES, 'agent', 3],
    [3200, 'o', DEVICE_ROWS[0], 'agent', 3],
    [3260, 'o', DEVICE_ROWS[1], 'agent', 3],
    [3320, 'o', DEVICE_ROWS[2], 'agent', 3],

    // Step 4: exec (~4.6 s -> typing ~1.9 s -> banner + output at ~6.7 s)
    [4600, 'i', CMD_EXEC, 'agent', 4],
    [6650, 'ui', `banner-show:${bannerLabel}`, 'remote', 4],
    [6850, 'o', ' M src/main.rs', 'agent', 4],
    [6910, 'o', '?? build.log', 'agent', 4],
    [7050, 'x', '0', 'agent', 4],
    [8350, 'ui', 'banner-fold', 'remote', 4],

    // Step 5: cp (~9.0 s -> typing ~1.7 s -> FILE/DATA pulse 600 ms -> stderr summary -> exit 0)
    [9000, 'i', CMD_CP, 'agent', 5],
    [10800, 'ui', 'file-pulse', 'lanes', 5],
    [11400, 'e', cpOut, 'agent', 5],
    [11520, 'x', '0', 'agent', 5],

    // Step 6: agent answer (~12.4 s -> ends ~13.8 s)
    [12400, 'n', c.answer, 'agent', 6],
  ];
}

export const REPLAY_TOTAL_MS = 13800;

/** Step boundaries in ms (for Next step button and timeline jumps). */
export const STEP_END_MS = [1000, 2200, 4200, 8600, 12000, REPLAY_TOTAL_MS] as const;

export type ExplorerCase = 0 | 1 | 2;

export const EXPLORER_COMMANDS = [
  "remote-control exec desktop 'hostname'",
  "remote-control exec laptop 'exit 3'",
  "remote-control exec work-pc 'hostname'",
] as const;

export function explorerWaitingText(lang: Lang): string {
  return WAITING_TEXT[lang];
}

export function explorerTimeoutText(lang: Lang): string {
  return TIMEOUT_TEXT[lang];
}

export function explorerRefusedText(lang: Lang): string {
  return REFUSED_TEXT[lang];
}
