import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { RcNative } from '../nativebridge/RcNative';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { getActiveAbilityContext } from '../../entryability/EntryAbility';
import {
  AppLanguage,
  FeedbackPrefs,
  QualityPrefs,
  ThemeMode,
} from '../model/Models';
import {
  AppPrefsSnapshot,
  FEEDBACK_PREFS_STORE,
  HOST_MAC_PREFIX,
  MAX_DEVICE_NAME_LEN,
  ParsedPrefsPayload,
  parsePrefsJson,
  PREFS_KEY_JSON,
  PREFS_STORE_NAME,
  QUALITY_PREFS_STORE,
  serializePrefsJson,
  SETTINGS_PREFS_STORE,
} from './PrefsModel';
import type { EasyTierRecord, EasyTierStorage } from './EasyTierPrefs';
import type { AppPrefsSnapshotInit } from './PrefsModel';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'AppPrefs';

export function getPrefsStoreSync(context: common.Context, name: string): preferences.Preferences {
  return preferences.getPreferencesSync(context, { name });
}

/**
 * HarmonyOS preferences store for v2 state.
 * Preserves EntryAbility's cold-boot schema (`rc_app_prefs` / `prefs_json` with
 * `themeMode` and `language`) and merges updates without clobbering sibling fields.
 */
export type RpcObject = Record<string, Object | null>;

export function mobileRpc(command: RpcObject): RpcObject {
  return JSON.parse(RcNative.dispatchJson(JSON.stringify(command))) as RpcObject;
}

export class AppPrefsStore implements EasyTierStorage {
  private mainStore: preferences.Preferences | undefined = undefined;
  private feedbackStore: preferences.Preferences | undefined = undefined;
  private settingsStore: preferences.Preferences | undefined = undefined;

  private cached: AppPrefsSnapshot = new AppPrefsSnapshot();
  private mainWrites: Promise<void> = Promise.resolve();

  initSync(context?: common.UIAbilityContext): void {
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    try {
      this.mainStore = getPrefsStoreSync(ctx, PREFS_STORE_NAME);
      this.feedbackStore = getPrefsStoreSync(ctx, FEEDBACK_PREFS_STORE);
      this.settingsStore = getPrefsStoreSync(ctx, SETTINGS_PREFS_STORE);
      this.reloadMainFromStore();
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to initialize preferences stores synchronously.');
    }
  }

  private ensureMainStore(): preferences.Preferences | undefined {
    if (this.mainStore === undefined) {
      const ctx: common.UIAbilityContext | undefined = getActiveAbilityContext();
      if (ctx) {
        try {
          this.mainStore = getPrefsStoreSync(ctx, PREFS_STORE_NAME);
          this.reloadMainFromStore();
        } catch {
          return undefined;
        }
      }
    }
    return this.mainStore;
  }

  private ensureStore(
    current: preferences.Preferences | undefined,
    name: string,
    assign: (s: preferences.Preferences) => void,
  ): preferences.Preferences | undefined {
    if (current !== undefined) {
      return current;
    }
    const ctx: common.UIAbilityContext | undefined = getActiveAbilityContext();
    if (!ctx) {
      return undefined;
    }
    try {
      const s: preferences.Preferences = getPrefsStoreSync(ctx, name);
      assign(s);
      return s;
    } catch {
      return undefined;
    }
  }

  private reloadMainFromStore(): void {
    const store: preferences.Preferences | undefined = this.mainStore;
    if (!store) {
      return;
    }
    try {
      const raw: preferences.ValueType = store.getSync(PREFS_KEY_JSON, '');
      if (typeof raw === 'string' && raw.length > 0) {
        const parsed: ParsedPrefsPayload = parsePrefsJson(raw);
        this.cached = parsed.snapshot;
      }
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to read prefs_json.');
    }
  }

  private main(): preferences.Preferences {
    const store = this.ensureMainStore();
    if (!store) {
      throw new Error('Preferences unavailable');
    }
    return store;
  }

  readRoomPrefs(): EasyTierRecord {
    const raw = this.main().getSync(PREFS_KEY_JSON, '');
    const parsed = parsePrefsJson(raw as string);
    const value = parsed.rawFields.get('easyTierCodeEnc');
    if (value !== undefined && typeof value !== 'string') {
      throw new Error('Invalid EasyTier ciphertext');
    }
    return {
      encrypted: value === undefined ? '' : value as string,
      legacy: parsed.legacyEasyTierCode,
      enabled: parsed.rawFields.get('easyTierEnabled') === true,
    };
  }

  writeRoomPrefs(encrypted: string | undefined, enabled: boolean | undefined, removeLegacy: boolean): Promise<void> {
    const write = this.mainWrites.then(() => this.commitMain(encrypted, enabled, removeLegacy));
    this.mainWrites = write.catch(() => {});
    return write;
  }

  private async commitMain(encrypted: string | undefined, enabled: boolean | undefined, removeLegacy: boolean): Promise<void> {
    const store = this.main();
    const before = store.getSync(PREFS_KEY_JSON, '');
    const current = parsePrefsJson(before as string);
    if (encrypted !== undefined) {
      current.rawFields.set('easyTierCodeEnc', encrypted);
    }
    if (enabled !== undefined) {
      current.rawFields.set('easyTierEnabled', enabled);
    }
    const next = serializePrefsJson(this.cached, current.rawFields, removeLegacy ? undefined : current.legacyEasyTierCode);
    store.putSync(PREFS_KEY_JSON, next);
    try {
      await store.flush();
    } catch (err) {
      // A failed flush leaves putSync visible in memory. Do not let a later save commit it.
      store.putSync(PREFS_KEY_JSON, before);
      throw err as Error;
    }
  }

  private persistMain(): void {
    this.writeRoomPrefs(undefined, undefined, false).catch(() => {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to persist main preferences.');
    });
  }

  get(): AppPrefsSnapshot {
    return this.cached;
  }

  update(patch: AppPrefsSnapshotInit): AppPrefsSnapshot {
    this.cached = this.cached.copy(patch);
    this.persistMain();
    return this.cached;
  }

  setThemeMode(mode: ThemeMode): void {
    this.update({ themeMode: mode });
  }

  setAppLanguage(language: AppLanguage): void {
    this.update({ language });
  }

  migrateMobilePrefs(ctx: common.Context): void {
    const status = mobileRpc({ 'op': 'get_mobile_prefs' });
    if (status['ok'] !== true) { throw new Error(String(status['error'])); }
    if (status['migrated'] === true) { return; }
    const fields = parsePrefsJson(this.main().getSync(PREFS_KEY_JSON, '') as string).rawFields;
    const main: RpcObject = {};
    for (const key of ['touchMode', 'fullscreenOrientation', 'nativeMultiTouch', 'showStatsHud', 'clipboardSyncEnabled']) {
      const value = fields.get(key);
      if (typeof value === 'boolean' || typeof value === 'string') { main[key] = value; }
    }
    const oldQuality = getPrefsStoreSync(ctx, QUALITY_PREFS_STORE).getAllSync() as RpcObject;
    const quality: RpcObject = {};
    const peers: Set<string> = new Set<string>();
    for (const key of Object.keys(oldQuality)) {
      const m = /^dev_([0-9a-f]{64})_(res|fps|mbps|relay_only)$/.exec(key);
      if (m !== null) { peers.add(m[1]); quality[key] = oldQuality[key]; }
    }
    const onboarding = getPrefsStoreSync(ctx, 'rc_onboarding_v2');
    const guides: RpcObject = { 'force_replay': onboarding.getSync('force_replay', false) as boolean };
    for (const id of ['hub_fling_v2', 'fs_touch_v2', 'morph_kb_v2', 'gamepad_v2']) {
      guides['seen_' + id] = onboarding.getSync('seen_' + id, false) === true || onboarding.getSync(id, false) === true;
    }
    const values: RpcObject = { 'rc_app_prefs/prefs_json': main, 'rc_quality_prefs': quality, 'rc_onboarding_v2': guides };
    const result = mobileRpc({ 'op': 'migrate_mobile_prefs', 'source': 'harmonyos', 'peers': Array.from(peers), 'values': values });
    if (result['ok'] !== true) { throw new Error(String(result['error'])); }
  }

  setCustomName(name: string): void {
    const trimmed: string = name.trim().slice(0, MAX_DEVICE_NAME_LEN);
    this.update({ deviceName: trimmed });
  }

  setVirtualKbmActiveProfileId(profileId: string): void {
    this.update({ virtualKbmActiveProfileId: profileId });
  }

  setVirtualKbmRiskNoticeAcknowledged(acknowledged: boolean): void {
    this.update({ virtualKbmRiskNoticeAcknowledged: acknowledged });
  }

  loadFeedbackPrefs(): FeedbackPrefs {
    const store: preferences.Preferences | undefined = this.ensureStore(
      this.feedbackStore,
      FEEDBACK_PREFS_STORE,
      (s: preferences.Preferences): void => { this.feedbackStore = s; },
    );
    if (!store) {
      return new FeedbackPrefs();
    }
    return FeedbackPrefs.fromPrefReader(
      (key: string, defaultValue: boolean): boolean => {
        try {
          const val: preferences.ValueType = store.getSync(key, defaultValue);
          return typeof val === 'boolean' ? val : defaultValue;
        } catch {
          return defaultValue;
        }
      },
      (key: string): string | null | undefined => {
        try {
          const val: preferences.ValueType = store.getSync(key, '');
          return typeof val === 'string' && val.length > 0 ? val : null;
        } catch {
          return null;
        }
      },
    );
  }

  saveFeedbackPrefs(prefs: FeedbackPrefs): void {
    const store: preferences.Preferences | undefined = this.ensureStore(
      this.feedbackStore,
      FEEDBACK_PREFS_STORE,
      (s: preferences.Preferences): void => { this.feedbackStore = s; },
    );
    if (!store) {
      return;
    }
    try {
      store.putSync(FeedbackPrefs.KEY_TRACKPAD_RIPPLE, prefs.trackpadRipple);
      store.putSync(FeedbackPrefs.KEY_TRACKPAD_HOLD_RING, prefs.trackpadHoldRing);
      store.putSync(FeedbackPrefs.KEY_TRACKPAD_HAPTIC, prefs.trackpadHaptic);
      store.putSync(FeedbackPrefs.KEY_DIRECT_RIPPLE, prefs.directRipple);
      store.putSync(FeedbackPrefs.KEY_DIRECT_HOLD_RING, prefs.directHoldRing);
      store.putSync(FeedbackPrefs.KEY_DIRECT_HAPTIC, prefs.directHaptic);
      store.putSync(FeedbackPrefs.KEY_NATIVE_TOUCH_HAPTIC, prefs.nativeTouchHaptic);
      store.putSync(FeedbackPrefs.KEY_KEYBOARD_WHEEL_HAPTIC, prefs.keyboardWheelHaptic);
      store.putSync(FeedbackPrefs.KEY_UI_HAPTIC, prefs.uiHaptic);
      store.putSync(FeedbackPrefs.KEY_SHOW_SCROLL_WHEEL, prefs.showScrollWheel);
      store.putSync(FeedbackPrefs.KEY_SHOW_PAN_WHEEL, prefs.showPanWheel);
      store.putSync(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME, prefs.threeFingerAutoIme);
      store.putSync(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME, prefs.tapTextAutoIme);
      store.putSync(FeedbackPrefs.KEY_CAPSULE_SIZE, prefs.capsuleSize);
      store.putSync(FeedbackPrefs.KEY_GLASS_TRANSLUCENCY, String(prefs.glassTranslucency));
      store.putSync(FeedbackPrefs.KEY_GLASS_BLUR, String(prefs.glassBlur));
      store.flush().catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to flush feedback preferences.');
      });
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to save feedback preferences.');
    }
  }

  loadDeviceQualityPrefs(deviceId: string | null, showStatsHud: boolean): QualityPrefs {
    const result = mobileRpc({ 'op': 'get_mobile_stream', 'peer': deviceId });
    if (result['ok'] !== true) { throw new Error(String(result['error'])); }
    const s = result['stream'] as RpcObject;
    return new QualityPrefs({ resPreset: s['res'] as number, fpsPreset: s['fps'] as number,
      mbpsPreset: s['mbps'] as number, relayOnly: s['relay_only'] as boolean, relayTcp: s['relay_tcp'] as boolean, showStatsHud });
  }

  loadHostMac(deviceId: string): boolean {
    const store: preferences.Preferences | undefined = this.ensureStore(
      this.settingsStore,
      SETTINGS_PREFS_STORE,
      (s: preferences.Preferences): void => { this.settingsStore = s; },
    );
    if (!store) {
      return false;
    }
    try {
      const val: preferences.ValueType = store.getSync(`${HOST_MAC_PREFIX}${deviceId.trim()}`, false);
      return typeof val === 'boolean' ? val : false;
    } catch {
      return false;
    }
  }

  saveHostMac(deviceId: string, isMac: boolean): void {
    const store: preferences.Preferences | undefined = this.ensureStore(
      this.settingsStore,
      SETTINGS_PREFS_STORE,
      (s: preferences.Preferences): void => { this.settingsStore = s; },
    );
    if (!store) {
      return;
    }
    try {
      store.putSync(`${HOST_MAC_PREFIX}${deviceId.trim()}`, isMac);
      store.flush().catch(() => {});
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to save host Mac preference.');
    }
  }
}

export const appPrefsStore: AppPrefsStore = new AppPrefsStore();
