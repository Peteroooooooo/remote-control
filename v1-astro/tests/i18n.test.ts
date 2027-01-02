import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  LANGS,
  HTML_LANG,
  demoPath,
  fill,
  fmtNumber,
  homePath,
  otherLang,
  pick,
  plain,
  repoDoc,
  rich,
  withBase,
} from '../src/lib/i18n.ts';

test('pick and otherLang', () => {
  assert.equal(pick({ zh: '下载', en: 'Download' }, 'en'), 'Download');
  assert.equal(otherLang('zh'), 'en');
  assert.equal(otherLang('en'), 'zh');
  assert.deepEqual([...LANGS], ['zh', 'en']);
  assert.equal(HTML_LANG.zh, 'zh-CN');
});

test('paths fall back to base "/" outside Vite', () => {
  assert.equal(withBase(), '/');
  assert.equal(withBase('/demo/'), '/demo/');
  assert.equal(homePath('zh'), '/');
  assert.equal(homePath('en'), '/en/');
  assert.equal(demoPath('en'), '/demo/?lang=en');
});

test('fill replaces known placeholders and keeps unknown ones', () => {
  assert.equal(fill('v{version} · {size}', { version: '0.5.6', size: '20.8 MB' }), 'v0.5.6 · 20.8 MB');
  assert.equal(fill('GitHub 仓库，{n} 个 Star', { n: 37 }), 'GitHub 仓库，37 个 Star');
  assert.equal(fill('{a}{a}', { a: 1 }), '11');
  assert.equal(fill('{missing} ok', {}), '{missing} ok');
  assert.equal(fill('{x}', { x: 0 }), '0');
});

test('rich escapes HTML, then renders backtick code', () => {
  assert.equal(rich('用 `exec` 执行'), '用 <code>exec</code> 执行');
  assert.equal(rich('<b>&"\''), '&lt;b&gt;&amp;&quot;&#39;');
  assert.equal(rich('`<script>`'), '<code>&lt;script&gt;</code>');
  assert.equal(rich('`a` and `b`'), '<code>a</code> and <code>b</code>');
  assert.equal(rich('one ` tick'), 'one ` tick');
});

test('plain strips backticks', () => {
  assert.equal(plain('写入 `~/.claude/skills` 和 `~/.agents/skills`'), '写入 ~/.claude/skills 和 ~/.agents/skills');
  assert.equal(plain('no code'), 'no code');
});

test('fmtNumber uses thousands separators', () => {
  assert.equal(fmtNumber(41667, 'zh'), '41,667');
  assert.equal(fmtNumber(41667, 'en'), '41,667');
  assert.equal(fmtNumber(1234.567, 'en', 1), '1,234.6');
  assert.equal(fmtNumber(0.5, 'en'), '1'); // rounds half away from zero ("halfExpand")
  assert.equal(fmtNumber(12, 'zh', 2), '12');
});

test('repoDoc points to blob/main and adds .en for English', () => {
  const base = 'https://github.com/Peteroooooooo/remote-control/blob/main/';
  assert.equal(repoDoc('docs/guides/android.md', 'zh'), `${base}docs/guides/android.md`);
  assert.equal(repoDoc('docs/guides/android.md', 'en'), `${base}docs/guides/android.en.md`);
  assert.equal(repoDoc('/apps/rc-relay/README.md', 'en'), `${base}apps/rc-relay/README.en.md`);
  assert.equal(repoDoc('docs/guides/home-relay.en.md', 'en'), `${base}docs/guides/home-relay.en.md`);
  assert.equal(repoDoc('LICENSE', 'en'), `${base}LICENSE`);
});
