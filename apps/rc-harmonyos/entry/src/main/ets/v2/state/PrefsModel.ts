import {
  AppLanguage,
  appLanguageFromPref,
  FeedbackPrefs,
  QualityPrefs,
  ThemeMode,
  themeModeFromPref,
} from '../model/Models';
import { preservedPrefsFields } from './EasyTierPrefs';
import { KBM_DEFAULT_PROFILE_ID } from '../input/VirtualKbmModels';

/** Cold-boot preferences store and key shared with EntryAbility.ets. */
export const PREFS_STORE_NAME: string = 'rc_app_prefs';
export const PREFS_KEY_JSON: string = 'prefs_json';

export const SETTINGS_PREFS_STORE: string = 'rc_settings';
export const QUALITY_PREFS_STORE: string = 'rc_quality_prefs';
export const FEEDBACK_PREFS_STORE: string = FeedbackPrefs.PREFS_NAME;
export const HOST_MAC_PREFIX: string = 'host_mac_';
export const MAX_DEVICE_NAME_LEN: number = 32;

const VALID_RES_PRESETS: ReadonlyArray<number> = [0, 1, 1440, 1080, 720];
const VALID_FPS_PRESETS: ReadonlyArray<number> = [0, 15, 30, 60, 90, 120, 144];
const VALID_MBPS_PRESETS: ReadonlyArray<number> = [0, 2, 5, 10, 20, 40, 80];

export function deviceQualityPrefix(deviceId: string): string {
  return `dev_${deviceId.trim()}_`;
}

export function sanitizeQualityPrefs(
  rawRes: number,
  rawFps: number,
  rawMbps: number,
  relayOnly: boolean,
  relayTcp: boolean,
  showStatsHud: boolean,
): QualityPrefs {
  const resPreset: number = VALID_RES_PRESETS.indexOf(rawRes) >= 0 ? rawRes : 0;
  const fpsPreset: number = VALID_FPS_PRESETS.indexOf(rawFps) >= 0 ? rawFps : 0;
  const mbpsPreset: number = VALID_MBPS_PRESETS.indexOf(rawMbps) >= 0 ? rawMbps : 0;
  return new QualityPrefs({
    resPreset,
    fpsPreset,
    mbpsPreset,
    relayOnly,
    relayTcp,
    showStatsHud,
  });
}

export interface AppPrefsSnapshotInit {
  themeMode?: ThemeMode;
  language?: AppLanguage;
  deviceName?: string;
  virtualKbmActiveProfileId?: string;
  virtualKbmRiskNoticeAcknowledged?: boolean;
}

export class AppPrefsSnapshot {
  readonly themeMode: ThemeMode;
  readonly language: AppLanguage;
  readonly deviceName: string;
  readonly virtualKbmActiveProfileId: string;
  readonly virtualKbmRiskNoticeAcknowledged: boolean;

  constructor(init?: AppPrefsSnapshotInit) {
    this.themeMode = init?.themeMode ?? ThemeMode.System;
    this.language = init?.language ?? AppLanguage.System;
    this.deviceName = init?.deviceName ?? '';
    this.virtualKbmActiveProfileId = init?.virtualKbmActiveProfileId ?? KBM_DEFAULT_PROFILE_ID;
    this.virtualKbmRiskNoticeAcknowledged = init?.virtualKbmRiskNoticeAcknowledged ?? false;
  }

  copy(patch: AppPrefsSnapshotInit): AppPrefsSnapshot {
    return new AppPrefsSnapshot({
      themeMode: patch.themeMode ?? this.themeMode,
      language: patch.language ?? this.language,
      deviceName: patch.deviceName ?? this.deviceName,
      virtualKbmActiveProfileId: patch.virtualKbmActiveProfileId ?? this.virtualKbmActiveProfileId,
      virtualKbmRiskNoticeAcknowledged: patch.virtualKbmRiskNoticeAcknowledged ?? this.virtualKbmRiskNoticeAcknowledged,
    });
  }
}

export interface ParsedPrefsPayload {
  readonly snapshot: AppPrefsSnapshot;
  readonly rawFields: Map<string, Object>;
  readonly legacyEasyTierCode?: string;
}

function readStringField(obj: Record<string, Object>, key: string, fallback: string): string {
  const val: Object | undefined = obj[key];
  return typeof val === 'string' ? val as string : fallback;
}

function readBoolField(obj: Record<string, Object>, key: string, fallback: boolean): boolean {
  const val: Object | undefined = obj[key];
  return typeof val === 'boolean' ? val as boolean : fallback;
}

/**
 * Parses `prefs_json` from `rc_app_prefs`, keeping EntryAbility's `themeMode` and `language`
 * schema intact and preserving any unrecognized keys for non-destructive re-serialization.
 */
export function parsePrefsJson(raw: string): ParsedPrefsPayload {
  const defaults: AppPrefsSnapshot = new AppPrefsSnapshot();
  const rawFields: Map<string, Object> = new Map<string, Object>();
  if (raw.length === 0) {
    return { snapshot: defaults, rawFields };
  }
  try {
    const parsed: Object = JSON.parse(raw) as Object;
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return { snapshot: defaults, rawFields };
    }
    const obj: Record<string, Object> = parsed as Record<string, Object>;
    const keys: string[] = Object.keys(obj);
    for (let i = 0; i < keys.length; i++) {
      const k: string = keys[i];
      if (k !== 'easyTierCode') {
        rawFields.set(k, obj[k]);
      }
    }
    const snapshot: AppPrefsSnapshot = new AppPrefsSnapshot({
      themeMode: themeModeFromPref(typeof obj['themeMode'] === 'string' ? obj['themeMode'] as string : null),
      language: appLanguageFromPref(typeof obj['language'] === 'string' ? obj['language'] as string : null),
      deviceName: readStringField(obj, 'deviceName', defaults.deviceName),
      virtualKbmActiveProfileId: readStringField(
        obj,
        'virtualKbmActiveProfileId',
        defaults.virtualKbmActiveProfileId,
      ),
      virtualKbmRiskNoticeAcknowledged: readBoolField(
        obj,
        'virtualKbmRiskNoticeAcknowledged',
        defaults.virtualKbmRiskNoticeAcknowledged,
      ),
    });
    const legacyEasyTierCode = obj['easyTierCode'];
    return { snapshot, rawFields, legacyEasyTierCode: typeof legacyEasyTierCode === 'string' ? legacyEasyTierCode : undefined };
  } catch {
    return { snapshot: defaults, rawFields };
  }
}

/**
 * Serializes `AppPrefsSnapshot` into `prefs_json`, preserving any extra fields
 * previously present in the store so EntryAbility or sibling modules are never clobbered.
 */
export function serializePrefsJson(
  snapshot: AppPrefsSnapshot,
  preservedFields?: ReadonlyMap<string, Object>,
  legacyEasyTierCode?: string,
): string {
  const out = preservedPrefsFields(preservedFields, legacyEasyTierCode);
  out['themeMode'] = snapshot.themeMode;
  out['language'] = snapshot.language;
  out['deviceName'] = snapshot.deviceName;
  out['virtualKbmActiveProfileId'] = snapshot.virtualKbmActiveProfileId;
  out['virtualKbmRiskNoticeAcknowledged'] = snapshot.virtualKbmRiskNoticeAcknowledged;
  return JSON.stringify(out);
}
