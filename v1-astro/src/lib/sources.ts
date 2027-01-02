// Source links for SourceChip and the replay string check (DESIGN.md 4.7). Pure module.

import { REPO_URL } from './release.ts';

/** Tag of the current Windows + Android release; source numbers on the site are read here. */
export const SOURCE_TAG = 'v0.5.7';
/** Tag the released iOS IPA is built from. */
export const IOS_TAG = 'ios-v0.4.2';

/** https://github.com/Peteroooooooo/remote-control/blob/{tag}/{file} */
export function srcUrl(file: string, tag: string = SOURCE_TAG): string {
  return `${REPO_URL}/blob/${tag}/${file.replace(/^\/+/, '')}`;
}

/**
 * A string the site shows as app output. `source` must be a substring of `file` at `tag`
 * (checked by scripts/check-replay-strings.mjs after unescaping Rust string escapes).
 */
export interface AppString {
  shown: string;
  source: string;
  file: string;
  tag?: string;
}
