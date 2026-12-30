export type UpdateChannel = 'prerelease' | 'stable';

export type UpToDateVariant = 'onPrereleaseNoNewerStable' | 'stable' | 'prerelease' | 'latest';

export interface UpdateCandidate {
  readonly version: string;
  readonly code: number;
  readonly notes: string;
  readonly downloadUrl: string;
  readonly isPrerelease: boolean;
}

export function isPrereleaseVersion(version: string): boolean {
  const stripped: string = version.trim().replace(/^v/i, '').split('+')[0];
  return stripped.includes('-');
}

export function compareSemver(a: string, b: string): number {
  const stripA: string = a.trim().replace(/^v/i, '').split('+')[0];
  const stripB: string = b.trim().replace(/^v/i, '').split('+')[0];
  const dashA: number = stripA.indexOf('-');
  const dashB: number = stripB.indexOf('-');
  const coreA: string[] = (dashA >= 0 ? stripA.slice(0, dashA) : stripA).split('.');
  const coreB: string[] = (dashB >= 0 ? stripB.slice(0, dashB) : stripB).split('.');
  const len: number = Math.max(coreA.length, coreB.length);
  for (let i = 0; i < len; i++) {
    const na: number = i < coreA.length ? Number(coreA[i]) : 0;
    const nb: number = i < coreB.length ? Number(coreB[i]) : 0;
    const va: number = Number.isFinite(na) ? na : 0;
    const vb: number = Number.isFinite(nb) ? nb : 0;
    if (va !== vb) {
      return va > vb ? 1 : -1;
    }
  }
  const preA: string = dashA >= 0 ? stripA.slice(dashA + 1) : '';
  const preB: string = dashB >= 0 ? stripB.slice(dashB + 1) : '';
  if (preA.length === 0 && preB.length === 0) {
    return 0;
  }
  if (preA.length === 0) {
    return 1;
  }
  if (preB.length === 0) {
    return -1;
  }
  const idsA: string[] = preA.split('.');
  const idsB: string[] = preB.split('.');
  const preLen: number = Math.max(idsA.length, idsB.length);
  for (let i = 0; i < preLen; i++) {
    if (i >= idsA.length) {
      return -1;
    }
    if (i >= idsB.length) {
      return 1;
    }
    const numA: boolean = /^\d+$/.test(idsA[i]);
    const numB: boolean = /^\d+$/.test(idsB[i]);
    if (numA && numB) {
      const va: number = Number(idsA[i]);
      const vb: number = Number(idsB[i]);
      if (va !== vb) {
        return va > vb ? 1 : -1;
      }
    } else if (numA !== numB) {
      return numA ? -1 : 1;
    } else if (idsA[i] !== idsB[i]) {
      return idsA[i] > idsB[i] ? 1 : -1;
    }
  }
  return 0;
}

export function parseUpdateManifest(rawJson: string): UpdateCandidate | null {
  let parsed: Object;
  try {
    parsed = JSON.parse(rawJson) as Object;
  } catch {
    return null;
  }
  if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
    return null;
  }
  const root = parsed as Record<string, Object>;
  const sectionRaw = root['harmonyos'] ?? root['ohos'] ?? root['android'] ?? root;
  const section = (sectionRaw !== null && typeof sectionRaw === 'object' && !Array.isArray(sectionRaw))
    ? sectionRaw as Record<string, Object>
    : root;
  const rawVer = typeof section['version'] === 'string'
    ? section['version'] as string
    : (typeof root['version'] === 'string' ? root['version'] as string : '');
  const cleanVer = rawVer.trim().replace(/^v/i, '');
  if (cleanVer.length === 0) {
    return null;
  }
  const code = typeof section['code'] === 'number' ? section['code'] as number : 0;
  const notes = typeof section['notes'] === 'string'
    ? section['notes'] as string
    : (typeof root['notes'] === 'string' ? root['notes'] as string : '');
  const downloadUrl = typeof section['url'] === 'string'
    ? section['url'] as string
    : (typeof section['download_url'] === 'string'
      ? section['download_url'] as string
      : (typeof root['url'] === 'string' ? root['url'] as string : ''));
  return {
    version: cleanVer,
    code,
    notes,
    downloadUrl,
    isPrerelease: isPrereleaseVersion(cleanVer),
  };
}

export function compareUpdateCandidates(a: UpdateCandidate, b: UpdateCandidate): number {
  const cmp: number = compareSemver(a.version, b.version);
  if (cmp !== 0) {
    return cmp;
  }
  if (a.code !== b.code) {
    return a.code > b.code ? 1 : -1;
  }
  return 0;
}

export function isCandidateNewer(
  candidate: UpdateCandidate,
  currentVersion: string,
  currentCode: number,
): boolean {
  const cmp: number = compareSemver(candidate.version, currentVersion);
  if (cmp !== 0) {
    return cmp > 0;
  }
  return candidate.code > 0 && candidate.code > currentCode;
}

export function selectBestUpdateCandidate(
  candidates: ReadonlyArray<UpdateCandidate | null>,
  channel: UpdateChannel,
  currentVersion: string,
  currentCode: number,
): UpdateCandidate | null {
  let best: UpdateCandidate | null = null;
  for (let i = 0; i < candidates.length; i++) {
    const candidate: UpdateCandidate | null = candidates[i];
    if (candidate === null) {
      continue;
    }
    if (channel === 'stable' && candidate.isPrerelease) {
      continue;
    }
    if (best === null || compareUpdateCandidates(candidate, best) > 0) {
      best = candidate;
    }
  }
  if (best === null || !isCandidateNewer(best, currentVersion, currentCode)) {
    return null;
  }
  return best;
}

export function resolveUpToDateVariant(
  checkedChannel: UpdateChannel,
  currentVersion: string,
): UpToDateVariant {
  const currentIsPre: boolean = isPrereleaseVersion(currentVersion);
  if (checkedChannel === 'stable') {
    return currentIsPre ? 'onPrereleaseNoNewerStable' : 'stable';
  }
  return currentIsPre ? 'prerelease' : 'latest';
}
