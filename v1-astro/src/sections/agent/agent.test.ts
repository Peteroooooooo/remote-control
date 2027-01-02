import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildReplayScript,
  CMD_CP,
  CMD_EXEC,
  DEMO_IDS,
  DEVICE_ROWS,
  EXPLORER_COMMANDS,
  REPLAY_TOTAL_MS,
  STEP_END_MS,
} from './replay.ts';
import { copy, appStrings } from './copy.ts';

test('agent replay device IDs are 64-hex and rows align by cli.rs columns', () => {
  for (const id of Object.values(DEMO_IDS)) {
    assert.match(id, /^[0-9a-f]{64}$/);
  }
  assert.equal(DEVICE_ROWS.length, 3);
  for (const row of DEVICE_ROWS) {
    // {name:<16} {status:<12} {id}: name at 0..16, space at 16, status at 17..29, space at 29, id at 30..94
    assert.equal(row.length, 16 + 1 + 12 + 1 + 64);
    assert.equal(row[16], ' ');
    assert.equal(row[29], ' ');
  }
  assert.ok(DEVICE_ROWS[0].startsWith('laptop           online       '));
  assert.ok(DEVICE_ROWS[1].startsWith('desktop          online       '));
  assert.ok(DEVICE_ROWS[2].startsWith('work-pc          unreachable  '));
});

test('agent replay commands use single quotes while README examples use double quotes', () => {
  assert.ok(CMD_EXEC.includes("'git status --short'"));
  assert.ok(CMD_CP.includes("'laptop:D:\\proj\\build.log'"));
  for (const cmd of EXPLORER_COMMANDS) {
    assert.ok(cmd.includes("'") && !cmd.includes('"'));
  }
  assert.ok(copy.zh.ref.examples.includes('"git status"'));
  assert.ok(copy.en.ref.examples.includes('"git status"'));
});

test('agent replay timeline ends near 14 s with monotonically ordered steps', () => {
  for (const lang of ['zh', 'en'] as const) {
    const events = buildReplayScript(lang, copy[lang]);
    assert.ok(events.length >= 16);
    for (let i = 1; i < events.length; i++) {
      assert.ok(events[i][0] >= events[i - 1][0], `${lang} event ${i} out of order`);
    }
    const cpEvent = events.find((e) => e[1] === 'e');
    assert.ok(cpEvent, `${lang} cp output must be stderr ('e')`);
    assert.ok(cpEvent[2].includes('182.4 KB'));
  }
  assert.equal(STEP_END_MS[STEP_END_MS.length - 1], REPLAY_TOTAL_MS);
  assert.ok(REPLAY_TOTAL_MS >= 12000 && REPLAY_TOTAL_MS <= 15000);
});

test('agent replay strings stay consistent with copy.ts and appStrings', () => {
  assert.equal(
    appStrings[10].shown,
    "Run commands on, inspect, fix, and copy files to or from the user's other Windows computers",
  );
  assert.ok(appStrings.some((s) => s.shown === '已复制 1 个文件，共 182.4 KB'));
  assert.ok(appStrings.some((s) => s.shown === 'Copied 1 file(s), 182.4 KB'));
});

test('agent appStrings cover term.rs, cli.rs, main.rs, ctlbar.rs', () => {
  const files = new Set(appStrings.map((s) => s.file));
  assert.ok(files.has('apps/remote-control/src/term.rs'));
  assert.ok(files.has('apps/remote-control/src/cli.rs'));
  assert.ok(files.has('apps/remote-control/src/main.rs'));
  assert.ok(files.has('apps/remote-control/src/ctlbar.rs'));
});
