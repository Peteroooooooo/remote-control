import { test } from 'node:test';
import assert from 'node:assert/strict';
import { runInNewContext } from 'node:vm';
import {
  FALLBACK,
  cnbUrl,
  crossCheck,
  formatDate,
  formatSize,
  fromApi,
  getReleases,
  parseDigest,
  parseManifest,
  pickAll,
  pickAsset,
  shortHash,
  type GhRelease,
} from '../src/lib/release.ts';
import { OS_INLINE_SCRIPT, classifyOS } from '../src/lib/os-inline.ts';
import { srcUrl } from '../src/lib/sources.ts';

const EXE_SHA = '360e9deef955f8f394e30a0b112f86dc95f131cdd8b2a22bcede97b6a414cdcd';
const APK_SHA = '1ce001c8fa24ecef53fba82c56df6927ec7beb6dac9bbe7d0537ff9092d2db19';
const OLD_EXE_SHA = '7e97c9e92e18bcaf4f62170df208c0ed61ec8caedfc07cdcca2baa063f091e0f';
const OLD_APK_SHA = 'ff21cf1dd9c7063e98cdb3e5f0613b5813e3b5b500c6dc444596b0c3a65011df';
const IPA_SHA = 'df4cb86b77c69735bb1677d9bdc518dab3684191e584198155a1ce343940c329';
const gh = 'https://github.com/Peteroooooooo/remote-control/releases/download';

// Trimmed shape of the GitHub Releases API response (2026-12-01, after the v0.5.7 release).
const RELEASES: GhRelease[] = [
  {
    tag_name: 'v0.5.7', draft: false, prerelease: false, published_at: '2026-12-01T10:06:28Z',
    assets: [
      { name: 'latest.json', size: 837, browser_download_url: `${gh}/v0.5.7/latest.json`, digest: 'sha256:8fd6498870b16f7742a9bbb53fd534f5842b0b14ef476dc19b6e1d0333b9f887' },
      { name: 'remote-control.apk', size: 7_414_956, browser_download_url: `${gh}/v0.5.7/remote-control.apk`, digest: `sha256:${APK_SHA}` },
      { name: 'remote-control.exe', size: 23_209_472, browser_download_url: `${gh}/v0.5.7/remote-control.exe`, digest: `sha256:${EXE_SHA}` },
    ],
  },
  {
    tag_name: 'ios-v0.4.2', draft: false, prerelease: true, published_at: '2026-11-30T15:48:13Z',
    assets: [{ name: 'remote-control.ipa', size: 5_599_337, browser_download_url: `${gh}/ios-v0.4.2/remote-control.ipa`, digest: `sha256:${IPA_SHA}` }],
  },
  {
    tag_name: 'v0.5.6', draft: false, prerelease: false, published_at: '2026-11-29T16:18:25Z',
    assets: [
      { name: 'latest.json', size: 837, browser_download_url: `${gh}/v0.5.6/latest.json`, digest: 'sha256:286c487f945b0a1a955d9801792e2f7970fed05181612afe6e56bf2e8cd86275' },
      { name: 'remote-control.apk', size: 5_372_308, browser_download_url: `${gh}/v0.5.6/remote-control.apk`, digest: `sha256:${OLD_APK_SHA}` },
      { name: 'remote-control.exe', size: 20_812_800, browser_download_url: `${gh}/v0.5.6/remote-control.exe`, digest: `sha256:${OLD_EXE_SHA}` },
    ],
  },
  {
    tag_name: 'android-v0.3.10', draft: false, prerelease: false, published_at: '2026-11-27T10:00:00Z',
    assets: [{ name: 'remote-control.apk', size: 5_875_896, browser_download_url: `${gh}/android-v0.3.10/remote-control.apk` }],
  },
  {
    tag_name: 'v0.6.0', draft: true, prerelease: false, published_at: '2026-12-02T00:00:00Z',
    assets: [{ name: 'remote-control.exe', size: 1, browser_download_url: `${gh}/v0.6.0/remote-control.exe` }],
  },
];

test('formatSize gives decimal MB with one decimal', () => {
  assert.equal(formatSize(23_209_472), '23.2 MB');
  assert.equal(formatSize(7_414_956), '7.4 MB');
  assert.equal(formatSize(20_812_800), '20.8 MB');
  assert.equal(formatSize(5_599_337), '5.6 MB');
});

test('formatDate keeps the UTC date', () => {
  assert.equal(formatDate('2026-11-29T16:18:25Z'), '2026-11-29');
  assert.equal(formatDate('2026-12-01T10:06:28Z'), '2026-12-01');
});

test('shortHash keeps the first 8 and last 7 hex digits', () => {
  assert.equal(shortHash(EXE_SHA), '360e9dee…414cdcd');
  assert.equal(shortHash(APK_SHA), '1ce001c8…2d2db19');
  assert.equal(shortHash('abc'), 'abc');
});

test('cnbUrl builds the CNB mirror download URL', () => {
  assert.equal(
    cnbUrl('v0.5.7', 'remote-control.exe'),
    'https://cnb.cool/peteroooooooo/remote-control/-/releases/download/v0.5.7/remote-control.exe',
  );
});

test('parseDigest accepts only sha256 digests', () => {
  assert.equal(parseDigest(`sha256:${EXE_SHA.toUpperCase()}`), EXE_SHA);
  assert.equal(parseDigest('sha512:abc'), null);
  assert.equal(parseDigest(undefined), null);
  assert.equal(parseDigest(null), null);
});

test('pickAsset takes the newest matching non-draft release with the asset', () => {
  const win = pickAsset(RELEASES, 'windows', /^v\d/, 'remote-control.exe');
  assert.ok(win);
  assert.equal(win.tag, 'v0.5.7'); // the v0.6.0 draft is skipped
  assert.equal(win.version, '0.5.7');
  assert.equal(win.sha256, EXE_SHA);
  assert.equal(win.size, 23_209_472);
  assert.equal(win.cnbUrl, cnbUrl('v0.5.7', 'remote-control.exe'));
  assert.equal(win.prerelease, false);

  const apk = pickAsset(RELEASES, 'android', /^(android-)?v\d/, 'remote-control.apk');
  assert.ok(apk);
  assert.equal(apk.tag, 'v0.5.7'); // newer than v0.5.6 and android-v0.3.10
  assert.equal(apk.size, 7_414_956);

  const prevApk = pickAsset(RELEASES.slice(1), 'android', /^(android-)?v\d/, 'remote-control.apk');
  assert.equal(prevApk?.tag, 'v0.5.6');
  assert.equal(prevApk?.sha256, OLD_APK_SHA);

  const oldApk = pickAsset(RELEASES.slice(3), 'android', /^(android-)?v\d/, 'remote-control.apk');
  assert.ok(oldApk);
  assert.equal(oldApk.version, '0.3.10');
  assert.equal(oldApk.sha256, null);
  assert.equal(oldApk.cnbUrl, null); // only v* releases are mirrored

  const ipa = pickAsset(RELEASES, 'ios', /^ios-v\d/, 'remote-control.ipa');
  assert.ok(ipa);
  assert.equal(ipa.version, '0.4.2');
  assert.equal(ipa.prerelease, true);
  assert.equal(ipa.cnbUrl, null);
  assert.equal(ipa.url, `${gh}/ios-v0.4.2/remote-control.ipa`);

  assert.equal(pickAsset(RELEASES, 'windows', /^v\d/, 'missing.exe'), null);
});

test('pickAsset orders by version, not publish time (ios-v0.4.1 was re-published after ios-v0.4.2)', () => {
  const ipa = (tag: string, at: string): GhRelease => ({
    tag_name: tag, draft: false, prerelease: true, published_at: at,
    assets: [{ name: 'remote-control.ipa', size: 1, browser_download_url: `${gh}/${tag}/remote-control.ipa` }],
  });
  const list = [
    ipa('ios-v0.4.2', '2026-11-30T15:48:13Z'),
    ipa('ios-v0.4.1', '2026-11-30T15:50:52Z'),
    ipa('ios-v0.4.0', '2026-11-30T15:50:19Z'),
    ipa('ios-v0.3.10', '2026-11-30T16:00:00Z'),
  ];
  assert.equal(pickAsset(list, 'ios', /^ios-v\d/, 'remote-control.ipa')?.tag, 'ios-v0.4.2');
  assert.equal(pickAsset(list.slice(1), 'ios', /^ios-v\d/, 'remote-control.ipa')?.tag, 'ios-v0.4.1');
});

test('fromApi matches the 2026-12-01 (v0.5.7) snapshot and falls back per platform', () => {
  const rel = fromApi(RELEASES, 37, '2026-12-01T08:00:00Z');
  assert.deepEqual(rel.windows, FALLBACK.windows);
  assert.deepEqual(rel.android, FALLBACK.android);
  assert.deepEqual(rel.ios, FALLBACK.ios);
  assert.equal(rel.stars, 37);
  assert.equal(rel.builtAt, '2026-12-01T08:00:00Z');
  assert.ok(rel.fetchedAt);

  const partial = fromApi([], null);
  assert.deepEqual(partial.windows, FALLBACK.windows);
  assert.equal(pickAll([]).ios, null);
});

test('FALLBACK carries the real SHA-256 values and no hard-coded star count', () => {
  assert.equal(FALLBACK.windows.sha256, EXE_SHA);
  assert.equal(FALLBACK.android.sha256, APK_SHA);
  assert.equal(FALLBACK.ios.sha256, IPA_SHA);
  assert.equal(FALLBACK.stars, null);
  assert.equal(FALLBACK.fetchedAt, null);
  assert.equal(FALLBACK.ios.url, `${gh}/ios-v0.4.2/remote-control.ipa`);
  assert.equal(FALLBACK.windows.tag, 'v0.5.7');
  assert.equal(FALLBACK.android.tag, 'v0.5.7');
  assert.equal(FALLBACK.windows.size, 23_209_472);
  assert.equal(FALLBACK.android.size, 7_414_956);
  assert.equal(FALLBACK.windows.cnbUrl, 'https://cnb.cool/peteroooooooo/remote-control/-/releases/download/v0.5.7/remote-control.exe');
  assert.equal(FALLBACK.android.cnbUrl, 'https://cnb.cool/peteroooooooo/remote-control/-/releases/download/v0.5.7/remote-control.apk');
});

test('parseManifest validates latest.json', () => {
  const m = parseManifest({
    version: '0.5.7', sha256: EXE_SHA, notes: '', urls: [], sig: 'x',
    android: { code: 5007, sha256: APK_SHA, size: 7_414_956, urls: [] },
  });
  assert.deepEqual(m, { version: '0.5.7', sha256: EXE_SHA, android: { sha256: APK_SHA, size: 7_414_956 } });
  assert.equal(parseManifest({ version: '0.5.7', sha256: 'nothex' }), null);
  assert.equal(parseManifest(null), null);
  assert.equal(parseManifest('text'), null);
});

test('crossCheck fills a missing digest from the manifest of the same version', () => {
  const noDigest = { ...FALLBACK, windows: { ...FALLBACK.windows, sha256: null } };
  const out = crossCheck(noDigest, { version: '0.5.7', sha256: EXE_SHA });
  assert.equal(out.windows.sha256, EXE_SHA);
  const other = crossCheck(noDigest, { version: '0.5.6', sha256: OLD_EXE_SHA });
  assert.equal(other.windows.sha256, null);
  assert.equal(crossCheck(FALLBACK, null), FALLBACK);
});

test('getReleases returns the snapshot offline', async () => {
  process.env.RC_OFFLINE = '1';
  const rel = await getReleases();
  assert.deepEqual(rel.windows, FALLBACK.windows);
  assert.equal(rel.fetchedAt, null);
  assert.notEqual(rel.builtAt, FALLBACK.builtAt);
  delete process.env.RC_OFFLINE;
});

test('srcUrl links a file at a tag', () => {
  assert.equal(
    srcUrl('crates/rc-proto/src/select.rs'),
    'https://github.com/Peteroooooooo/remote-control/blob/v0.5.7/crates/rc-proto/src/select.rs',
  );
  assert.equal(srcUrl('/apps/rc-ios/README.md', 'ios-v0.4.2'), 'https://github.com/Peteroooooooo/remote-control/blob/ios-v0.4.2/apps/rc-ios/README.md');
});

// OS detection: the inline head script and classifyOS() must agree.
const UA = {
  win: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  android: 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36',
  iphone: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1',
  ipadDesktop: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15',
  linux: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  cros: 'Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
};
const OS_CASES: Array<{ platform: string; ua: string; touch: number; os: string }> = [
  { platform: 'Windows', ua: UA.win, touch: 0, os: 'windows' },
  { platform: 'Windows', ua: UA.win, touch: 10, os: 'windows' },
  { platform: '', ua: UA.win, touch: 0, os: 'windows' },
  { platform: 'Android', ua: UA.android, touch: 5, os: 'android' },
  { platform: '', ua: UA.android, touch: 5, os: 'android' },
  { platform: '', ua: UA.iphone, touch: 5, os: 'ios' },
  { platform: '', ua: UA.ipadDesktop, touch: 5, os: 'ios' },
  { platform: '', ua: UA.ipadDesktop, touch: 0, os: 'other' }, // a real Mac
  { platform: 'macOS', ua: UA.ipadDesktop, touch: 0, os: 'other' },
  { platform: 'Linux', ua: UA.linux, touch: 0, os: 'other' },
  { platform: 'Chrome OS', ua: UA.cros, touch: 0, os: 'other' },
  { platform: '', ua: '', touch: 0, os: 'other' },
];

function runInline(platform: string, ua: string, touch: number, reduce: boolean) {
  const classes = new Set(['no-js']);
  const dataset: Record<string, string> = {};
  const root = {
    classList: {
      add: (c: string) => classes.add(c),
      remove: (c: string) => classes.delete(c),
    },
    dataset,
  };
  const navigator = {
    userAgent: ua,
    maxTouchPoints: touch,
    ...(platform ? { userAgentData: { platform } } : {}),
  };
  runInNewContext(OS_INLINE_SCRIPT, {
    document: { documentElement: root },
    navigator,
    matchMedia: () => ({ matches: reduce }),
    setTimeout: () => 0,
  });
  return { classes, dataset };
}

test('classifyOS maps platforms to the four CTA variants', () => {
  for (const c of OS_CASES) assert.equal(classifyOS(c.platform, c.ua, c.touch), c.os, JSON.stringify(c));
});

test('inline head script agrees with classifyOS and stays within 0.7 KB', () => {
  assert.ok(new TextEncoder().encode(OS_INLINE_SCRIPT).length <= 700, `${OS_INLINE_SCRIPT.length} bytes`);
  for (const c of OS_CASES) {
    const { classes, dataset } = runInline(c.platform, c.ua, c.touch, false);
    assert.equal(dataset.os, c.os, JSON.stringify(c));
    assert.ok(classes.has('js') && !classes.has('no-js'));
    assert.equal(dataset.motion, undefined);
  }
  assert.equal(runInline('Windows', UA.win, 0, true).dataset.motion, 'reduce');
});
