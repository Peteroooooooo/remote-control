import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  compareSemver,
  isPrereleaseVersion,
  parseUpdateManifest,
  resolveUpToDateVariant,
  selectBestUpdateCandidate,
  type UpdateCandidate,
} from '../../entry/src/main/ets/v2/update/UpdateLogic.ts';

function makeCandidate(version: string, code: number = 0): UpdateCandidate {
  return {
    version,
    code,
    notes: `notes-${version}`,
    downloadUrl: `https://example.com/${version}.hap`,
    isPrerelease: isPrereleaseVersion(version),
  };
}

describe('update/UpdateLogicTest', () => {
  it('detects prerelease versions per SemVer spec', () => {
    assert.equal(isPrereleaseVersion('1.2.3'), false);
    assert.equal(isPrereleaseVersion('v1.2.3'), false);
    assert.equal(isPrereleaseVersion('v1.2.3+build-42'), false);
    assert.equal(isPrereleaseVersion('1.2.3-rc.1'), true);
    assert.equal(isPrereleaseVersion('v1.2.3-beta.2+meta'), true);
    assert.equal(isPrereleaseVersion('  V2.0.0-alpha  '), true);
  });

  it('compares SemVer including prerelease precedence', () => {
    assert.equal(compareSemver('1.2.0', '1.2.0-rc.1'), 1);
    assert.equal(compareSemver('1.2.0-rc.2', '1.2.0-rc.1'), 1);
    assert.equal(compareSemver('1.2.0-rc.10', '1.2.0-rc.2'), 1);
    assert.equal(compareSemver('1.3.0-alpha.1', '1.2.9'), 1);
    assert.equal(compareSemver('v1.2.0+abc', '1.2.0+def'), 0);
  });

  it('parses harmonyos/ohos/android/root manifest sections', () => {
    const pre = parseUpdateManifest(JSON.stringify({
      harmonyos: {
        version: 'v1.4.0-rc.1',
        code: 14001,
        notes: 'Preview release',
        url: 'https://example.com/pre.hap',
      },
    }));
    assert.ok(pre !== null);
    assert.equal(pre.version, '1.4.0-rc.1');
    assert.equal(pre.code, 14001);
    assert.equal(pre.isPrerelease, true);
    assert.equal(pre.downloadUrl, 'https://example.com/pre.hap');

    const fallback = parseUpdateManifest(JSON.stringify({
      version: '1.3.0',
      notes: 'Stable release',
      url: 'https://example.com/stable.hap',
    }));
    assert.ok(fallback !== null);
    assert.equal(fallback.version, '1.3.0');
    assert.equal(fallback.isPrerelease, false);

    assert.equal(parseUpdateManifest('not-json'), null);
    assert.equal(parseUpdateManifest('{}'), null);
  });

  it('selects highest SemVer across stable and prerelease manifests on prerelease channel', () => {
    const stable = makeCandidate('1.3.0', 13000);
    const preNewer = makeCandidate('1.4.0-rc.1', 14000);
    const preOlder = makeCandidate('1.3.0-rc.2', 13002);

    const pickPre = selectBestUpdateCandidate([stable, preNewer], 'prerelease', '1.2.0', 12000);
    assert.equal(pickPre?.version, '1.4.0-rc.1');
    assert.equal(pickPre?.isPrerelease, true);

    const pickStable = selectBestUpdateCandidate([stable, preOlder], 'prerelease', '1.2.0', 12000);
    assert.equal(pickStable?.version, '1.3.0');
    assert.equal(pickStable?.isPrerelease, false);
  });

  it('skips prerelease candidates on stable channel', () => {
    const preOnly = makeCandidate('1.4.0-rc.1', 14000);
    assert.equal(selectBestUpdateCandidate([preOnly], 'stable', '1.2.0', 12000), null);

    const stableOlder = makeCandidate('1.2.0', 12000);
    assert.equal(selectBestUpdateCandidate([stableOlder], 'stable', '1.3.0-rc.1', 13000), null);

    const stableMatchingCore = makeCandidate('1.3.0', 13000);
    const upgraded = selectBestUpdateCandidate([stableMatchingCore], 'stable', '1.3.0-rc.1', 13000);
    assert.equal(upgraded?.version, '1.3.0');
    assert.equal(upgraded?.isPrerelease, false);
  });

  it('uses remote code tie-breaker only when SemVer is equal', () => {
    const sameVerHigherCode = makeCandidate('1.2.3', 124);
    const picked = selectBestUpdateCandidate([sameVerHigherCode], 'prerelease', '1.2.3', 123);
    assert.equal(picked?.code, 124);

    const olderVerHigherCode = makeCandidate('1.2.2', 999);
    assert.equal(selectBestUpdateCandidate([olderVerHigherCode], 'prerelease', '1.2.3', 123), null);
  });

  it('resolves all four UpToDate variants per spec', () => {
    assert.equal(resolveUpToDateVariant('stable', '1.3.0-rc.1'), 'onPrereleaseNoNewerStable');
    assert.equal(resolveUpToDateVariant('stable', '1.3.0'), 'stable');
    assert.equal(resolveUpToDateVariant('prerelease', '1.3.0-rc.1'), 'prerelease');
    assert.equal(resolveUpToDateVariant('prerelease', '1.3.0'), 'latest');
  });
});
