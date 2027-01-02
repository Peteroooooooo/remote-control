// Release metadata for download buttons, cards and the footer stamp (DESIGN.md 4.2).
//
// Build time: `getReleases()` queries the GitHub API once per build and falls back to the
// 2026-12-01 snapshot below when offline or rate-limited, so the static HTML always has working
// links. Run time: `src/lib/release-client.ts` refreshes the visible labels from the same API.
// Pure module: no DOM access, and no top-level side effects beyond constants.

export const REPO = 'Peteroooooooo/remote-control';
export const REPO_URL = `https://github.com/${REPO}`;
export const RELEASES_URL = `${REPO_URL}/releases`;
export const ISSUES_URL = `${REPO_URL}/issues`;
export const CNB_REPO_URL = 'https://cnb.cool/peteroooooooo/remote-control';
export const CNB_RELEASES_URL = `${CNB_REPO_URL}/-/releases`;
/** Upstream's hosted copy of the lobby demo (the site links its own copy via demoPath()). */
export const DEMO_URL = 'https://peteroooooooo.github.io/remote-control/';
export const RELAY_IMAGE = 'ghcr.io/peteroooooooo/rc-relay:latest';

export type Platform = 'windows' | 'android' | 'ios';
export const PLATFORMS: readonly Platform[] = ['windows', 'android', 'ios'];

export interface Asset {
  platform: Platform;
  name: string;
  size: number; // bytes
  url: string;
  version: string; // without leading "v" / "ios-v"
  tag: string;
  publishedAt: string; // ISO timestamp
  prerelease: boolean;
  sha256: string | null; // from the GitHub asset `digest` ("sha256:…"), cross-checked with latest.json
  cnbUrl: string | null; // windows and android only
}

export interface Releases {
  windows: Asset;
  android: Asset;
  ios: Asset;
  stars: number | null; // null = unknown; render the badge without a count
  fetchedAt: string | null; // null = snapshot below, not live API data
  builtAt: string; // ISO time of the build
}

export interface Manifest {
  version: string;
  sha256: string;
  android?: { sha256: string; size: number };
}

/** Direct download from the CNB mirror (国内镜像). */
export function cnbUrl(tag: string, name: string): string {
  return `${CNB_RELEASES_URL}/download/${tag}/${name}`;
}

const ghDownload = (tag: string, name: string) => `${REPO_URL}/releases/download/${tag}/${name}`;

// Snapshot read from the GitHub Releases API on 2026-12-01 after the v0.5.7 release (facts.md
// section 4 and P5).
export const FALLBACK: Releases = {
  windows: {
    platform: 'windows',
    name: 'remote-control.exe',
    size: 23_209_472,
    url: ghDownload('v0.5.7', 'remote-control.exe'),
    version: '0.5.7',
    tag: 'v0.5.7',
    publishedAt: '2026-12-01T10:06:28Z',
    prerelease: false,
    sha256: '360e9deef955f8f394e30a0b112f86dc95f131cdd8b2a22bcede97b6a414cdcd',
    cnbUrl: cnbUrl('v0.5.7', 'remote-control.exe'),
  },
  android: {
    platform: 'android',
    name: 'remote-control.apk',
    size: 7_414_956,
    url: ghDownload('v0.5.7', 'remote-control.apk'),
    version: '0.5.7',
    tag: 'v0.5.7',
    publishedAt: '2026-12-01T10:06:28Z',
    prerelease: false,
    sha256: '1ce001c8fa24ecef53fba82c56df6927ec7beb6dac9bbe7d0537ff9092d2db19',
    cnbUrl: cnbUrl('v0.5.7', 'remote-control.apk'),
  },
  ios: {
    platform: 'ios',
    name: 'remote-control.ipa',
    size: 5_599_337,
    url: ghDownload('ios-v0.4.2', 'remote-control.ipa'),
    version: '0.4.2',
    tag: 'ios-v0.4.2',
    publishedAt: '2026-11-30T15:48:13Z',
    prerelease: true,
    sha256: 'df4cb86b77c69735bb1677d9bdc518dab3684191e584198155a1ce343940c329',
    cnbUrl: null, // no IPA on CNB
  },
  stars: null, // volatile; only shown when read live
  fetchedAt: null,
  builtAt: '2026-12-01T10:06:28Z',
};

export interface GhAsset {
  name: string;
  size: number;
  browser_download_url: string;
  digest?: string | null;
}
export interface GhRelease {
  tag_name: string;
  draft: boolean;
  prerelease: boolean;
  published_at: string;
  assets: GhAsset[];
}

const HEX64 = /^[0-9a-f]{64}$/;

/** "sha256:<64 hex>" -> lower-case hex, anything else -> null. */
export function parseDigest(digest: string | null | undefined): string | null {
  const m = /^sha256:([0-9a-fA-F]{64})$/.exec(digest ?? '');
  return m ? m[1].toLowerCase() : null;
}

/** Numeric version parts of a tag: 'ios-v0.4.10' -> [0, 4, 10]. */
function versionParts(tag: string): number[] {
  return (tag.replace(/^(ios-|android-)?v/, '').match(/\d+/g) ?? []).map(Number);
}

/** Descending by version number; publish time only breaks ties. */
export function compareTags(a: GhRelease, b: GhRelease): number {
  const va = versionParts(a.tag_name);
  const vb = versionParts(b.tag_name);
  for (let i = 0; i < Math.max(va.length, vb.length); i++) {
    const d = (vb[i] ?? 0) - (va[i] ?? 0);
    if (d) return d;
  }
  return Date.parse(b.published_at) - Date.parse(a.published_at);
}

/**
 * Pick the highest-versioned non-draft release whose tag matches `tagRe` and that ships
 * `assetName`. Sorted by version, not publish time: upstream re-published ios-v0.4.1 and
 * ios-v0.4.0 minutes after ios-v0.4.2 on 2026-11-30.
 */
export function pickAsset(
  releases: readonly GhRelease[],
  platform: Platform,
  tagRe: RegExp,
  assetName: string,
): Asset | null {
  const sorted = releases.filter((r) => !r.draft && tagRe.test(r.tag_name)).sort(compareTags);
  for (const r of sorted) {
    const a = r.assets.find((x) => x.name === assetName);
    if (!a) continue;
    return {
      platform,
      name: a.name,
      size: a.size,
      url: a.browser_download_url,
      version: r.tag_name.replace(/^(ios-|android-)?v/, ''),
      tag: r.tag_name,
      publishedAt: r.published_at,
      prerelease: r.prerelease,
      sha256: parseDigest(a.digest),
      // CNB mirrors the main v* releases (latest.json lists it first); no IPA there.
      cnbUrl: platform !== 'ios' && /^v\d/.test(r.tag_name) ? cnbUrl(r.tag_name, a.name) : null,
    };
  }
  return null;
}

/** Newest asset per platform, or null where the API list has none. */
export function pickAll(releases: readonly GhRelease[]): Record<Platform, Asset | null> {
  return {
    windows: pickAsset(releases, 'windows', /^v\d/, 'remote-control.exe'),
    // Android APKs ship with the main releases (v*) and the older android-v* line.
    android: pickAsset(releases, 'android', /^(android-)?v\d/, 'remote-control.apk'),
    ios: pickAsset(releases, 'ios', /^ios-v\d/, 'remote-control.ipa'),
  };
}

export function fromApi(
  releases: readonly GhRelease[],
  stars: number | null,
  builtAt: string = new Date().toISOString(),
): Releases {
  const picked = pickAll(releases);
  return {
    windows: picked.windows ?? FALLBACK.windows,
    android: picked.android ?? FALLBACK.android,
    ios: picked.ios ?? FALLBACK.ios,
    stars,
    fetchedAt: new Date().toISOString(),
    builtAt,
  };
}

/** Validate a parsed latest.json; returns null unless version and sha256 look right. */
export function parseManifest(json: unknown): Manifest | null {
  if (!json || typeof json !== 'object') return null;
  const j = json as Record<string, unknown>;
  if (typeof j.version !== 'string' || typeof j.sha256 !== 'string') return null;
  const sha256 = j.sha256.toLowerCase();
  if (!HEX64.test(sha256)) return null;
  const out: Manifest = { version: j.version.replace(/^v/, ''), sha256 };
  const a = j.android as Record<string, unknown> | undefined;
  if (a && typeof a === 'object' && typeof a.sha256 === 'string' && typeof a.size === 'number') {
    const asha = a.sha256.toLowerCase();
    if (HEX64.test(asha)) out.android = { sha256: asha, size: a.size };
  }
  return out;
}

/** Fill a missing digest from latest.json and warn when the two disagree. */
export function crossCheck(rel: Releases, manifest: Manifest | null): Releases {
  if (!manifest) return rel;
  const check = (asset: Asset, sha: string | undefined): Asset => {
    if (!sha || asset.version !== manifest.version) return asset;
    if (asset.sha256 === null) return { ...asset, sha256: sha };
    if (asset.sha256 !== sha) {
      console.warn(`[release] ${asset.name} ${asset.tag}: GitHub digest ${asset.sha256} != latest.json ${sha}`);
    }
    return asset;
  };
  return {
    ...rel,
    windows: check(rel.windows, manifest.sha256),
    android: check(rel.android, manifest.android?.sha256),
  };
}

function env(name: string): string | undefined {
  return (globalThis as { process?: { env?: Record<string, string | undefined> } }).process?.env?.[name];
}

const TIMEOUT_MS = 6000;
const MANIFEST_URLS = [cnbUrl('latest', 'latest.json'), `${RELEASES_URL}/latest/download/latest.json`];

let manifestCache: Promise<Manifest | null> | null = null;

/** Build time: latest.json from CNB and GitHub in parallel, first valid JSON wins. */
export function getManifest(): Promise<Manifest | null> {
  if (env('RC_OFFLINE') === '1') return Promise.resolve(null);
  manifestCache ??= Promise.any(
    MANIFEST_URLS.map(async (url) => {
      const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) });
      if (!res.ok) throw new Error(`${url} -> ${res.status}`);
      const m = parseManifest(await res.json());
      if (!m) throw new Error(`${url}: invalid manifest`);
      return m;
    }),
  ).catch(() => {
    console.warn('[release] latest.json unavailable from CNB and GitHub');
    return null;
  });
  return manifestCache;
}

let releasesCache: Promise<Releases> | null = null;

/** Build-time release lookup with a 6 s timeout; RC_OFFLINE=1 or any failure -> FALLBACK. */
export function getReleases(): Promise<Releases> {
  const builtAt = new Date().toISOString();
  if (env('RC_OFFLINE') === '1') return Promise.resolve({ ...FALLBACK, builtAt });
  releasesCache ??= (async () => {
    const headers: Record<string, string> = { Accept: 'application/vnd.github+json' };
    const token = env('GITHUB_TOKEN');
    if (token) headers.Authorization = `Bearer ${token}`;
    const get = async (url: string): Promise<unknown> => {
      const res = await fetch(url, { headers, signal: AbortSignal.timeout(TIMEOUT_MS) });
      if (!res.ok) throw new Error(`${url} -> ${res.status}`);
      return res.json();
    };
    try {
      const [rels, repo, manifest] = await Promise.all([
        get(`https://api.github.com/repos/${REPO}/releases?per_page=40`) as Promise<GhRelease[]>,
        (get(`https://api.github.com/repos/${REPO}`) as Promise<{ stargazers_count?: number }>).catch(() => null),
        getManifest(),
      ]);
      const stars = typeof repo?.stargazers_count === 'number' ? repo.stargazers_count : null;
      return crossCheck(fromApi(rels, stars, builtAt), manifest);
    } catch (err) {
      console.warn(`[release] GitHub API unavailable, using the 2026-12-01 snapshot: ${(err as Error).message}`);
      return { ...FALLBACK, builtAt };
    }
  })();
  return releasesCache;
}

/** "20.8 MB" / "5.4 MB" (decimal megabytes with one decimal, like GitHub shows). */
export function formatSize(bytes: number): string {
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** "2026-11-29" from an ISO timestamp (UTC date). */
export function formatDate(iso: string): string {
  return iso.slice(0, 10);
}

/** '7e97c9e9…f091e0f': first 8 and last 7 hex digits. */
export function shortHash(hex: string): string {
  return hex.length <= 16 ? hex : `${hex.slice(0, 8)}…${hex.slice(-7)}`;
}
