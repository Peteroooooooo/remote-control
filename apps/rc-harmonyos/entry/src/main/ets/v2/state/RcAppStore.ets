import { MobileUiStrings as Texts } from '../ui/MobileUiSpec';
import { localizeNativeMessage, fileTargetUnavailable, fileTransferError, unlockResultError } from '../ui/UiTextFormat';
import { common, Want } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { util } from '@kit.ArkTS';
import { deviceInfo, pasteboard } from '@kit.BasicServicesKit';
import { fileIo, fileUri } from '@kit.CoreFileKit';
import { image } from '@kit.ImageKit';
import { notificationManager } from '@kit.NotificationKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import {
  applyThemeMode,
  getActiveAbilityContext,
  setPreferredOrientation,
  setSystemBarVisible,
} from '../../entryability/EntryAbility';
import { RcNative } from '../nativebridge/RcNative';
import {
  AppLanguage,
  AppLayer,
  AudioState,
  DeviceItem,
  EasyTierRoom,
  EasyTierState,
  FeedbackPrefs,
  FullscreenOrientation,
  GDRIVER_FAILED,
  GDRIVER_INSTALLED,
  GDRIVER_NOT_INSTALLED,
  GDRIVER_UNKNOWN,
  GamepadState,
  HINT_NO_DISPLAY,
  isBlockingHint,
  keepCardOrder,
  LiveStats,
  MonitorInfo,
  NETWORK_CHECK_IDLE,
  NETWORK_CHECK_RUNNING,
  NetworkCheckLevel,
  normalizePhoneDisplaySpec,
  PhoneDisplaySpec,
  QualityPrefs,
  RunningWindowItem,
  SessionPhase,
  StreamMeta,
  ThemeMode,
  TouchMode,
  VdisplayPref,
  VDRIVER_INSTALLED,
  VDRIVER_NOT_INSTALLED,
} from '../model/Models';
import type {
  CursorGlyph,
  NetworkCheckItem,
  NetworkCheckPhase,
  NetworkCheckReport,
  OwnRelay,
  OwnRelayState,
  PasteFeedback,
  UnlockVaultMeta,
} from '../model/Models';
import {
  KBM_DEFAULT_PROFILE_ID,
  KbmBlankTapMode,
  KbmCameraMode,
  KbmControl,
  KbmGyroMode,
  KbmPillPositions,
  KbmProfile,
} from '../input/VirtualKbmModels';
import type { KbmImportResult, KbmPillPos, RustSurfaceConfig, RustSurfaceSnapshot, SurfaceSnapshotResponse } from '../input/VirtualKbmModels';
import { VirtualKbmCodec, VirtualKbmStore } from '../input/VirtualKbmStore';
import type { KeyValueStore, PreferenceValue } from '../input/VirtualKbmStore';
import { GamepadController } from '../input/GamepadController';
import { DockIconNormalizer } from '../ui/DockIconNormalizer';
import type { DockIconAsset } from '../ui/DockIconNormalizer';
import type {
  FileViewRow,
  ReceivedFileItem,
  ReceivedTextItem,
  SharedTransferItems,
} from '../ui/FileActions';
import { appPrefsStore, getPrefsStoreSync, mobileRpc, RpcObject } from './AppPrefs';
import { restoreRoom, RoomRpc } from './EasyTierPrefs';
import { openRoomCode, sealRoomCode } from './EasyTierVault';
import type { AppPrefsSnapshot } from './PrefsModel';
import { ClipboardPayload } from './ClipboardSyncLogic';
import { ClipboardSyncManager } from './ClipboardSyncManager';
import { filePicker } from './FilePicker';
import type { PickedFile } from './FilePicker';
import {
  activeTransferNotification,
  clearTransferCache,
  isTransferActive,
  isWebLink,
  parseFilePendingPayload,
  parseFileTransfersPayload,
  transferFileName,
  validTransferText,
} from './FileTransfers';
import type {
  TransferCacheFs,
  TransferJobSnapshot,
  TransferNotificationContent,
} from './FileTransfers';
import { hostCursorStore } from './HostCursorStore';
import { liveStatsStore } from './LiveStatsStore';
import { NetworkWatcher } from './NetworkWatcher';
import { SessionService } from './SessionService';
import { UnlockVault } from './UnlockVault';
import { windowEnv } from './WindowEnvStore';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'RcAppStore';
const KBM_PREFS_NAME: string = 'rc_virtual_kbm';
const DECODE_COALESCE_MS: number = 24;
const TOAST_AUTO_CLEAR_MS: number = 2600;
const WATCH_WINDOWS_OFF: number = 0;
const WATCH_WINDOWS_HUB: number = 2;
const HUB_PREVIEW_SHORT: number = 720;
const HUB_PREVIEW_FPS: number = 15;
const HUB_PREVIEW_KBPS: number = 1500;
const ENTER_FULLSCREEN_QUALITY_DELAY_MS: number = 180;
const EXIT_FULLSCREEN_QUALITY_DELAY_MS: number = 200;
const PRIVACY_TIMEOUT_MS: number = 15000;
const TRANSFER_PROGRESS_THROTTLE_MS: number = 1000;
const TRANSFER_DONE_NOTIFICATION_ID: number = 4202;
const INCOMING_TEXT_NOTIFICATION_ID: number = 4203;
const MAX_APP_ICONS: number = 128;
const MAX_WINDOW_THUMBS: number = 64;
const MAX_DEVICE_NAME_LEN: number = 32;
const MAX_REMOTE_DEVICE_NAME_LEN: number = 64;
export const easyTierRooms = new RoomRpc(mobileRpc);

const RC_DOMAIN_DEVICES: number = 1;
const RC_DOMAIN_SESSION: number = 2;
const RC_DOMAIN_STREAM_INFO: number = 3;
const RC_DOMAIN_MONITORS: number = 4;
const RC_DOMAIN_WINDOWS: number = 5;
const RC_DOMAIN_STATS: number = 6;
const RC_DOMAIN_HINT: number = 7;
const RC_DOMAIN_NOTICE: number = 8;
const RC_DOMAIN_CURSOR: number = 9;
const RC_DOMAIN_AUDIO: number = 10;
const RC_DOMAIN_VDISPLAY: number = 11;
const RC_DOMAIN_SECURITY: number = 12;
const RC_DOMAIN_FILES: number = 13;
const RC_DOMAIN_INPUT: number = 14;

export const RC_LOCAL_SURFACE_PHASE: number = 0x80;
export const RC_IME_FINALIZE: number = 5;
export const RC_IME_BACKSPACE: number = 6;
export const RC_IME_ENTER: number = 7;
export const RC_IME_SEND_DRAFT: number = 8;
export const RC_IME_SEND_DRAFT_ENTER: number = 9;

export interface AutoImeEvent {
  readonly open: boolean;
  readonly field: number;
  readonly x: number;
  readonly y: number;
  readonly openedBar: boolean;
  readonly closeBar: boolean;
}

const RC_BIN_APP_ICON: number = 1;
const RC_BIN_WINDOW_THUMB: number = 2;
const RC_BIN_CURSOR_SHAPE: number = 3;
const RC_BIN_CLIPBOARD: number = 4;

const RC_MOUSE_MOVE: number = 0;
const RC_MOUSE_BUTTON_DOWN: number = 1;
const RC_MOUSE_BUTTON_UP: number = 2;
const RC_MOUSE_WHEEL_V: number = 3;
const RC_MOUSE_WHEEL_H: number = 4;
const RC_MOUSE_DELTA: number = 5;

const RC_MEDIA_KEYFRAME_REQUEST: number = 0;

interface IndexedReceivedText extends ReceivedTextItem { readonly updatedAtMs: number; }

type JsonRecord = Record<string, Object | null | undefined>;

function asRecord(val: Object | null | undefined): JsonRecord | null {
  if (val === null || val === undefined || typeof val !== 'object' || Array.isArray(val)) {
    return null;
  }
  return val as JsonRecord;
}

function asArray(val: Object | null | undefined): Array<Object | null | undefined> {
  return Array.isArray(val) ? (val as Array<Object | null | undefined>) : [];
}

function readString(obj: JsonRecord, key: string, fallback: string = ''): string {
  const v: Object | null | undefined = obj[key];
  return typeof v === 'string' ? v : fallback;
}

function readNumber(obj: JsonRecord, key: string, fallback: number = 0): number {
  const v: Object | null | undefined = obj[key];
  if (typeof v === 'number' && Number.isFinite(v)) {
    return v;
  }
  if (typeof v === 'string' && v.trim().length > 0) {
    const parsed: number = Number(v);
    if (Number.isFinite(parsed)) {
      return parsed;
    }
  }
  return fallback;
}

function readBool(obj: JsonRecord, key: string, fallback: boolean = false): boolean {
  const v: Object | null | undefined = obj[key];
  return typeof v === 'boolean' ? v : fallback;
}

function parseJsonObject(raw: string): JsonRecord | null {
  if (raw.length === 0) {
    return null;
  }
  try {
    return asRecord(JSON.parse(raw) as Object | null);
  } catch {
    return null;
  }
}

function parseJsonArray(raw: string): Array<Object | null | undefined> {
  if (raw.length === 0) {
    return [];
  }
  try {
    return asArray(JSON.parse(raw) as Object | null);
  } catch {
    return [];
  }
}

// ArkTS numbers lose integer bits above 2^53. Quote just the JSON member's
// decimal token before parsing; titles containing escaped JSON remain untouched.
function quoteU64Fields(json: string): string {
  return json.replace(/"(?:\\.|[^"\\])*"(?:\s*:\s*\d+)?/g, (field: string): string =>
    field.replace(/^("(?:hwnd|fingerprint)"\s*:\s*)(\d+)$/, '$1"$2"'));
}

function dispatchU64Command(command: JsonRecord): void {
  RcNative.dispatchJson(JSON.stringify(command).replace(/"(hwnd|fingerprint)":"(0|[1-9]\d*)"/, '"$1":$2'));
}

function parseSessionPhase(state: string): SessionPhase {
  switch (state) {
    case 'connecting':
      return SessionPhase.Connecting;
    case 'waiting_consent':
      return SessionPhase.WaitingConsent;
    case 'connected':
      return SessionPhase.Connected;
    case 'paused':
      return SessionPhase.Paused;
    case 'disconnected':
      return SessionPhase.Disconnected;
    case 'error':
      return SessionPhase.Error;
    default:
      return SessionPhase.Idle;
  }
}

interface ParsedDevicesPayload {
  readonly localDeviceId: string;
  readonly publicRelays: boolean;
  readonly relayProbeRunning: boolean;
  readonly ownRelayCount: number;
  readonly ownRelays: OwnRelay[];
  readonly devices: DeviceItem[];
}

function parseDevicesPayload(rawJson: string): ParsedDevicesPayload | null {
  const root: JsonRecord | null = parseJsonObject(rawJson);
  if (root === null) {
    return null;
  }
  const localDeviceId: string = readString(root, 'device_id', '');
  const ownRelays: OwnRelay[] = [];
  for (const entry of asArray(root['own_relays'])) {
    const rec = asRecord(entry);
    if (rec === null) {
      continue;
    }
    ownRelays.push({
      url: readString(rec, 'url'),
      host: readString(rec, 'host'),
      enabled: readBool(rec, 'enabled'),
      primary: readBool(rec, 'primary'),
      state: rec['state'] as OwnRelayState,
      rttMs: rec['rtt_ms'] as number | null,
      via: rec['via'] as string | null,
      pendingRemove: readBool(rec, 'pending_remove'),
    });
  }

  const devices: DeviceItem[] = [];
  const rawDevices: Array<Object | null | undefined> = asArray(root['devices']);
  for (let i = 0; i < rawDevices.length; i++) {
    const d: JsonRecord | null = asRecord(rawDevices[i]);
    if (d === null) {
      continue;
    }
    const id: string = readString(d, 'id', '');
    if (id.length === 0) {
      continue;
    }
    devices.push(new DeviceItem({
      id,
      shortId: readString(d, 'short_id', id.slice(0, 8)),
      name: readString(d, 'name', id.slice(0, 8)),
      form: readString(d, 'form', ''),
      status: readString(d, 'status', 'offline'),
      rttMs: readNumber(d, 'rtt_ms', 0),
      path: readString(d, 'path', ''),
      onLan: readBool(d, 'on_lan', false),
      remembered: readBool(d, 'remembered', false),
      unlockSettings: d['unlock_settings'] === true,
      hasSelfHostedRelay: readBool(d, 'has_self_hosted_relay', false),
      ask: readString(d, 'ask', 'none'),
      error: readString(d, 'error', ''),
    }));
  }

  return {
    localDeviceId,
    publicRelays: readBool(root, 'public_relays'),
    relayProbeRunning: readBool(root, 'relay_probe_running'),
    ownRelayCount: readNumber(root, 'own_relay_count'),
    ownRelays,
    devices,
  };
}

function parseMonitorsPayload(rawJson: string): MonitorInfo[] {
  const arr: Array<Object | null | undefined> = parseJsonArray(rawJson);
  const monitors: MonitorInfo[] = [];
  for (let i = 0; i < arr.length; i++) {
    const m: JsonRecord | null = asRecord(arr[i]);
    if (m === null) {
      continue;
    }
    const dpiSteps: number[] = [];
    const rawSteps: Array<Object | null | undefined> = asArray(m['dpi_steps']);
    for (let j = 0; j < rawSteps.length; j++) {
      const stepVal: Object | null | undefined = rawSteps[j];
      if (typeof stepVal === 'number' && Number.isFinite(stepVal) && stepVal > 0) {
        dpiSteps.push(Math.round(stepVal));
      }
    }
    monitors.push(new MonitorInfo({
      index: Math.trunc(readNumber(m, 'index', i)),
      name: readString(m, 'name', ''),
      id: readString(m, 'id', ''),
      x: Math.trunc(readNumber(m, 'x', 0)),
      y: Math.trunc(readNumber(m, 'y', 0)),
      width: Math.trunc(readNumber(m, 'width', 0)),
      height: Math.trunc(readNumber(m, 'height', 0)),
      primary: readBool(m, 'primary', false),
      rotation: Math.trunc(readNumber(m, 'rotation', 0)),
      hz: Math.trunc(readNumber(m, 'hz', 60)),
      isVirtual: readBool(m, 'is_virtual', false),
      kind: Math.trunc(readNumber(m, 'kind', 0)),
      slot: Math.trunc(readNumber(m, 'slot', 0)),
      dpiPercent: Math.trunc(readNumber(m, 'dpi_percent', 0)),
      dpiSteps,
      physicalOff: readBool(m, 'physical_off', false),
      canPhysicalOff: readBool(m, 'can_physical_off', false),
    }));
  }
  return monitors;
}

function parseWindowsPayload(rawJson: string): RunningWindowItem[] {
  const arr: Array<Object | null | undefined> = parseJsonArray(quoteU64Fields(rawJson));
  const windows: RunningWindowItem[] = [];
  for (let i = 0; i < arr.length; i++) {
    const w: JsonRecord | null = asRecord(arr[i]);
    if (w === null) {
      continue;
    }
    const id = w['hwnd'];
    if (typeof id !== 'string' || !/^(0|[1-9]\d*)$/.test(id)) { continue; }
    windows.push(new RunningWindowItem({
      id,
      appKey: readString(w, 'app_key', ''),
      appName: readString(w, 'app_name', ''),
      title: readString(w, 'title', ''),
      monitor: Math.trunc(readNumber(w, 'monitor', 0)),
      minimized: readBool(w, 'minimized', false),
      rx: readNumber(w, 'rx', 0),
      ry: readNumber(w, 'ry', 0),
      rw: readNumber(w, 'rw', 0),
      rh: readNumber(w, 'rh', 0),
    }));
  }
  return windows;
}

function parseVdisplayPrefPayload(rawJson: string): VdisplayPref | null {
  const obj: JsonRecord | null = parseJsonObject(rawJson);
  if (obj === null) {
    return null;
  }
  const dpiMap: Map<string, number> = new Map<string, number>();
  const rawDpi: JsonRecord | null = asRecord(obj['monitor_dpi']);
  if (rawDpi !== null) {
    const keys: string[] = Object.keys(rawDpi);
    for (let i = 0; i < keys.length; i++) {
      const k: string = keys[i];
      const v: number = readNumber(rawDpi, k, 0);
      if (v > 0) {
        dpiMap.set(k, Math.round(v));
      }
    }
  }
  return new VdisplayPref({
    lastDisplayId: readString(obj, 'last_display_id', ''),
    hasAuto: readBool(obj, 'has_auto', false),
    autoMode: readBool(obj, 'auto_mode', true),
    customW: Math.trunc(readNumber(obj, 'custom_w', 1920)),
    customH: Math.trunc(readNumber(obj, 'custom_h', 1080)),
    customHz: Math.trunc(readNumber(obj, 'custom_hz', 60)),
    autoPrivacy: readBool(obj, 'auto_privacy', false),
    privacyOverlay: readBool(obj, 'privacy_overlay', true),
    lockOnDisconnect: readBool(obj, 'lock_on_disconnect', false),
    rememberMonitorDpi: readBool(obj, 'remember_monitor_dpi', false),
    monitorDpi: dpiMap,
  });
}

function parseAudioStatePayload(rawJson: string): AudioState | null {
  const obj: JsonRecord | null = parseJsonObject(rawJson);
  if (obj === null) {
    return null;
  }
  return new AudioState({
    enabled: readBool(obj, 'enabled', true),
    volume: Math.trunc(readNumber(obj, 'volume', 100)),
    lastNonzeroVol: Math.trunc(readNumber(obj, 'last_nonzero_vol', readNumber(obj, 'lastNonzeroVol', 100))),
    channels: Math.trunc(readNumber(obj, 'channels', 2)),
    lossless: readBool(obj, 'lossless', false),
    activeRateHz: Math.trunc(readNumber(obj, 'active_rate_hz', readNumber(obj, 'activeRateHz', 48_000))),
    hostVolume: Math.trunc(readNumber(obj, 'host_volume', readNumber(obj, 'hostVolume', 100))),
    hostLastNonzeroVol: Math.trunc(readNumber(obj, 'host_last_nonzero_vol', readNumber(obj, 'hostLastNonzeroVol', 100))),
  });
}

function parseNetworkCheckLevel(raw: string): NetworkCheckLevel {
  switch (raw.toLowerCase()) {
    case 'ok':
      return NetworkCheckLevel.Ok;
    case 'warn':
    case 'warning':
      return NetworkCheckLevel.Warn;
    case 'error':
    case 'fail':
      return NetworkCheckLevel.Error;
    default:
      return NetworkCheckLevel.Info;
  }
}

function parseNetworkCheckReport(obj: JsonRecord | null): NetworkCheckReport | null {
  if (obj === null) {
    return null;
  }
  const checks: NetworkCheckItem[] = [];
  const rawChecks: Array<Object | null | undefined> = asArray(obj['checks']);
  for (let i = 0; i < rawChecks.length; i++) {
    const c: JsonRecord | null = asRecord(rawChecks[i]);
    if (c === null) {
      continue;
    }
    checks.push({
      id: readString(c, 'id', String(i)),
      level: parseNetworkCheckLevel(readString(c, 'level', 'info')),
      title: readString(c, 'title', ''),
      value: readString(c, 'value', ''),
      detail: readString(c, 'detail', ''),
    });
  }
  return {
    ok: readBool(obj, 'ok', false),
    level: parseNetworkCheckLevel(readString(obj, 'level', 'info')),
    summary: readString(obj, 'summary', ''),
    elapsedMs: Math.trunc(readNumber(obj, 'elapsed_ms', readNumber(obj, 'elapsedMs', 0))),
    checks,
    plainText: readString(obj, 'plain_text', readString(obj, 'plainText', '')),
  };
}

function dispatchControl(command: Record<string, string | number | boolean>): void {
  RcNative.dispatchJson(JSON.stringify(command));
}

function dispatchControlResp(command: Record<string, string | number | boolean>): JsonRecord | null {
  return parseJsonObject(RcNative.dispatchJson(JSON.stringify(command)));
}



function newTransferIdHex(): string {
  return util.generateRandomUUID(false).replace(/-/g, '').toLowerCase();
}



interface PendingCursorDecode {
  readonly id: number;
  readonly glyph: CursorGlyph;
  readonly data: ArrayBuffer;
  readonly cursorGen: number;
}

interface PendingUnlockSave {
  readonly hostId: string;
  readonly secret: string;
  readonly isPin: boolean;
}

function resolveSessionVirtualKbmOpen(
  prevPhase: SessionPhase,
  nextPhase: SessionPhase,
  prevOpen: boolean,
  gamepadOpen: boolean,
  rememberedOpen: boolean,
): boolean {
  if (nextPhase !== SessionPhase.Connected && nextPhase !== SessionPhase.Paused) {
    return false;
  }
  if (gamepadOpen) {
    return false;
  }
  if (
    prevPhase !== SessionPhase.Connected &&
    prevPhase !== SessionPhase.Paused &&
    nextPhase === SessionPhase.Connected
  ) {
    return rememberedOpen;
  }
  return prevOpen;
}

class ArkDataKeyValueAdapter implements KeyValueStore {
  private readonly store: preferences.Preferences;

  constructor(store: preferences.Preferences) {
    this.store = store;
  }

  get(key: string): PreferenceValue | undefined {
    try {
      if (!this.store.hasSync(key)) {
        return undefined;
      }
      const val: preferences.ValueType = this.store.getSync(key, '');
      if (typeof val === 'string' || typeof val === 'number' || typeof val === 'boolean') {
        return val;
      }
      return undefined;
    } catch {
      return undefined;
    }
  }

  put(values: ReadonlyMap<string, PreferenceValue>): void {
    try {
      values.forEach((value: PreferenceValue, key: string): void => {
        this.store.putSync(key, value);
      });
      this.store.flush().catch(() => {});
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to persist virtual KBM prefs.');
    }
  }
}

class OhosTransferCacheFs implements TransferCacheFs {
  join(base: string, name: string): string {
    return `${base}/${name}`;
  }

  normalize(path: string): string {
    return path.replace(/\/+/g, '/').replace(/\/$/, '');
  }

  isDirectory(path: string): boolean {
    try {
      if (!fileIo.accessSync(path)) {
        return false;
      }
      return fileIo.statSync(path).isDirectory();
    } catch {
      return false;
    }
  }

  listNames(dir: string): string[] {
    try {
      return fileIo.listFileSync(dir);
    } catch {
      return [];
    }
  }

  deleteRecursive(path: string): boolean {
    try {
      const stat: fileIo.Stat = fileIo.statSync(path);
      if (stat.isDirectory()) {
        fileIo.rmdirSync(path);
      } else {
        fileIo.unlinkSync(path);
      }
      return true;
    } catch {
      return false;
    }
  }
}

function releasePixelMapQuietly(pm: image.PixelMap | null | undefined): void {
  if (pm === null || pm === undefined) {
    return;
  }
  try {
    pm.release().catch(() => {});
  } catch {
    // Ignore already-freed PixelMap.
  }
}

function defaultModelName(): string {
  try {
    const name: string = deviceInfo.marketName || deviceInfo.productModel || 'HarmonyOS';
    return name.trim().length > 0 ? name.trim() : 'HarmonyOS';
  } catch {
    return 'HarmonyOS';
  }
}

/**
 * Primary ArkUI State Management V2 application store for Remote Control v2.
 * Sole owner of RcNative event/binary registration, surface ownership, session lifecycle,
 * coalesced PixelMap decoding, clipboard sync, gamepad/KBM state, and file transfers.
 *
 * Low-frequency state is exposed directly as top-level `@Trace` properties
 * so ArkUI V2 components subscribe with fine-grained property tracking.
 */
@ObservedV2
export class RcAppStore {
  // ---- Devices & identity ----
  @Trace devices: DeviceItem[] = [];
  @Trace localDeviceId: string = '';
  @Trace publicRelays: boolean = true;
  @Trace relayProbeRunning: boolean = false;
  @Trace ownRelayCount: number = 0;
  private relayProbeRequest: Promise<void> = Promise.resolve();
  @Trace ownRelays: OwnRelay[] = [];
  @Trace easyTier: EasyTierState = new EasyTierState();
  @Trace customName: string = '';
  @Trace modelName: string = defaultModelName();
  @Trace initError: string | null = null;
  @Trace proxyVpnActive: boolean = false;

  // ---- Navigation & session ----
  @Trace layer: AppLayer = AppLayer.Devices;
  @Trace activeDevice: DeviceItem | null = null;
  @Trace sessionPhase: SessionPhase = SessionPhase.Idle;
  @Trace sessionMessage: string = '';
  @Trace streamMeta: StreamMeta = new StreamMeta();
  @Trace hasFirstFrame: boolean = false;
  @Trace hintCode: number = 0;
  @Trace hintMessage: string = '';
  @Trace toastMessage: string | null = null;

  // ---- Quality, audio & display ----
  @Trace quality: QualityPrefs = new QualityPrefs();
  @Trace audio: AudioState = new AudioState();
  @Trace monitors: MonitorInfo[] = [];
  @Trace currentMonitorIndex: number = 0;
  @Trace windows: RunningWindowItem[] = [];
  @Trace activeWindow: RunningWindowItem | null = null;
  @Trace vdriverStatus: number = VDRIVER_NOT_INSTALLED;
  @Trace vdriverError: string = '';
  @Trace vdisplayError: string | null = null;
  @Trace vdisplayPref: VdisplayPref = new VdisplayPref();
  @Trace sessionMonitorDpi: Map<string, number> = new Map<string, number>();
  @Trace phoneSpec: PhoneDisplaySpec = new PhoneDisplaySpec();
  @Trace createDisplayOpen: boolean = false;
  @Trace createDisplayForNoDisplay: boolean = false;
  @Trace noDisplayDismissed: boolean = false;

  // ---- Input, gamepad & virtual KBM ----
  @Trace touchMode: TouchMode = TouchMode.Trackpad;
  @Trace nativeMultiTouch: boolean = false;
  @Trace scrollSpeedPct: number = 100;
  @Trace trackpadSensitivityPct: number = 100;
  @Trace hostSupportsMultiTouch: boolean = false;
  @Trace hostMac: boolean = false;
  @Trace hostLinux: boolean = false;
  @Trace fullscreenOrientation: FullscreenOrientation = FullscreenOrientation.Auto;
  @Trace remoteRelativeMouse: boolean = false;
  @Trace gamepadDriverStatus: number = GDRIVER_UNKNOWN;
  @Trace gamepadDriverError: string = '';
  @Trace gamepadDriverBannerDismissed: boolean = false;
  @Trace virtualGamepadOpen: boolean = false;
  @Trace physicalGamepadCount: number = 0;
  @Trace virtualKbmOpen: boolean = false;
  @Trace virtualKbmActiveProfileId: string = KBM_DEFAULT_PROFILE_ID;
  @Trace virtualKbmRiskNoticeAcknowledged: boolean = false;
  @Trace kbmProfiles: KbmProfile[] = [];
  @Trace kbmActiveProfile: KbmProfile | null = null;
  @Trace kbmPillPositions: KbmPillPositions = new KbmPillPositions();
  @Trace kbmUndoVisible: boolean = false;

  // ---- Privacy & remote unlock ----
  @Trace privacyScreen: boolean = false;
  @Trace privacyPhysical: boolean = false;
  @Trace privacyAllowed: boolean = false;
  @Trace privacyNotice: string = '';
  @Trace pendingPrivacy: boolean | null = null;
  @Trace remoteLocked: boolean = false;
  @Trace remoteCanUnlock: boolean = false;
  @Trace unlockBusy: boolean = false;
  @Trace unlockError: string | null = null;
  @Trace unlockVaultMeta: Map<string, UnlockVaultMeta> = new Map<string, UnlockVaultMeta>();

  // ---- Preferences, paste & diagnostics ----
  @Trace themeMode: ThemeMode = ThemeMode.System;
  @Trace appLanguage: AppLanguage = AppLanguage.System;
  @Trace feedbackPrefs: FeedbackPrefs = new FeedbackPrefs();
  @Trace clipboardSyncEnabled: boolean = true;
  @Trace easyTierIpv6: boolean = true;
  @Trace pasteFeedback: PasteFeedback | null = null;
  @Trace pasteBusy: boolean = false;
  @Trace networkCheck: NetworkCheckPhase = NETWORK_CHECK_IDLE;

  // ---- Hub visual assets (decoded PixelMaps + revision counter) ----
  @Trace hubAssetsRevision: number = 0;
  readonly appIcons: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();
  readonly dockIcons: Map<string, DockIconAsset> = new Map<string, DockIconAsset>();
  readonly windowThumbs: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();

  // ---- File & text transfers ----
  @Trace fileRows: FileViewRow[] = [];
  @Trace lastReceivedFile: ReceivedFileItem | null = null;
  @Trace sharedItems: SharedTransferItems | null = null;
  @Trace incomingTextBanner: ReceivedTextItem | null = null;
  @Trace previewTextItem: ReceivedTextItem | null = null;
  @Trace sendTextTarget: DeviceItem | null = null;
  private readonly seenTerminalTransfers: Map<string, string> = new Map<string, string>();
  private allJobs: Map<string, TransferJobSnapshot> = new Map<string, TransferJobSnapshot>();
  private allTexts: Map<string, IndexedReceivedText> = new Map<string, IndexedReceivedText>();

  // ---- Internal runtime state ----
  private initialized: boolean = false;
  private savedRoomCode: string = '';
  private easyTierWork: Promise<boolean> = Promise.resolve(true);
  private activeSessionToken: number = 0;
  @Trace controlPage: string | null = null;
  private nextSessionToken: number = 1;
  private sessionGeneration: number = 0;
  private surfaceOwnerLayer: AppLayer | null = null;
  private surfaceOwnerId: string = '';
  @Trace windowFocused: boolean = false;
  private desktopInputToken: number = 0;
  private toastTimer: number = -1;
  private kbmUndoTimer: number = -1;
  private decodeTimer: number = -1;
  private hubAssetsBumpTimer: number = -1;
  private deferredQualityTimer: number = -1;
  private deferredQualityAt: number = 0;
  private privacyTimeoutTimer: number = -1;
  private sessionStopTimer: number = -1;
  private lastTransferNotifMs: number = 0;
  private lastTransferNotifTitle: string = '';
  private textSeq: number = 0;
  private autoUnlockAttemptedToken: number = 0;
  private confirmedTouchMonitor: number = -1;
  private pendingUnlockSave: PendingUnlockSave | null = null;

  private readonly pendingAppIcons: Map<string, ArrayBuffer> = new Map<string, ArrayBuffer>();
  private readonly pendingWindowThumbs: Map<string, ArrayBuffer> = new Map<string, ArrayBuffer>();
  private readonly pendingCursorShapes: Map<number, PendingCursorDecode> = new Map<number, PendingCursorDecode>();

  private sessionService: SessionService | null = null;
  private networkWatcher: NetworkWatcher | null = null;
  private clipboardSync: ClipboardSyncManager | null = null;
  private kbmPrefs: preferences.Preferences | null = null;
  private kbmStore: VirtualKbmStore | null = null;
  private gamepadController: GamepadController | null = null;
  private autoImeListener: ((ev: AutoImeEvent) => void) | null = null;
  private imeChordTextListener: ((generation: number, text: string) => void) | null = null;
  private confirmedTapListener: ((x: number, y: number) => void) | null = null;
  private toggleKeyboardListener: (() => void) | null = null;
  private systemKeyListener: ((keyCode: number, down: boolean) => void) | null = null;
  private virtualRumbleListener: ((largeMotor: number, smallMotor: number) => void) | null = null;
  private stopVirtualRumbleListener: (() => void) | null = null;

  get dpiMonitor(): MonitorInfo | null {
    if (this.sessionPhase !== SessionPhase.Connected) {
      return null;
    }
    const mon = this.monitors.find((m: MonitorInfo): boolean => m.index === this.currentMonitorIndex);
    return mon && mon.id && mon.dpiSteps.length > 0 ? mon : null;
  }

  getActiveSessionToken(): number {
    return this.activeSessionToken;
  }

  getGamepadController(): GamepadController | null {
    return this.gamepadController;
  }

  setAutoImeListener(listener: ((ev: AutoImeEvent) => void) | null): void {
    this.autoImeListener = listener;
  }

  setImeChordTextListener(listener: ((generation: number, text: string) => void) | null): void {
    this.imeChordTextListener = listener;
  }

  setConfirmedTapListener(listener: ((x: number, y: number) => void) | null): void {
    this.confirmedTapListener = listener;
  }

  setToggleKeyboardListener(listener: (() => void) | null): void {
    this.toggleKeyboardListener = listener;
  }

  setSystemKeyListener(listener: ((keyCode: number, down: boolean) => void) | null): void {
    this.systemKeyListener = listener;
  }

  setVirtualRumbleListeners(
    onRumble: ((largeMotor: number, smallMotor: number) => void) | null,
    onStop: (() => void) | null,
  ): void {
    this.virtualRumbleListener = onRumble;
    this.stopVirtualRumbleListener = onStop;
  }

  /**
   * Idempotent one-time bootstrap: loads preferences, vault metadata, KBM store,
   * clipboard/network/session/gamepad controllers, registers RcNative handlers,
   * and initializes the Rust core.
   */
  ensureInitialized(context?: common.UIAbilityContext): void {
    if (this.initialized) {
      return;
    }
    this.initialized = true;
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();

    appPrefsStore.initSync(ctx);
    windowEnv.syncFromStorage();
    const snap: AppPrefsSnapshot = appPrefsStore.get();

    this.themeMode = snap.themeMode;
    this.appLanguage = snap.language;
    this.customName = snap.deviceName;
    this.feedbackPrefs = appPrefsStore.loadFeedbackPrefs();
    windowEnv.glassTranslucency = this.feedbackPrefs.glassTranslucency;
    windowEnv.glassBlur = this.feedbackPrefs.glassBlur;
    this.unlockVaultMeta = UnlockVault.listMeta(ctx);
    this.easyTier = new EasyTierState({ installed: true });

    this.initKbmStore(ctx, snap);
    this.initControllers(ctx);

    if (ctx) {
      clearTransferCache(ctx.cacheDir, new Set<string>(), new OhosTransferCacheFs());
      filePicker.cleanupStagedFiles(undefined, ctx);
    }

    RcNative.setStatePatchHandler((domainId: number, patchJson: string): void => {
      this.handleStatePatch(domainId, patchJson);
    });
    RcNative.setBinaryHandler((kind: number, sessionToken: number, metaJson: string, data: ArrayBuffer): void => {
      this.handleNativeBinary(kind, sessionToken, metaJson, data);
    });
    RcNative.setCursorPosHandler((sessionToken: number, xNorm: number, yNorm: number, visible: boolean): void => {
      this.handleCursorPos(sessionToken, xNorm, yNorm, visible);
    });
    RcNative.onFirstFrame((sessionToken: number): void => {
      if (sessionToken !== 0 && sessionToken === this.activeSessionToken) {
        this.hasFirstFrame = true;
      }
    });
    RcNative.setSystemKeyHandler((keyCode: number, down: boolean): void => {
      this.handleSystemKey(keyCode, down);
    });

    const filesDir: string = ctx ? ctx.filesDir : '';
    const effectiveName: string = this.customName.length > 0 ? this.customName : this.modelName;
    try {
      const initConfig: string = JSON.stringify({
        platform: 'harmonyos',
        files_dir: filesDir,
        device_name: effectiveName,
        lang: windowEnv.effectiveLang,
        audio_allowed: true,
      });
      const rc: number = RcNative.init(initConfig);
      if (rc !== 0) {
        this.initError = `Native init failed (${rc})`;
        hilog.error(LOG_DOMAIN, LOG_TAG, 'RcNative.init failed: %{public}d', rc);
      } else {
        this.initError = null;
        dispatchControl({
          'op': 'set_self_form',
          'form': (deviceInfo.deviceType === 'tablet' || deviceInfo.deviceType === '2in1') ? 4 : 3,
        });
        dispatchControl({ 'op': 'set_audio_enabled', 'enabled': true });
        if (!ctx) { throw new Error('Preferences context unavailable'); }
        appPrefsStore.migrateMobilePrefs(ctx);
        this.applyMobilePrefs(mobileRpc({ 'op': 'get_mobile_prefs' }));
      }
    } catch (e) {
      this.initError = String(e);
      hilog.error(LOG_DOMAIN, LOG_TAG, 'RcNative.init threw: %{public}s', this.initError);
    }
    this.easyTierWork = this.restoreEasyTier();
  }

  private initKbmStore(ctx: common.UIAbilityContext | undefined, snap: AppPrefsSnapshot): void {
    let kv: KeyValueStore | undefined = undefined;
    if (ctx) {
      try {
        const pref: preferences.Preferences = getPrefsStoreSync(ctx, KBM_PREFS_NAME);
        this.kbmPrefs = pref;
        kv = new ArkDataKeyValueAdapter(pref);
      } catch {
        this.kbmPrefs = null;
        kv = undefined;
      }
    }
    this.kbmStore = new VirtualKbmStore(kv);
    if (snap.virtualKbmRiskNoticeAcknowledged && !this.kbmStore.riskNoticeAcknowledged) {
      this.kbmStore.acknowledgeRiskNotice();
    }
    this.syncKbmStateFromStore();
  }

  private loadDeviceKbmOpen(deviceId: string): boolean {
    if (this.kbmPrefs === null || deviceId.length === 0) {
      return false;
    }
    try {
      const val: preferences.ValueType = this.kbmPrefs.getSync(`kbm_open_${deviceId}`, false);
      return val === true;
    } catch {
      return false;
    }
  }

  private saveDeviceKbmOpen(deviceId: string, open: boolean): void {
    if (this.kbmPrefs === null || deviceId.length === 0) {
      return;
    }
    try {
      this.kbmPrefs.putSync(`kbm_open_${deviceId}`, open);
      this.kbmPrefs.flush().catch(() => {});
    } catch {
      // Ignore persistence errors.
    }
  }

  private clearDeviceKbmOpen(deviceId: string): void {
    if (this.kbmPrefs === null || deviceId.length === 0) {
      return;
    }
    try {
      this.kbmPrefs.deleteSync(`kbm_open_${deviceId}`);
      this.kbmPrefs.flush().catch(() => {});
    } catch {
      // Ignore persistence errors.
    }
  }

  private initControllers(ctx: common.UIAbilityContext | undefined): void {
    if (ctx) {
      this.sessionService = new SessionService(ctx);
    }
    this.networkWatcher = new NetworkWatcher((active: boolean): void => {
      this.proxyVpnActive = active;
    });
    this.networkWatcher.prime();
    this.networkWatcher.start();

    this.clipboardSync = new ClipboardSyncManager(
      (token: number): boolean => token === this.activeSessionToken && this.sessionPhase === SessionPhase.Connected,
      (token: number, payload: ClipboardPayload, manual: boolean): void => {
        if (token !== this.activeSessionToken || this.sessionPhase !== SessionPhase.Connected) {
          return;
        }
        if (payload.text !== null) {
          RcNative.sendClipboardText(token, payload.text, manual);
        } else if (payload.format === ClipboardPayload.PNG) {
          RcNative.sendClipboardImage(token, payload.bytes.slice().buffer, manual);
        }
      },
      (): void => {
        this.showToast(Texts.clipboardFsClipboardUnavailable(windowEnv.isChinese));
      },
    );
    this.clipboardSync.enabled(this.clipboardSyncEnabled);

    this.gamepadController = new GamepadController({
      onSendState: (state: GamepadState): void => {
        if (this.desktopInputActive && this.gamepadDriverStatus !== GDRIVER_UNKNOWN) {
          RcNative.feedGamepad(
            this.activeSessionToken,
            state.slot,
            state.activeMask,
            state.buttons,
            state.lt,
            state.rt,
            state.lx,
            state.ly,
            state.rx,
            state.ry,
          );
        }
      },
      onPhysicalCountChanged: (count: number): void => {
        if (this.physicalGamepadCount !== count) {
          this.physicalGamepadCount = count;
        }
      },
      onVirtualRumble: (largeMotor: number, smallMotor: number): void => {
        if (this.virtualRumbleListener !== null) {
          this.virtualRumbleListener(largeMotor, smallMotor);
        }
      },
      onStopVirtualRumble: (): void => {
        if (this.stopVirtualRumbleListener !== null) {
          this.stopVirtualRumbleListener();
        }
      },
    });
    this.gamepadController.start();
  }

  // ---- Lifecycle hooks ----

  get canSendSessionInput(): boolean {
    return this.windowFocused && windowEnv.pageVisible && this.layer === AppLayer.Fullscreen &&
      this.activeSessionToken !== 0 && this.sessionPhase === SessionPhase.Connected &&
      this.hasFirstFrame && !this.createDisplayOpen && !isBlockingHint(this.hintCode, this.hasFirstFrame);
  }

  get desktopInputActive(): boolean {
    return this.desktopInputToken === this.activeSessionToken && this.canSendSessionInput;
  }

  setDesktopInteractive(active: boolean): void {
    this.desktopInputToken = active ? this.activeSessionToken : 0;
    if (!active) {
      this.gamepadController?.disconnectAll();
    }
    this.gamepadController?.setVirtualActive(active && this.virtualGamepadOpen);
  }

  onWindowFocusChanged(focused: boolean): void {
    this.windowFocused = focused;
    this.clipboardSync?.focus(focused);
  }

  onDestroy(): void {
    this.clearDecodeTimer();
    this.clearHubAssetsBumpTimer();
    this.clearDeferredQualityTimer();
    this.clearPrivacyTimeoutTimer();
    this.clearSessionStopTimer();
    this.clearToastTimer();
    this.clearKbmUndoTimer();
    this.clipboardSync?.close();
    this.gamepadController?.stop();
    this.networkWatcher?.stop();
    this.sessionService?.stop();
    this.releaseAllHubAssets();
    hostCursorStore.reset();
    liveStatsStore.reset();
    RcNative.clearEventHandlers();
  }

  updatePhoneDisplaySpec(screenW: number, screenH: number, screenHz: number): void {
    const spec: PhoneDisplaySpec = normalizePhoneDisplaySpec(screenW, screenH, screenHz);
    if (spec.width !== this.phoneSpec.width || spec.height !== this.phoneSpec.height || spec.hz !== this.phoneSpec.hz) {
      this.phoneSpec = spec;
    }
  }

  // ---- Strict Surface Ownership ----

  attachSurface(layer: AppLayer, surfaceId: string): boolean {
    if (surfaceId.length === 0) {
      return false;
    }
    this.surfaceOwnerLayer = layer;
    this.surfaceOwnerId = surfaceId;
    return RcNative.attachSurface(surfaceId);
  }

  detachSurface(layer: AppLayer, surfaceId: string): void {
    if (this.surfaceOwnerLayer !== layer || this.surfaceOwnerId !== surfaceId) {
      return;
    }
    this.surfaceOwnerLayer = null;
    this.surfaceOwnerId = '';
    RcNative.detachSurface(surfaceId);
  }

  // ---- Native Event Dispatch ----

  private handleCursorPos(sessionToken: number, xNorm: number, yNorm: number, visible: boolean): void {
    if (sessionToken === 0 || sessionToken !== this.activeSessionToken) {
      return;
    }
    hostCursorStore.updatePositionNorm(visible, xNorm, yNorm);
  }

  private handleSystemKey(keyCode: number, down: boolean): void {
    if (this.systemKeyListener !== null) {
      this.systemKeyListener(keyCode, down);
    }
  }

  private handleStatePatch(domainId: number, patchJson: string): void {
    if (domainId === RC_DOMAIN_DEVICES) {
      const payload: ParsedDevicesPayload | null = parseDevicesPayload(patchJson);
      if (payload === null) {
        return;
      }
      this.localDeviceId = payload.localDeviceId;
      this.publicRelays = payload.publicRelays;
      this.relayProbeRunning = payload.relayProbeRunning;
      this.ownRelayCount = payload.ownRelayCount;
      this.ownRelays = payload.ownRelays;
      const byId = new Map<string, DeviceItem>();
      for (const device of this.devices) { byId.set(device.id, device); }
      this.devices = payload.devices.map((incoming: DeviceItem): DeviceItem => {
        const current = byId.get(incoming.id);
        if (!current) { return incoming; }
        current.updateFrom(incoming);
        return current;
      });
      if (this.activeDevice) { this.activeDevice = this.devices.find((d: DeviceItem): boolean => d.id === this.activeDevice?.id) ?? this.activeDevice; }
      return;
    }

    const obj: JsonRecord | null = parseJsonObject(patchJson);
    if (obj === null) {
      return;
    }

    if (domainId === 15) {
      if (obj['op'] === 'mobile_prefs' && obj['migrated'] === true) {
        // Queued native callbacks can be older than a synchronous UI write.
        this.applyMobilePrefs(mobileRpc({ 'op': 'get_mobile_prefs' }));
      } else if (obj['op'] === 'ui') {
        this.applyView(mobileRpc({ 'op': 'ui_snapshot' })['view'] as RpcObject);
      }
      return;
    }
    if (domainId === RC_DOMAIN_FILES) {
      const op: string = readString(obj, 'op', '');
      const data: string = readString(obj, 'data', '');
      if (op === 'pending') {
        const pending = parseFilePendingPayload(data);
        if (pending !== null) {
          this.handleIncomingText(pending.peer, pending.text, pending.updatedAtMs || Date.now());
        }
      } else if (op === 'transfers') {
        const jobs = parseFileTransfersPayload(data);
        if (jobs !== null) {
          this.handleFileTransfersUpdated(jobs, obj['rows'] as string[][]);
        }
      } else if (op === 'file_view') {
        // An earlier hide/text reply may already have been superseded.
        this.applyFileRows(mobileRpc({ 'op': 'ui_snapshot' })['rows'] as string[][]);
      }
      return;
    }

    // Session-scoped events must match activeSessionToken (except 0/global notices).
    const sessionToken: number = Math.trunc(readNumber(obj, 'token', 0));
    if (sessionToken === 0 ? domainId !== RC_DOMAIN_NOTICE : sessionToken !== this.activeSessionToken) {
      return;
    }

    const view = obj['view'] as RpcObject | undefined;
    const session = view?.['session'] as RpcObject | undefined;
    switch (domainId) {
      case RC_DOMAIN_SESSION: {
        const op: string = readString(obj, 'op', '');
        if (op === 'route_changed') {
          if (this.activeDevice && this.quality.relayOnly !== obj['relay_only']) {
            this.saveStream({ 'relay_only': obj['relay_only'] as boolean });
          }
          break;
        }
        if (op === 'host_mac') {
          const mac: boolean = readBool(obj, 'mac', false);
          this.hostMac = mac;
          if (this.activeDevice !== null) {
            appPrefsStore.saveHostMac(this.activeDevice.id, mac);
          }
          break;
        }
        if (op === 'host_linux') {
          this.hostLinux = readBool(obj, 'linux', false);
          break;
        }
        const phase: SessionPhase = parseSessionPhase(session?.['phase'] as string);
        const message: string = readString(obj, 'message', '');
        const prevPhase: SessionPhase = this.sessionPhase;
        this.sessionPhase = phase;
        this.sessionMessage = localizeNativeMessage(windowEnv.isChinese, message);
        if (phase !== SessionPhase.Connected) {
          this.hintCode = 0;
          this.hintMessage = '';
        }

        if (phase === SessionPhase.Disconnected || phase === SessionPhase.Error) {
          this.applyView(view as RpcObject);
          this.activeWindow = null;
          this.clearDeferredQualityTimer();
        }

        const resetGamepad: boolean = phase !== SessionPhase.Connected && phase !== SessionPhase.Paused;
        if (resetGamepad) {
          this.confirmedTouchMonitor = -1;
          this.hostSupportsMultiTouch = false;
          this.virtualGamepadOpen = false;
          this.gamepadDriverStatus = GDRIVER_UNKNOWN;
          this.gamepadDriverError = '';
          this.gamepadController?.setVirtualActive(false);
        }

        if (phase === SessionPhase.Paused && this.hostSupportsMultiTouch) {
          this.sendTouchFrame([]);
        }

        if (phase !== SessionPhase.Connected) {
          this.pendingPrivacy = null;
          this.clearPrivacyTimeoutTimer();
          this.remoteRelativeMouse = false;
        }

        const devId: string = this.activeDevice !== null ? this.activeDevice.id : '';
        const rememberedKbm: boolean = devId.length > 0 ? this.loadDeviceKbmOpen(devId) : false;
        this.virtualKbmOpen = resolveSessionVirtualKbmOpen(
          prevPhase,
          phase,
          this.virtualKbmOpen,
          this.virtualGamepadOpen,
          rememberedKbm,
        );

        if (phase === SessionPhase.Connected) {
          this.clipboardSync?.session(this.activeSessionToken);
          this.clipboardSync?.resume();
          this.applyQualityToNative();
          dispatchControl({ 'op': 'set_watch_windows', 'mode': this.layer === AppLayer.Hub ? WATCH_WINDOWS_HUB : WATCH_WINDOWS_OFF });
        } else if (phase === SessionPhase.Paused) {
          this.clipboardSync?.session(this.activeSessionToken);
        } else if (phase === SessionPhase.Disconnected || phase === SessionPhase.Error || phase === SessionPhase.Idle) {
          if (sessionToken !== 0) {
            RcNative.mediaEnd(sessionToken);
          }
          this.clipboardSync?.session(null);
          this.gamepadController?.disconnectAll();
          this.streamMeta = new StreamMeta();
          liveStatsStore.reset();
        }

        this.maybeAutoOpenNoDisplay();
        this.syncSessionService();
        break;
      }
      case RC_DOMAIN_STREAM_INFO: {
        this.streamMeta = new StreamMeta({
          width: Math.trunc(readNumber(obj, 'width')),
          height: Math.trunc(readNumber(obj, 'height')),
          encoder: readString(obj, 'encoder', ''),
          softwareEncoder: readBool(obj, 'software_encoder'),
          fps: Math.trunc(readNumber(obj, 'fps', 0)),
          maxKbps: Math.trunc(readNumber(obj, 'max_kbps', 0)),
        });
        break;
      }
      case RC_DOMAIN_MONITORS: {
        const monitors: MonitorInfo[] = parseMonitorsPayload(readString(obj, 'monitors_json', ''));
        this.monitors = monitors;
        const display = session?.['display'] as RpcObject | null;
        this.confirmedTouchMonitor = display ? display['index'] as number : -1;
        this.currentMonitorIndex = Math.max(0, this.confirmedTouchMonitor);
        break;
      }
      case RC_DOMAIN_WINDOWS: {
        const incomingWindows: RunningWindowItem[] = parseWindowsPayload(readString(obj, 'windows_json', ''));
        this.windows = this.layer === AppLayer.Hub
          ? keepCardOrder(this.windows.map((w: RunningWindowItem): string => w.id), incomingWindows)
          : incomingWindows;
        // A window report refreshes the selected card, not a selection made after it was queued.
        const selected = this.activeWindow?.id;
        this.activeWindow = this.windows.find((w: RunningWindowItem): boolean => w.id === selected) ?? null;
        const liveKeys = new Set<string>(this.windows.map((w: RunningWindowItem): string => w.id));
        const pendingKeys: string[] = Array.from(this.pendingWindowThumbs.keys());
        for (let i = 0; i < pendingKeys.length; i++) {
          if (!liveKeys.has(pendingKeys[i])) {
            this.pendingWindowThumbs.delete(pendingKeys[i]);
          }
        }
        let removedThumb: boolean = false;
        const thumbKeys: string[] = Array.from(this.windowThumbs.keys());
        for (let i = 0; i < thumbKeys.length; i++) {
          const k: string = thumbKeys[i];
          if (!liveKeys.has(k)) {
            const oldPm: image.PixelMap | undefined = this.windowThumbs.get(k);
            this.windowThumbs.delete(k);
            if (oldPm !== undefined) {
              releasePixelMapQuietly(oldPm);
            }
            removedThumb = true;
          }
        }
        if (removedThumb) {
          this.scheduleHubAssetsBump();
        }
        break;
      }
      case RC_DOMAIN_STATS: {
        liveStatsStore.apply(new LiveStats({
          fps: readNumber(obj, 'fps', 0),
          kbps: readNumber(obj, 'kbps', 0),
          rttMs: readNumber(obj, 'rtt_ms', 0),
          pathKind: readString(obj, 'path_kind', ''),
        }));
        break;
      }
      case RC_DOMAIN_HINT: {
        const code: number = Math.trunc(readNumber(obj, 'code', 0));
        this.hintCode = code;
        this.hintMessage = localizeNativeMessage(windowEnv.isChinese, readString(obj, 'message', ''));
        if (code !== HINT_NO_DISPLAY) {
          this.noDisplayDismissed = false;
          if (this.createDisplayForNoDisplay) {
            this.createDisplayOpen = false;
          }
          this.createDisplayForNoDisplay = false;
        } else {
          this.maybeAutoOpenNoDisplay();
        }
        break;
      }
      case RC_DOMAIN_NOTICE: {
        const msg: string = readString(obj, 'message', '');
        if (msg.length > 0) {
          this.showToast(localizeNativeMessage(windowEnv.isChinese, msg));
        }
        break;
      }
      case RC_DOMAIN_CURSOR: {
        const op: string = readString(obj, 'op', '');
        if (op === 'use') {
          hostCursorStore.useCursor(Math.trunc(readNumber(obj, 'id', 0)));
        } else if (op === 'hidden') {
          hostCursorStore.setCursorHidden();
        } else if (op === 'meta') {
          hostCursorStore.setCursorMeta(Math.trunc(readNumber(obj, 'kind', 0)));
        }
        break;
      }
      case RC_DOMAIN_AUDIO: {
        const audio: AudioState | null = parseAudioStatePayload(readString(obj, 'audio_json', ''));
        if (audio !== null) {
          this.audio = audio;
        }
        break;
      }
      case RC_DOMAIN_VDISPLAY: {
        const op: string = readString(obj, 'op', '');
        if (op === 'driver_status') {
          this.vdriverStatus = Math.trunc(readNumber(obj, 'status', 0));
          this.vdriverError = readString(obj, 'error', '');
          this.maybeAutoOpenNoDisplay();
        } else if (op === 'error') {
          const msg: string = readString(obj, 'message', '');
          this.vdisplayError = msg.length > 0 ? msg : null;
          if (this.vdisplayError !== null && !this.createDisplayOpen) {
            this.showToast(localizeNativeMessage(windowEnv.isChinese, this.vdisplayError));
          }
        } else if (op === 'pref') {
          const pref: VdisplayPref | null = parseVdisplayPrefPayload(readString(obj, 'pref_json', ''));
          if (pref !== null) {
            this.vdisplayPref = pref;
            this.maybeAutoOpenNoDisplay();
          }
        }
        break;
      }
      case RC_DOMAIN_SECURITY: {
        const op: string = readString(obj, 'op', '');
        if (op === 'privacy') {
          this.clearPrivacyTimeoutTimer();
          const privacy = session?.['privacy'] as RpcObject;
          const allowed = privacy['allowed'] === true;
          this.privacyScreen = privacy['mode'] !== 'off';
          this.privacyAllowed = allowed;
          this.privacyPhysical = privacy['mode'] === 'physical';
          this.privacyNotice = readString(obj, 'error', '');
          this.pendingPrivacy = null;
          if (allowed && this.activeDevice !== null) {
            dispatchControl({
              'op': 'send_lock_on_disconnect',
              'id': this.activeDevice.id,
              'token': this.activeSessionToken,
              'on': this.vdisplayPref.lockOnDisconnect,
            });
          }
        } else if (op === 'lock_state') {
          const locked: boolean = readBool(obj, 'locked', false);
          const canUnlock: boolean = readBool(obj, 'can_unlock', false);
          this.remoteLocked = locked;
          this.remoteCanUnlock = canUnlock;
          if (!locked) {
            this.autoUnlockAttemptedToken = 0;
            this.unlockBusy = false;
            this.unlockError = null;
            this.pendingUnlockSave = null;
          } else if (canUnlock) {
            this.maybeAutoUnlock();
          }
        } else if (op === 'unlock_result') {
          const zh = windowEnv.isChinese;
          const ok: boolean = readBool(obj, 'ok', false);
          const reasonCode: number = Math.trunc(readNumber(obj, 'reason', 0));
          this.unlockBusy = false;
          this.unlockError = ok ? null : unlockResultError(zh, reasonCode);
          const pending: PendingUnlockSave | null = this.pendingUnlockSave;
          this.pendingUnlockSave = null;
          if (ok && pending !== null) {
            const existingAuto: boolean = this.unlockVaultMeta.get(pending.hostId)?.auto ?? false;
            UnlockVault.save(pending.hostId, pending.secret, pending.isPin, existingAuto)
              .then((saved: boolean): void => {
                if (saved) {
                  this.unlockVaultMeta = UnlockVault.listMeta();
                }
              })
              .catch(() => {});
          } else if (!ok && this.unlockError !== null) {
            this.showToast(this.unlockError);
          }
        }
        break;
      }
      case RC_DOMAIN_INPUT: {
        const op: string = readString(obj, 'op', '');
        if (op === 'relative_mouse') {
          const active: boolean = readBool(obj, 'active', false);
          this.remoteRelativeMouse = active;
          if (active) {
            hostCursorStore.hideHostCursor();
          }
        } else if (op === 'touch_capability') {
          const supported: boolean = readBool(obj, 'supported', false);
          this.hostSupportsMultiTouch = supported;
          if (!supported) {
            this.confirmedTouchMonitor = -1;
          }
        } else if (op === 'ime_target') {
          if (obj['seq'] === 0 && obj['field'] === 0) {
            this.hostSupportsMultiTouch = false;
            this.gamepadDriverStatus = GDRIVER_UNKNOWN;
          }
          const rawAuto = obj['auto_ime'];
          if (
            this.autoImeListener !== null &&
            rawAuto !== undefined &&
            rawAuto !== null &&
            typeof rawAuto === 'object'
          ) {
            const autoObj: JsonRecord = rawAuto as JsonRecord;
            this.autoImeListener({
              open: readBool(autoObj, 'open', false),
              field: Math.trunc(readNumber(autoObj, 'field', 0)),
              x: readNumber(autoObj, 'x', 0),
              y: readNumber(autoObj, 'y', 0),
              openedBar: readBool(autoObj, 'opened_bar', false),
              closeBar: readBool(autoObj, 'close_bar', false),
            });
          }
        } else if (op === 'ime_chord_text') {
          if (this.imeChordTextListener !== null) {
            this.imeChordTextListener(
              Math.trunc(readNumber(obj, 'generation', 0)),
              readString(obj, 'text', ''),
            );
          }
        } else if (op === 'confirmed_tap') {
          if (this.confirmedTapListener !== null) {
            this.confirmedTapListener(readNumber(obj, 'x', 0), readNumber(obj, 'y', 0));
          }
        } else if (op === 'toggle_keyboard') {
          if (this.toggleKeyboardListener !== null) {
            this.toggleKeyboardListener();
          }
        } else if (op === 'gamepad_rumble') {
          this.gamepadController?.onRumble(
            Math.trunc(readNumber(obj, 'slot', 0)),
            Math.trunc(readNumber(obj, 'large_motor', 0)),
            Math.trunc(readNumber(obj, 'small_motor', 0)),
          );
        } else if (op === 'gamepad_driver') {
          const status: number = Math.trunc(readNumber(obj, 'status', 0));
          const errMsg: string = readString(obj, 'error', '');
          const prevStatus: number = this.gamepadDriverStatus;
          this.gamepadDriverStatus = status;
          this.gamepadDriverError = errMsg;
          if (status === GDRIVER_NOT_INSTALLED || status === GDRIVER_FAILED) {
            this.gamepadDriverBannerDismissed = false;
          }
          const zh = windowEnv.isChinese;
          if (status === GDRIVER_INSTALLED && prevStatus !== GDRIVER_UNKNOWN && prevStatus !== GDRIVER_INSTALLED) {
            this.showToast(Texts.gamepadGamepadDriverInstalled(zh));
          } else if (status === GDRIVER_FAILED) {
            const msg: string = errMsg.length > 0
              ? `${Texts.gamepadGamepadDriverFailed(zh)}: ${localizeNativeMessage(zh, errMsg)}`
              : Texts.gamepadGamepadDriverFailed(zh);
            this.showToast(msg);
          }
        }
        break;
      }
      default:
        break;
    }
  }

  private handleNativeBinary(kind: number, sessionToken: number, metaJson: string, data: ArrayBuffer): void {
    if (sessionToken === 0 || sessionToken !== this.activeSessionToken) {
      return;
    }
    const meta = parseJsonObject(quoteU64Fields(metaJson));
    if (meta === null) {
      return;
    }
    if (kind === RC_BIN_CLIPBOARD) {
      const format: number = Math.trunc(readNumber(meta, 'format', 0));
      const fingerprint = readString(meta, 'fingerprint');
      this.clipboardSync?.remote(sessionToken, format, new Uint8Array(data), (): void => {
        dispatchU64Command({ 'op': 'clipboard_applied', 'token': sessionToken, 'fingerprint': fingerprint });
      });
      return;
    }
    if (kind === RC_BIN_APP_ICON) {
      const appKey: string = readString(meta, 'app_key', '');
      if (appKey.length > 0 && data.byteLength > 0) {
        this.pendingAppIcons.set(appKey, data.slice(0));
        this.scheduleCoalescedDecode();
      }
      return;
    }
    if (kind === RC_BIN_WINDOW_THUMB) {
      const hwndKey = readString(meta, 'hwnd');
      if (hwndKey.length > 0 && data.byteLength > 0) {
        if (this.pendingWindowThumbs.has(hwndKey)) {
          this.pendingWindowThumbs.delete(hwndKey);
        }
        this.pendingWindowThumbs.set(hwndKey, data.slice(0));
        while (this.pendingWindowThumbs.size > MAX_WINDOW_THUMBS) {
          const oldestKey: string | undefined = this.pendingWindowThumbs.keys().next().value;
          if (oldestKey === undefined) {
            break;
          }
          this.pendingWindowThumbs.delete(oldestKey);
        }
        this.scheduleCoalescedDecode();
      }
      return;
    }
    if (kind === RC_BIN_CURSOR_SHAPE) {
      const id: number = Math.trunc(readNumber(meta, 'id', 0));
      const width: number = Math.trunc(readNumber(meta, 'width', 0));
      const height: number = Math.trunc(readNumber(meta, 'height', 0));
      if (width > 0 && height > 0 && data.byteLength >= width * height * 4) {
        const glyph: CursorGlyph = {
          width,
          height,
          displayWidth: Math.max(1, Math.trunc(readNumber(meta, 'disp_w', width))),
          displayHeight: Math.max(1, Math.trunc(readNumber(meta, 'disp_h', height))),
          hotX: Math.trunc(readNumber(meta, 'hot_x', 0)),
          hotY: Math.trunc(readNumber(meta, 'hot_y', 0)),
        };
        this.pendingCursorShapes.set(id, {
          id,
          glyph,
          data: data.slice(0),
          cursorGen: hostCursorStore.getSessionGeneration(),
        });
        this.scheduleCoalescedDecode();
      }
    }
  }

  private scheduleCoalescedDecode(): void {
    if (this.decodeTimer >= 0) {
      return;
    }
    this.decodeTimer = setTimeout((): void => {
      this.decodeTimer = -1;
      this.drainPendingBinaryDecodes();
    }, DECODE_COALESCE_MS);
  }

  private clearDecodeTimer(): void {
    if (this.decodeTimer >= 0) {
      clearTimeout(this.decodeTimer);
      this.decodeTimer = -1;
    }
    this.pendingAppIcons.clear();
    this.pendingWindowThumbs.clear();
    this.pendingCursorShapes.clear();
  }

  private drainPendingBinaryDecodes(): void {
    const gen: number = this.sessionGeneration;

    if (this.pendingCursorShapes.size > 0) {
      const cursors: PendingCursorDecode[] = Array.from(this.pendingCursorShapes.values());
      this.pendingCursorShapes.clear();
      for (let i = 0; i < cursors.length; i++) {
        this.decodeCursorShapeAsync(cursors[i]);
      }
    }

    if (this.pendingAppIcons.size > 0) {
      const icons: Array<[string, ArrayBuffer]> = Array.from(this.pendingAppIcons.entries());
      this.pendingAppIcons.clear();
      for (let i = 0; i < icons.length; i++) {
        this.decodeAppIconAsync(gen, icons[i][0], icons[i][1]);
      }
    }

    if (this.pendingWindowThumbs.size > 0) {
      const thumbs: Array<[string, ArrayBuffer]> = Array.from(this.pendingWindowThumbs.entries());
      this.pendingWindowThumbs.clear();
      for (let i = 0; i < thumbs.length; i++) {
        this.decodeWindowThumbAsync(gen, thumbs[i][0], thumbs[i][1]);
      }
    }
  }

  private decodeCursorShapeAsync(item: PendingCursorDecode): void {
    const opts: image.InitializationOptions = {
      size: { width: item.glyph.width, height: item.glyph.height },
      srcPixelFormat: image.PixelMapFormat.RGBA_8888,
      pixelFormat: image.PixelMapFormat.RGBA_8888,
      alphaType: image.AlphaType.UNPREMUL,
    };
    image.createPixelMap(item.data, opts)
      .then((pm: image.PixelMap): void => {
        hostCursorStore.putDecodedGlyph(item.cursorGen, item.id, item.glyph, pm);
      })
      .catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to decode cursor glyph %{public}d', item.id);
      });
  }

  private scheduleHubAssetsBump(): void {
    if (this.hubAssetsBumpTimer >= 0) {
      return;
    }
    this.hubAssetsBumpTimer = setTimeout((): void => {
      this.hubAssetsBumpTimer = -1;
      this.hubAssetsRevision += 1;
    }, DECODE_COALESCE_MS);
  }

  private clearHubAssetsBumpTimer(): void {
    if (this.hubAssetsBumpTimer >= 0) {
      clearTimeout(this.hubAssetsBumpTimer);
      this.hubAssetsBumpTimer = -1;
    }
  }

  private decodeAppIconAsync(gen: number, appKey: string, data: ArrayBuffer): void {
    const src: image.ImageSource = image.createImageSource(data);
    src.createPixelMap({ desiredPixelFormat: image.PixelMapFormat.RGBA_8888 })
      .then(async (pm: image.PixelMap): Promise<void> => {
        if (gen !== this.sessionGeneration) {
          releasePixelMapQuietly(pm);
          return;
        }
        const dockAsset: DockIconAsset = await DockIconNormalizer.normalize(pm);
        if (gen !== this.sessionGeneration) {
          releasePixelMapQuietly(pm);
          if (dockAsset.bitmap !== pm) {
            releasePixelMapQuietly(dockAsset.bitmap);
          }
          return;
        }
        const prevApp: image.PixelMap | undefined = this.appIcons.get(appKey);
        const prevDock: DockIconAsset | undefined = this.dockIcons.get(appKey);
        if (prevApp !== undefined) {
          this.appIcons.delete(appKey);
        }
        if (prevDock !== undefined) {
          this.dockIcons.delete(appKey);
        }
        this.appIcons.set(appKey, pm);
        this.dockIcons.set(appKey, dockAsset);
        while (this.appIcons.size > MAX_APP_ICONS) {
          const oldestKey: string | undefined = this.appIcons.keys().next().value;
          if (oldestKey === undefined) {
            break;
          }
          const evictedApp: image.PixelMap | undefined = this.appIcons.get(oldestKey);
          const evictedDock: DockIconAsset | undefined = this.dockIcons.get(oldestKey);
          this.appIcons.delete(oldestKey);
          this.dockIcons.delete(oldestKey);
          if (evictedApp !== undefined) {
            releasePixelMapQuietly(evictedApp);
          }
          if (evictedDock !== undefined && evictedDock.bitmap !== evictedApp) {
            releasePixelMapQuietly(evictedDock.bitmap);
          }
        }
        this.scheduleHubAssetsBump();
        if (prevApp !== undefined && prevApp !== pm) {
          releasePixelMapQuietly(prevApp);
        }
        if (prevDock !== undefined && prevDock.bitmap !== dockAsset.bitmap && prevDock.bitmap !== prevApp) {
          releasePixelMapQuietly(prevDock.bitmap);
        }
      })
      .catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to decode appIcon for %{public}s', appKey);
      })
      .finally((): void => {
        src.release().catch(() => {});
      });
  }

  private decodeWindowThumbAsync(gen: number, hwndKey: string, data: ArrayBuffer): void {
    const src: image.ImageSource = image.createImageSource(data);
    src.createPixelMap({ desiredPixelFormat: image.PixelMapFormat.RGBA_8888 })
      .then((pm: image.PixelMap): void => {
        if (gen !== this.sessionGeneration) {
          releasePixelMapQuietly(pm);
          return;
        }
        const prev: image.PixelMap | undefined = this.windowThumbs.get(hwndKey);
        if (prev !== undefined) {
          this.windowThumbs.delete(hwndKey);
        }
        this.windowThumbs.set(hwndKey, pm);
        while (this.windowThumbs.size > MAX_WINDOW_THUMBS) {
          const oldestKey: string | undefined = this.windowThumbs.keys().next().value;
          if (oldestKey === undefined) {
            break;
          }
          const evictedPm: image.PixelMap | undefined = this.windowThumbs.get(oldestKey);
          this.windowThumbs.delete(oldestKey);
          if (evictedPm !== undefined) {
            releasePixelMapQuietly(evictedPm);
          }
        }
        this.scheduleHubAssetsBump();
        if (prev !== undefined && prev !== pm) {
          releasePixelMapQuietly(prev);
        }
      })
      .catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to decode windowThumb for %{public}s', hwndKey);
      })
      .finally((): void => {
        src.release().catch(() => {});
      });
  }

  private releaseAllHubAssets(): void {
    const released: Set<image.PixelMap> = new Set<image.PixelMap>();
    this.appIcons.forEach((pm: image.PixelMap): void => {
      released.add(pm);
    });
    this.dockIcons.forEach((asset: DockIconAsset): void => {
      released.add(asset.bitmap);
    });
    this.windowThumbs.forEach((pm: image.PixelMap): void => {
      released.add(pm);
    });
    this.appIcons.clear();
    this.dockIcons.clear();
    this.windowThumbs.clear();
    this.hubAssetsRevision += 1;
    released.forEach((pm: image.PixelMap): void => {
      releasePixelMapQuietly(pm);
    });
  }

  // ---- Session & Layer Actions ----

  connectDevice(device: DeviceItem, displayOverride: string = ''): void {
    this.ensureInitialized();
    if (this.initError !== null) { this.showToast(this.initError); return; }
    this.resetSessionStateInternal();

    const token: number = this.nextSessionToken++;
    this.activeSessionToken = token;
    this.sessionGeneration += 1;

    const quality: QualityPrefs = appPrefsStore.loadDeviceQualityPrefs(device.id, this.quality.showStatsHud);
    const knownMac: boolean = appPrefsStore.loadHostMac(device.id);

    this.activeDevice = device;
    this.quality = quality;
    this.hostMac = knownMac;
    this.hostLinux = false;
    this.layer = AppLayer.Hub;
    this.sessionPhase = SessionPhase.Connecting;
    this.sessionMessage = '';

    const spec: PhoneDisplaySpec = this.phoneSpec;
    RcNative.mediaBegin(token);
    const connectCmd: Record<string, string | number | boolean> = {
      'op': 'connect',
      'id': device.id,
      'fit_w': 3840,
      'fit_h': 2160,
      'fps': 60,
      'relay_only': quality.relayOnly,
      'relay_tcp': quality.relayTcp,
      'screen_w': spec.width,
      'screen_h': spec.height,
      'screen_hz': spec.hz,
      'watch_windows': WATCH_WINDOWS_HUB,
      'token': token,
    };
    if (displayOverride.length > 0) {
      connectCmd['display_override'] = displayOverride;
    }
    const resp: JsonRecord | null = dispatchControlResp(connectCmd);
    const ok: boolean = resp !== null && readBool(resp, 'ok', false);
    if (!ok) {
      RcNative.mediaEnd(token);
      const err: string = resp !== null ? readString(resp, 'error', 'connect failed') : 'connect failed';
      this.sessionPhase = SessionPhase.Error;
      this.sessionMessage = localizeNativeMessage(windowEnv.isChinese, err);
    } else {
      dispatchControl({
        'op': 'set_quality',
        'fit_w': 0,
        'fit_h': 0,
        'short_side': HUB_PREVIEW_SHORT,
        'fps': HUB_PREVIEW_FPS,
        'kbps': HUB_PREVIEW_KBPS,
        'yuv444': false,
        'auto_fps': false,
      });
    }
    this.syncSessionService();
  }

  private applyView(view: RpcObject): void {
    const session = view['session'] as RpcObject | null;
    if (session === null || session['token'] !== this.activeSessionToken) { return; }
    this.layer = view['layer'] === 'fullscreen' ? AppLayer.Fullscreen : AppLayer.Hub;
    this.controlPage = session['page'] as string | null;
  }

  sessionUi(event: RpcObject): RpcObject {
    const result = mobileRpc({ 'op': 'ui_session', 'token': this.activeSessionToken, 'event': event });
    if (result['view']) { this.applyView(result['view'] as RpcObject); }
    const commits = result['commits'] as RpcObject | undefined;
    if (commits) {
      for (const ctl of Object.keys(commits)) { this.commitVolume(ctl, commits[ctl] as number); }
    }
    return result;
  }

  disconnectSession(): void {
    const token = this.activeSessionToken;
    if (token !== 0) {
      const result = mobileRpc({ 'op': 'ui_disconnect', 'token': token });
      if (result['ok'] !== true && this.sessionPhase !== SessionPhase.Error) { return; }
      RcNative.mediaEnd(token);
    }
    this.resetSessionStateInternal();
    this.layer = AppLayer.Devices;
  }

  enterFullscreen(windowItem?: RunningWindowItem | null): void {
    if (this.sessionUi({ 'action': 'fullscreen', 'hwnd': windowItem?.id ?? '0' })['ok'] !== true) { return; }
    const prevActiveWindow: RunningWindowItem | null = this.activeWindow;
    if (windowItem !== undefined && windowItem !== null) {
      this.activeWindow = windowItem;
      dispatchU64Command({ 'op': 'focus_window', 'hwnd': windowItem.id });
    } else {
      this.activeWindow = null;
      if (prevActiveWindow !== null) {
        dispatchControl({ 'op': 'focus_window', 'hwnd': 0 });
      }
    }
    dispatchControl({ 'op': 'set_watch_windows', 'mode': WATCH_WINDOWS_OFF });
    this.deferLayerQuality(ENTER_FULLSCREEN_QUALITY_DELAY_MS);
  }

  exitFullscreen(): void {
    if (this.sessionUi({ 'action': 'hub' })['ok'] !== true) { return; }
    const prevActiveWindow: RunningWindowItem | null = this.activeWindow;
    this.virtualGamepadOpen = false;
    this.virtualKbmOpen = false;
    this.gamepadController?.setVirtualActive(false);
    this.activeWindow = null;
    dispatchControl({ 'op': 'release_all' });
    if (prevActiveWindow !== null) {
      dispatchControl({ 'op': 'focus_window', 'hwnd': 0 });
    }
    dispatchControl({ 'op': 'set_watch_windows', 'mode': WATCH_WINDOWS_HUB });
    this.deferLayerQuality(EXIT_FULLSCREEN_QUALITY_DELAY_MS);
  }

  backToDevices(): void {
    this.disconnectSession();
  }

  private resetSessionStateInternal(): void {
    this.activeSessionToken = 0;
    this.controlPage = null;
    this.sessionGeneration += 1;
    this.clearDecodeTimer();
    this.clearHubAssetsBumpTimer();
    this.clearDeferredQualityTimer();
    this.clearPrivacyTimeoutTimer();
    this.confirmedTouchMonitor = -1;
    this.pendingUnlockSave = null;
    this.releaseAllHubAssets();
    hostCursorStore.reset();
    liveStatsStore.reset();
    this.clipboardSync?.session(null);
    this.gamepadController?.disconnectAll();

    this.activeDevice = null;
    this.sessionPhase = SessionPhase.Idle;
    this.sessionMessage = '';
    this.syncSessionService();
    this.monitors = [];
    this.currentMonitorIndex = 0;
    this.windows = [];
    this.activeWindow = null;
    this.vdriverStatus = VDRIVER_NOT_INSTALLED;
    this.vdriverError = '';
    this.vdisplayError = null;
    this.gamepadDriverStatus = GDRIVER_UNKNOWN;
    this.gamepadDriverError = '';
    this.gamepadDriverBannerDismissed = false;
    this.virtualGamepadOpen = false;
    this.virtualKbmOpen = false;
    this.physicalGamepadCount = 0;
    this.privacyScreen = false;
    this.privacyPhysical = false;
    this.privacyAllowed = false;
    this.privacyNotice = '';
    this.pendingPrivacy = null;
    this.remoteLocked = false;
    this.remoteCanUnlock = false;
    this.unlockBusy = false;
    this.unlockError = null;
    this.vdisplayPref = new VdisplayPref();
    this.sessionMonitorDpi = new Map<string, number>();
    this.createDisplayOpen = false;
    this.createDisplayForNoDisplay = false;
    this.noDisplayDismissed = false;
    this.hintCode = 0;
    this.hintMessage = '';
    this.hasFirstFrame = false;
    this.streamMeta = new StreamMeta();
    this.hostSupportsMultiTouch = false;
    this.hostMac = false;
    this.hostLinux = false;
    this.quality = new QualityPrefs({ showStatsHud: this.quality.showStatsHud });
    this.remoteRelativeMouse = false;
    this.autoUnlockAttemptedToken = 0;
  }

  // ---- Devices, Relay, Trust, Paste & Diagnostics ----

  triggerScan(): void {
    dispatchControl({ 'op': 'trigger_scan' });
  }

  async pasteCode(rawCode: string): Promise<void> {
    const trimmed: string = rawCode.trim();
    const zh = windowEnv.isChinese;
    if (trimmed.length === 0) {
      this.pasteFeedback = { ok: false, message: Texts.devicesPasteEmptyError(zh) };
      return;
    }
    this.pasteBusy = true;
    try {
      const resultJson: string = await RcNative.dispatchJsonAsync(JSON.stringify({
        'op': 'paste_code',
        'text': trimmed,
      }));
      let ok: boolean = false;
      let message: string = Texts.devicesPasteParseError(zh);
      if (resultJson && resultJson.length > 0) {
        try {
          const parsed: Record<string, Object> = JSON.parse(resultJson) as Record<string, Object>;
          ok = parsed['ok'] === true;
          if (typeof parsed['message'] === 'string' && (parsed['message'] as string).length > 0) {
            message = localizeNativeMessage(zh, parsed['message'] as string);
          }
        } catch {
          message = localizeNativeMessage(zh, resultJson);
        }
      }
      this.pasteFeedback = { ok, message };
    } finally {
      this.pasteBusy = false;
    }
  }

  clearPasteFeedback(): void {
    this.pasteFeedback = null;
  }

  renameDevice(idHex: string, newName: string): void {
    const cleaned: string = newName.replace(/[\t\r\n]/g, ' ').trim().slice(0, MAX_REMOTE_DEVICE_NAME_LEN);
    dispatchControl({ 'op': 'rename_device', 'id': idHex, 'alias': cleaned });
  }

  rememberDevice(idHex: string): void {
    dispatchControl({ 'op': 'remember_device', 'id': idHex });
  }

  forgetDevice(idHex: string): void {
    dispatchControl({ 'op': 'forget_device', 'id': idHex });
    this.removeUnlockCredential(idHex, true);
    this.clearDeviceKbmOpen(idHex);
  }

  agreeRemember(idHex: string): void {
    dispatchControl({ 'op': 'respond_remember', 'id': idHex, 'accept': true });
  }

  refuseRemember(idHex: string): void {
    dispatchControl({ 'op': 'respond_remember', 'id': idHex, 'accept': false });
  }

  cancelRemember(idHex: string): void {
    dispatchControl({ 'op': 'cancel_remember', 'id': idHex });
  }

  retryDevice(idHex: string): void {
    dispatchControl({ 'op': 'retry_device', 'id': idHex });
  }

  private async relayCommand(command: JsonRecord): Promise<JsonRecord | null> {
    const zh = windowEnv.isChinese;
    try {
      const reply = parseJsonObject(await RcNative.dispatchJsonAsync(JSON.stringify(command)));
      if (reply !== null && reply['ok'] === true) {
        return reply;
      }
      this.showToast(reply === null ? Texts.filesTextActionFailed(zh) :
        localizeNativeMessage(zh, readString(reply, 'error', Texts.filesTextActionFailed(zh))));
    } catch {
      this.showToast(Texts.filesTextActionFailed(zh));
    }
    return null;
  }

  async setPublicRelays(enabled: boolean): Promise<void> {
    await this.relayCommand({ 'op': 'set_public_relays', 'enabled': enabled });
  }

  async setOwnRelayEnabled(url: string, enabled: boolean): Promise<void> {
    await this.relayCommand({ 'op': 'set_own_relay_enabled', 'url': url, 'enabled': enabled });
  }

  async setPrimaryRelay(url: string): Promise<void> {
    await this.relayCommand({ 'op': 'set_primary_relay', 'url': url });
  }

  async removeOwnRelay(url: string): Promise<void> {
    await this.relayCommand({ 'op': 'remove_own_relay', 'url': url });
  }

  async undoRemoveOwnRelay(url: string): Promise<void> {
    await this.relayCommand({ 'op': 'undo_remove_own_relay', 'url': url });
  }

  async claimOwnRelay(code: string): Promise<boolean> {
    const reply = await this.relayCommand({ 'op': 'claim_own_relay', 'code': code.trim() });
    if (reply === null) {
      return false;
    }
    this.showToast(Texts.settingsRelayAddedPrefix(windowEnv.isChinese) + readString(reply, 'host'));
    return true;
  }

  probeOwnRelays(watch: boolean | null = null): Promise<void> {
    // Native async work runs on a pool; rapid open/close must leave the last watch in effect.
    this.relayProbeRequest = this.relayProbeRequest.then(async () => {
      await this.relayCommand({ 'op': 'probe_own_relays', 'watch': watch });
    });
    return this.relayProbeRequest;
  }

  private async restoreEasyTier(): Promise<boolean> {
    try {
      const room = await restoreRoom(appPrefsStore, sealRoomCode, openRoomCode,
        (value: string): EasyTierRoom | null => easyTierRooms.decode(value));
      this.savedRoomCode = room === null ? '' : JSON.stringify(room);
      const enabled = room !== null && appPrefsStore.readRoomPrefs().enabled && this.initError === null;
      const applied = !enabled || this.applyNativeRoom(this.savedRoomCode);
      this.easyTier = new EasyTierState({ installed: true, enabled: enabled && applied, room });
      if (!applied) {
        return this.easyTierFailure(false);
      }
      return true;
    } catch {
      return this.easyTierFailure(true);
    }
  }

  private applyNativeRoom(code: string): boolean {
    try {
      const resp: JsonRecord | null = dispatchControlResp({ 'op': 'set_easytier', 'code': code });
      return resp !== null && readBool(resp, 'ok', false);
    } catch {
      return false;
    }
  }

  private easyTierFailure(storage: boolean): boolean {
    const en = windowEnv.effectiveLang === 'en';
    const message = storage
      ? (en ? 'EasyTier secure storage is unavailable.' : 'EasyTier 安全存储不可用')
      : (en ? 'EasyTier settings were saved but could not be applied.' : 'EasyTier 配置已保存，但未能生效');
    this.showToast(message);
    return false;
  }

  setEasyTier(room: EasyTierRoom | null, enabled: boolean): Promise<boolean> {
    this.easyTierWork = this.easyTierWork.then(() => this.applyEasyTier(room, enabled));
    return this.easyTierWork;
  }

  private async applyEasyTier(input: EasyTierRoom | null, enabled: boolean): Promise<boolean> {
    const room = input ?? this.easyTier.room;
    if (enabled && room === null) { return false; }
    const effectiveCode = room === null ? '' : JSON.stringify(room);
    try {
      let encrypted: string | undefined = undefined;
      if (room !== null && effectiveCode !== this.savedRoomCode) {
        encrypted = await sealRoomCode(effectiveCode);
      }
      await appPrefsStore.writeRoomPrefs(encrypted, enabled, encrypted !== undefined);
    } catch {
      return this.easyTierFailure(true);
    }
    this.savedRoomCode = effectiveCode;
    const ok = this.applyNativeRoom(enabled ? effectiveCode : '');
    if (!ok) {
      this.easyTier = new EasyTierState({ installed: true, enabled: enabled ? false : this.easyTier.enabled, room });
      return this.easyTierFailure(false);
    }
    this.easyTier = new EasyTierState({ installed: true, enabled, room });
    return true;
  }

  setEasyTierIpv6(enabled: boolean): void { this.setMobilePref('easytier_ipv6', enabled); }



  async runNetworkDiagnosis(netInfoJson?: string): Promise<void> {
    this.networkCheck = NETWORK_CHECK_RUNNING;
    try {
      const payload: string = (netInfoJson !== undefined && netInfoJson.length > 0 && netInfoJson !== '{}')
        ? netInfoJson
        : (this.networkWatcher !== null ? await this.networkWatcher.getDoctorNetInfoJson() : '{}');
      const raw: string = await RcNative.dispatchJsonAsync(JSON.stringify({
        'op': 'diagnose_network',
        'net_info_json': payload,
        'platform': 'harmonyos',
      }));
      const envelope: JsonRecord | null = parseJsonObject(raw);
      const reportObj: JsonRecord | null = envelope !== null ? asRecord(envelope['report']) : null;
      const report: NetworkCheckReport | null = envelope !== null && readBool(envelope, 'ok', false) && reportObj !== null
        ? parseNetworkCheckReport(reportObj)
        : null;
      if (report !== null) {
        this.networkCheck = { kind: 'done', report };
      } else {
        const errMsg: string = envelope !== null ? readString(envelope, 'error', raw || 'Network check failed') : (raw || 'Network check failed');
        this.networkCheck = { kind: 'failed', message: errMsg };
      }
    } catch (e) {
      this.networkCheck = { kind: 'failed', message: String(e) };
    }
  }

  // ---- Monitors, Windows & Virtual Displays ----

  selectMonitor(index: number): void {
    const monitor = this.monitors.find((m: MonitorInfo): boolean => m.index === index);
    if (!monitor) { return; }
    const resolved = this.sessionUi({ 'action': 'resolve_display', 'id': monitor.id })['index'];
    if (resolved !== index || this.sessionUi({ 'action': 'focus', 'hwnd': '0' })['ok'] !== true) { return; }
    const changed: boolean = index !== this.currentMonitorIndex;
    this.activeWindow = null;
    this.currentMonitorIndex = index;
    if (changed) {
      if (this.hostSupportsMultiTouch) {
        this.sendTouchFrame([]);
      }
      RcNative.mediaMarkStreamSwitch(this.activeSessionToken);
    }
    dispatchControl({ 'op': 'select_monitor', 'index': index });
  }

  setMonitorDpi(monitorId: string, dpiPercent: number): void {
    const nextMap: Map<string, number> = new Map<string, number>(this.sessionMonitorDpi);
    if (dpiPercent <= 0) {
      nextMap.delete(monitorId);
    } else {
      nextMap.set(monitorId, dpiPercent);
    }
    this.sessionMonitorDpi = nextMap;
    dispatchControl({ 'op': 'set_monitor_dpi', 'id': monitorId, 'dpi': dpiPercent });
  }

  setRememberMonitorDpi(enabled: boolean): void {
    if (this.activeDevice === null) {
      return;
    }
    if (!enabled) {
      this.sessionMonitorDpi = new Map<string, number>();
    }
    this.vdisplayPref = this.vdisplayPref.copy({ rememberMonitorDpi: enabled });
    dispatchControl({ 'op': 'set_remember_monitor_dpi', 'id': this.activeDevice.id, 'token': this.activeSessionToken, 'enabled': enabled });
  }

  focusWindowForPreview(hwnd: string): void {
    if (this.sessionUi({ 'action': 'focus', 'hwnd': hwnd })['ok'] !== true) { return; }
    const win = this.windows.find((w: RunningWindowItem): boolean => w.id === hwnd) ?? null;
    this.activeWindow = win;
    if (win && this.monitors.some((m: MonitorInfo): boolean => m.index === win.monitor)) {
      this.currentMonitorIndex = win.monitor;
    }
    dispatchU64Command({ 'op': 'focus_window_for_preview', 'token': this.activeSessionToken, 'hwnd': hwnd });
  }

  moveWindowToMonitor(hwnd: string, monitorIndex: number): void {
    const targetIdx: number = Math.max(0, Math.min(255, Math.trunc(monitorIndex)));
    const nextWindows: RunningWindowItem[] = [];
    let updated: boolean = false;
    for (let i = 0; i < this.windows.length; i++) {
      const w: RunningWindowItem = this.windows[i];
      if (w.id === hwnd) {
        const moved: RunningWindowItem = w.copy({ monitor: targetIdx, minimized: false });
        nextWindows.push(moved);
        if (this.activeWindow !== null && this.activeWindow.id === hwnd) {
          this.activeWindow = moved;
        }
        updated = true;
      } else {
        nextWindows.push(w);
      }
    }
    if (updated) {
      this.windows = nextWindows;
    }
    dispatchU64Command({
      'op': 'move_window_to_monitor',
      'hwnd': hwnd,
      'monitor': targetIdx,
    });
  }

  openCreateDisplay(forNoDisplay: boolean = false): void {
    this.vdisplayError = null;
    this.createDisplayForNoDisplay = forNoDisplay;
    this.createDisplayOpen = true;
  }

  closeCreateDisplay(): void {
    if (this.createDisplayForNoDisplay) {
      this.noDisplayDismissed = true;
    }
    this.createDisplayOpen = false;
    this.createDisplayForNoDisplay = false;
  }

  private maybeAutoOpenNoDisplay(): void {
    if (
      this.sessionPhase === SessionPhase.Connected &&
      this.hintCode === HINT_NO_DISPLAY &&
      this.vdriverStatus === VDRIVER_INSTALLED &&
      !this.vdisplayPref.hasAuto &&
      !this.noDisplayDismissed &&
      !this.createDisplayOpen &&
      !this.hostMac
    ) {
      this.openCreateDisplay(true);
    }
  }

  dismissNoDisplay(): void {
    this.noDisplayDismissed = true;
    this.createDisplayOpen = false;
    this.createDisplayForNoDisplay = false;
  }

  createVirtualDisplay(
    followController: boolean,
    width: number,
    height: number,
    hz: number,
    markHasAuto: boolean,
    isAutoKind: boolean,
  ): void {
    if (this.activeDevice === null) {
      return;
    }
    this.vdisplayError = null;
    dispatchControl({
      'op': 'create_virtual_display',
      'id': this.activeDevice.id,
      'follow_controller': followController,
      'width': width,
      'height': height,
      'hz': hz,
      'mark_has_auto': markHasAuto,
      'is_auto_kind': isAutoKind,
    });
  }

  closeVirtualDisplay(id: string): void {
    dispatchControl({ 'op': 'close_virtual_display', 'id': id });
  }

  /** The virtual displays as the whole desktop, or next to the physical ones. */
  setVirtualMain(on: boolean): void {
    this.vdisplayError = null;
    dispatchControl({
      'op': 'set_virtual_main',
      'on': on,
      'width': this.phoneSpec.width,
      'height': this.phoneSpec.height,
      'hz': this.phoneSpec.hz,
    });
    this.showToast(Texts.displayVdRoleSwitching(windowEnv.isChinese));
  }

  installVirtualDisplayDriver(): void {
    dispatchControl({ 'op': 'install_virtual_display_driver' });
  }

  // ---- Quality, Audio, Privacy & Unlock ----

  private applyMobilePrefs(result: RpcObject): void {
    if (result['migrated'] !== true) { return; }
    const p = result['prefs'] as RpcObject;
    this.touchMode = p['touch_mode'] as TouchMode;
    const orient = p['fullscreen_orientation'] as FullscreenOrientation;
    if (orient !== this.fullscreenOrientation && this.layer === AppLayer.Fullscreen) { setPreferredOrientation(orient); }
    this.fullscreenOrientation = orient;
    this.nativeMultiTouch = p['native_multi_touch'] === true;
    this.scrollSpeedPct = p['scroll_speed_pct'] as number;
    this.trackpadSensitivityPct = p['trackpad_sensitivity_pct'] as number;
    this.easyTierIpv6 = p['easytier_ipv6'] as boolean;
    const clipboard = p['clipboard_sync_enabled'] === true;
    if (clipboard !== this.clipboardSyncEnabled) { this.clipboardSync?.enabled(clipboard); }
    this.clipboardSyncEnabled = clipboard;
    this.quality = appPrefsStore.loadDeviceQualityPrefs(this.activeDevice?.id ?? null, p['show_stats_hud'] === true);
  }

  private setMobilePref(key: string, value: string | boolean | number): void {
    const setting: RpcObject = {};
    setting[key] = value;
    const result = mobileRpc({ 'op': 'set_mobile_pref', 'setting': setting });
    if (result['ok'] === true) { this.applyMobilePrefs(mobileRpc({ 'op': 'get_mobile_prefs' })); }
    else { this.showToast(String(result['error'])); }
  }

  private saveStream(patch: RpcObject): void {
    const result = mobileRpc({ 'op': 'get_mobile_prefs' });
    if (result['migrated'] !== true) { this.showToast(String(result['error'] ?? 'Preferences unavailable')); return; }
    const p = result['prefs'] as RpcObject;
    const id = this.activeDevice?.id ?? null;
    const devices = p['device_streams'] as RpcObject;
    const overrides: RpcObject = id === null ? p['stream_defaults'] as RpcObject : (devices[id] as RpcObject ?? {});
    for (const k of Object.keys(patch)) { overrides[k] = patch[k]; }
    const saved = mobileRpc({ 'op': 'set_mobile_stream', 'peer': id, 'overrides': overrides });
    if (saved['ok'] === true) { this.quality = appPrefsStore.loadDeviceQualityPrefs(id, this.quality.showStatsHud); }
    else { this.showToast(String(saved['error'])); }
  }

  updateQuality(next: QualityPrefs): void {
    const changed: RpcObject = {};
    if (next.resPreset !== this.quality.resPreset) { changed['res'] = next.resPreset; }
    if (next.fpsPreset !== this.quality.fpsPreset) { changed['fps'] = next.fpsPreset; }
    if (next.mbpsPreset !== this.quality.mbpsPreset) { changed['mbps'] = next.mbpsPreset; }
    if (Object.keys(changed).length > 0) { this.saveStream(changed); }
    this.applyQualityToNative();
  }

  setRelayOnly(relayOnly: boolean): void {
    this.saveStream({ 'relay_only': relayOnly });
    if (this.quality.relayOnly === relayOnly) { dispatchControl({ 'op': 'set_relay_only', 'relay_only': relayOnly }); }
  }

  setRelayTcp(relayTcp: boolean): void {
    this.saveStream({ 'relay_tcp': relayTcp });
    if (this.quality.relayTcp === relayTcp) { dispatchControl({ 'op': 'set_relay_tcp', 'relay_tcp': relayTcp }); }
  }

  setShowStatsHud(show: boolean): void { this.setMobilePref('show_stats_hud', show); }

  private deferLayerQuality(delayMs: number): void {
    this.clearDeferredQualityTimer();
    this.deferredQualityAt = Date.now() + delayMs;
    this.deferredQualityTimer = setTimeout((): void => {
      this.deferredQualityTimer = -1;
      this.deferredQualityAt = 0;
      this.applyQualityToNative();
    }, delayMs);
  }

  private clearDeferredQualityTimer(): void {
    if (this.deferredQualityTimer >= 0) {
      clearTimeout(this.deferredQualityTimer);
      this.deferredQualityTimer = -1;
    }
    this.deferredQualityAt = 0;
  }

  private applyQualityToNative(): void {
    if (this.sessionPhase !== SessionPhase.Connected || Date.now() < this.deferredQualityAt) {
      return;
    }
    if (this.layer === AppLayer.Hub) {
      dispatchControl({
        'op': 'set_quality',
        'fit_w': 0,
        'fit_h': 0,
        'short_side': HUB_PREVIEW_SHORT,
        'fps': HUB_PREVIEW_FPS,
        'kbps': HUB_PREVIEW_KBPS,
        'yuv444': false,
        'auto_fps': false,
      });
      return;
    }
    const q: QualityPrefs = this.quality;
    let fitW: number = 0;
    let fitH: number = 0;
    let shortSide: number = 0;
    if (q.resPreset === 0) {
      fitW = 3840;
      fitH = 2160;
      shortSide = 0;
    } else if (q.resPreset === 1) {
      fitW = 0;
      fitH = 0;
      shortSide = 0;
    } else {
      fitW = 0;
      fitH = 0;
      shortSide = Math.max(480, Math.min(2160, q.resPreset));
    }
    const autoFps: boolean = q.fpsPreset === 0;
    const fps: number = autoFps ? 60 : Math.max(15, Math.min(240, q.fpsPreset));
    const kbps: number = q.mbpsPreset > 0 ? q.mbpsPreset * 1000 : 0;
    // Never ask for 4:4:4: this client does not advertise CAN_HEVC444, so the host would ignore it.
    dispatchControl({
      'op': 'set_quality',
      'fit_w': fitW,
      'fit_h': fitH,
      'short_side': shortSide,
      'fps': fps,
      'kbps': kbps,
      'yuv444': false,
      'auto_fps': autoFps,
    });
  }

  toggleAudioEnabled(): void {
    const cur: AudioState = this.audio;
    const nextEnabled: boolean = !(cur.enabled && cur.volume > 0);
    const restoredVol: number = Math.max(1, Math.min(100, cur.lastNonzeroVol > 0 ? cur.lastNonzeroVol : 100));
    this.audio = cur.copy({
      enabled: nextEnabled,
      volume: nextEnabled ? (cur.volume > 0 ? cur.volume : restoredVol) : cur.volume,
    });
    dispatchControl({ 'op': 'set_audio_enabled', 'enabled': true });
    dispatchControl({ 'op': 'toggle_audio_enabled' });
  }

  editVolume(control: string, stage: string, volume?: number): void {
    const ev: RpcObject = { 'action': 'edit', 'control': control, 'stage': stage };
    if (volume !== undefined) { ev['value'] = volume; }
    const result = this.sessionUi(ev);
    if (typeof result['commit'] === 'number') { this.commitVolume(control, result['commit'] as number); }
  }

  private commitVolume(control: string, v: number): void {
    const cur = this.audio;
    if (control === 'volume') {
      this.audio = cur.copy({ enabled: v > 0, volume: v, lastNonzeroVol: v > 0 ? v : cur.lastNonzeroVol });
      dispatchControl({ 'op': 'set_audio_volume', 'volume': v, 'commit': true });
    } else {
      this.audio = cur.copy({ hostVolume: v, hostLastNonzeroVol: v > 0 ? v : cur.hostLastNonzeroVol });
      dispatchControl({ 'op': 'set_host_audio_volume', 'volume': v, 'commit': true });
    }
  }

  toggleHostAudioMute(): void {
    const cur: AudioState = this.audio;
    const curDisp: number = cur.displayHostVolume;
    if (curDisp > 0) {
      this.audio = cur.copy({
        hostVolume: 0,
        hostLastNonzeroVol: curDisp,
      });
    } else {
      const restored: number = Math.max(1, Math.min(100, cur.hostLastNonzeroVol > 0 ? cur.hostLastNonzeroVol : 100));
      this.audio = cur.copy({
        hostVolume: restored,
      });
    }
    dispatchControl({ 'op': 'toggle_host_audio_mute' });
  }

  setAudioOptions(lossless: boolean, channels: number): void {
    const ch: number = channels === 1 ? 1 : 2;
    this.audio = this.audio.copy({ lossless, channels: ch });
    dispatchControl({ 'op': 'set_audio_options', 'lossless': lossless, 'channels': ch });
  }

  setPrivacyScreen(on: boolean): void {
    if (this.sessionPhase !== SessionPhase.Connected || !this.privacyAllowed || this.pendingPrivacy !== null) {
      return;
    }
    this.pendingPrivacy = on;
    this.privacyNotice = '';
    this.clearPrivacyTimeoutTimer();
    this.privacyTimeoutTimer = setTimeout((): void => {
      this.privacyTimeoutTimer = -1;
      if (this.pendingPrivacy !== null) {
        this.pendingPrivacy = null;
        this.privacyNotice = Texts.securityPrivacyTimeout(windowEnv.isChinese);
      }
    }, PRIVACY_TIMEOUT_MS);
    dispatchControl({ 'op': 'set_privacy_screen', 'on': on });
  }

  private clearPrivacyTimeoutTimer(): void {
    if (this.privacyTimeoutTimer >= 0) {
      clearTimeout(this.privacyTimeoutTimer);
      this.privacyTimeoutTimer = -1;
    }
  }

  setAutoPrivacy(on: boolean): void {
    if (!this.privacyAllowed || this.activeDevice === null) {
      return;
    }
    this.vdisplayPref = this.vdisplayPref.copy({ autoPrivacy: on });
    dispatchControl({ 'op': 'set_auto_privacy', 'id': this.activeDevice.id, 'token': this.activeSessionToken, 'on': on });
  }

  setPrivacyOverlay(overlay: boolean): void {
    if (
      this.activeDevice === null ||
      this.hostMac ||
      (!overlay && this.hostLinux) ||
      !this.privacyAllowed ||
      this.privacyScreen ||
      this.pendingPrivacy !== null ||
      this.vdisplayPref.privacyOverlay === overlay
    ) {
      return;
    }
    this.vdisplayPref = this.vdisplayPref.copy({ privacyOverlay: overlay });
    dispatchControl({
      'op': 'set_privacy_overlay',
      'id': this.activeDevice.id,
      'token': this.activeSessionToken,
      'overlay': overlay,
    });
  }

  setLockOnDisconnect(on: boolean): void {
    if (this.activeDevice === null || !this.privacyAllowed || this.privacyScreen) {
      return;
    }
    this.vdisplayPref = this.vdisplayPref.copy({ lockOnDisconnect: on });
    dispatchControl({ 'op': 'set_lock_on_disconnect', 'id': this.activeDevice.id, 'token': this.activeSessionToken, 'on': on });
  }

  submitUnlockPassword(secret: string, saveToVault: boolean, isPin: boolean = false): void {
    if (this.activeDevice === null || secret.length === 0) {
      return;
    }
    this.unlockBusy = true;
    this.unlockError = null;
    this.pendingUnlockSave = saveToVault
      ? { hostId: this.activeDevice.id, secret, isPin }
      : null;
    dispatchControl({ 'op': 'send_unlock', 'secret': secret, 'is_pin': isPin, 'auto': false });
  }

  unlockWithSecret(secret: string, isPin: boolean, autoUnlock: boolean = false): void {
    this.unlockBusy = true;
    this.unlockError = null;
    dispatchControl({ 'op': 'send_unlock', 'secret': secret, 'is_pin': isPin, 'auto': autoUnlock });
  }

  async unlockWithVault(hostId: string, autoUnlock: boolean = false): Promise<boolean> {
    const sessionToken: number = this.activeSessionToken;
    const entry = await UnlockVault.decrypt(hostId);
    if (entry === null) {
      if (!autoUnlock && this.activeSessionToken === sessionToken && this.activeDevice?.id === hostId) {
        this.showToast(Texts.securityUnlockCredMissing(windowEnv.isChinese));
      }
      return false;
    }
    if (this.activeSessionToken !== sessionToken || this.activeDevice?.id !== hostId) {
      return false;
    }
    this.unlockBusy = true;
    this.unlockError = null;
    dispatchControl({ 'op': 'send_unlock', 'secret': entry.secret, 'is_pin': entry.meta.isPin, 'auto': autoUnlock });
    return true;
  }

  async saveUnlockCredential(hostId: string, secret: string, isPin: boolean, auto: boolean): Promise<boolean> {
    const zh = windowEnv.isChinese;
    const ok: boolean = await UnlockVault.save(hostId, secret, isPin, auto);
    if (ok) {
      this.unlockVaultMeta = UnlockVault.listMeta();
      this.showToast(Texts.securityUnlockCredSaved(zh));
    } else {
      this.showToast(Texts.securityUnlockCredSaveFailed(zh));
    }
    return ok;
  }

  setUnlockAuto(hostId: string, auto: boolean): void {
    if (UnlockVault.setAuto(hostId, auto)) {
      this.unlockVaultMeta = UnlockVault.listMeta();
    }
  }

  removeUnlockCredential(hostId: string, silent: boolean = false): void {
    const hadMeta: boolean = this.unlockVaultMeta.has(hostId);
    if (UnlockVault.remove(hostId)) {
      this.unlockVaultMeta = UnlockVault.listMeta();
      if (!silent && hadMeta) {
        this.showToast(Texts.securityUnlockCredCleared(windowEnv.isChinese));
      }
    }
  }

  private maybeAutoUnlock(): void {
    if (this.activeDevice === null || this.autoUnlockAttemptedToken === this.activeSessionToken) {
      return;
    }
    const meta: UnlockVaultMeta | undefined = this.unlockVaultMeta.get(this.activeDevice.id);
    if (meta === undefined || !meta.auto) {
      return;
    }
    this.autoUnlockAttemptedToken = this.activeSessionToken;
    this.unlockWithVault(this.activeDevice.id, true).catch(() => {});
  }

  // ---- Input, Preferences, Gamepad & KBM ----

  sendMouseMove(x: number, y: number): void {
    if (!this.desktopInputActive) return;
    hostCursorStore.hideHostCursor();
    RcNative.feedMouse(this.activeSessionToken, RC_MOUSE_MOVE, Math.round(x), Math.round(y), 0, 0, 0, Date.now());
  }

  sendMouseDelta(dx: number, dy: number): void {
    if (!this.desktopInputActive) return;
    hostCursorStore.hideHostCursor();
    RcNative.feedMouse(this.activeSessionToken, RC_MOUSE_DELTA, 0, 0, 0, Math.round(dx), Math.round(dy), Date.now());
  }

  sendMouseButton(button: number, down: boolean): void {
    if (!this.desktopInputActive) return;
    RcNative.feedMouse(
      this.activeSessionToken,
      down ? RC_MOUSE_BUTTON_DOWN : RC_MOUSE_BUTTON_UP,
      0,
      0,
      Math.trunc(button),
      0,
      0,
      Date.now(),
    );
  }

  nativeTouchAllowed(): boolean {
    return (
      this.sessionPhase === SessionPhase.Connected &&
      this.hostSupportsMultiTouch &&
      this.confirmedTouchMonitor >= 0 &&
      this.confirmedTouchMonitor === this.currentMonitorIndex
    );
  }

  sendTouchFrame(words: number[]): void {
    if (words.length > 0 && (!this.desktopInputActive || !this.nativeTouchAllowed())) {
      return;
    }
    RcNative.feedTouch(this.activeSessionToken, words, Date.now());
  }

  feedLocalTouch(words: number[], nowMs: number): void {
    RcNative.feedTouch(this.activeSessionToken, words, Math.trunc(nowMs));
  }

  tickFrame(nowMs: number): RcNative.FrameEffects {
    return RcNative.tickFrame(this.activeSessionToken, Math.trunc(nowMs));
  }

  imeEdit(kind: number, generation: number, text: string): number {
    return RcNative.imeEdit(this.activeSessionToken, Math.trunc(kind), Math.trunc(generation), text);
  }

  bindInputSurface(config: RustSurfaceConfig | null): boolean {
    return this.dispatchJson(JSON.stringify({ op: 'input_surface', token: this.activeSessionToken, config }))?.['ok'] === true;
  }

  inputSurfaceSnapshot(): RustSurfaceSnapshot | null {
    const resp = this.dispatchJson<SurfaceSnapshotResponse>(JSON.stringify({
      op: 'input_surface_snapshot', token: this.activeSessionToken,
    }));
    return resp?.snapshot ?? null;
  }

  dispatchJson<T = JsonRecord>(payload: string): T | null {
    return parseJsonObject(RcNative.dispatchJson(payload)) as T | null;
  }

  sendPen(phase: number, x: number, y: number, pressure: number, tiltX: number, tiltY: number, flags: number): void {
    if (!this.desktopInputActive) return;
    RcNative.feedStylus(
      this.activeSessionToken,
      Math.trunc(phase),
      Math.round(x),
      Math.round(y),
      Math.round(pressure),
      Math.round(tiltX),
      Math.round(tiltY),
      Math.trunc(flags),
      Date.now(),
    );
  }

  sendWheel(delta: number, horizontal: boolean): void {
    if (!this.desktopInputActive) return;
    const rounded: number = Math.round(delta);
    RcNative.feedMouse(
      this.activeSessionToken,
      horizontal ? RC_MOUSE_WHEEL_H : RC_MOUSE_WHEEL_V,
      0,
      0,
      0,
      horizontal ? rounded : 0,
      horizontal ? 0 : rounded,
      Date.now(),
    );
  }

  sendKey(scan: number, down: boolean): void {
    if (!this.canSendSessionInput) return;
    RcNative.feedKey(this.activeSessionToken, Math.trunc(scan), down);
  }

  canInterceptKeys(): boolean {
    return RcNative.canInterceptKeys();
  }

  setKeyIntercept(on: boolean): boolean {
    return RcNative.setKeyIntercept(on);
  }

  sendText(text: string): void {
    if (!this.desktopInputActive) return;
    RcNative.feedText(this.activeSessionToken, text);
  }

  releaseAll(): void {
    dispatchControl({ 'op': 'release_all' });
  }

  imeProbe(seq: number, x: number, y: number): void {
    RcNative.imeProbe(this.activeSessionToken, seq, x, y);
  }

  setTouchMode(mode: TouchMode): void { this.setMobilePref('touch_mode', mode); }

  setNativeMultiTouch(enabled: boolean): void { this.setMobilePref('native_multi_touch', enabled); }

  setScrollSpeedPct(pct: number): void { this.setMobilePref('scroll_speed_pct', pct); }
  setTrackpadSensitivityPct(pct: number): void { this.setMobilePref('trackpad_sensitivity_pct', pct); }

  setFullscreenOrientation(orientation: FullscreenOrientation): void { this.setMobilePref('fullscreen_orientation', orientation); }

  setThemeMode(mode: ThemeMode): void {
    this.themeMode = mode;
    appPrefsStore.setThemeMode(mode);
    applyThemeMode(mode);
    windowEnv.syncFromStorage();
  }

  setAppLanguage(language: AppLanguage): void {
    this.appLanguage = language;
    appPrefsStore.setAppLanguage(language);
    const systemLang: string | undefined = AppStorage.get<string>('rcSystemLang');
    const resolvedSystem: 'zh' | 'en' = (systemLang !== undefined && systemLang.length > 0)
      ? (systemLang.toLowerCase().startsWith('zh') ? 'zh' : 'en')
      : 'zh';
    const effective: 'zh' | 'en' = language === AppLanguage.En
      ? 'en'
      : (language === AppLanguage.Zh ? 'zh' : resolvedSystem);
    AppStorage.setOrCreate<string>('rcAppLang', language);
    AppStorage.setOrCreate<number>('rcLangVersion', windowEnv.langVersion + 1);
    windowEnv.syncFromStorage({ effectiveLang: effective, langVersion: windowEnv.langVersion + 1 });
    // Native diagnostics still need the chosen language when engine initialization failed.
    dispatchControl({ 'op': 'set_language', 'lang': effective });
  }

  setCustomName(name: string): void {
    const cleaned: string = name.replace(/[\t\r\n]/g, ' ').trim().slice(0, MAX_DEVICE_NAME_LEN);
    const custom: string = cleaned === this.modelName ? '' : cleaned;
    if (custom === this.customName) {
      return;
    }
    this.customName = custom;
    appPrefsStore.setCustomName(custom);
    dispatchControl({ 'op': 'set_device_name', 'name': custom.length > 0 ? custom : this.modelName });
  }

  updateFeedbackPrefs(prefs: FeedbackPrefs): void {
    this.feedbackPrefs = prefs;
    windowEnv.glassTranslucency = prefs.glassTranslucency;
    windowEnv.glassBlur = prefs.glassBlur;
    appPrefsStore.saveFeedbackPrefs(prefs);
  }

  setClipboardSyncEnabled(enabled: boolean): void { this.setMobilePref('clipboard_sync_enabled', enabled); }

  setVirtualGamepadOpen(open: boolean): void {
    if (open && this.gamepadDriverStatus === GDRIVER_UNKNOWN) {
      const en: boolean = windowEnv.effectiveLang === 'en';
      this.showToast(
        en
          ? 'Remote PC is on an older version; update it to use gamepad'
          : '对方电脑版本较旧，请先更新电脑端以支持手柄',
      );
      return;
    }
    this.virtualGamepadOpen = open;
    if (open) {
      if (this.virtualKbmOpen) {
        this.releaseAll();
      }
      this.virtualKbmOpen = false;
      if (this.activeDevice !== null) {
        this.saveDeviceKbmOpen(this.activeDevice.id, false);
      }
    }
    this.gamepadController?.setVirtualActive(open && this.desktopInputActive);
  }

  updateVirtualGamepadState(
    buttons: number,
    lt: number,
    rt: number,
    lx: number,
    ly: number,
    rx: number,
    ry: number,
  ): void {
    this.gamepadController?.updateVirtualState(buttons, lt, rt, lx, ly, rx, ry);
  }

  installGamepadDriver(): void {
    this.gamepadDriverBannerDismissed = false;
    dispatchControl({ 'op': 'install_gamepad_driver', 'token': this.activeSessionToken });
  }

  dismissGamepadDriverBanner(): void {
    this.gamepadDriverBannerDismissed = true;
  }

  setVirtualKbmOpen(open: boolean): void {
    if (!open && this.virtualKbmOpen) {
      this.releaseAll();
    }
    this.virtualKbmOpen = open;
    if (this.activeDevice !== null) {
      this.saveDeviceKbmOpen(this.activeDevice.id, open);
    }
    if (open) {
      this.virtualGamepadOpen = false;
      this.gamepadController?.setVirtualActive(false);
    }
  }

  acknowledgeVirtualKbmRiskNotice(): void {
    this.kbmStore?.acknowledgeRiskNotice();
    this.virtualKbmRiskNoticeAcknowledged = true;
    appPrefsStore.setVirtualKbmRiskNoticeAcknowledged(true);
  }

  selectKbmProfile(id: string): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.select(id);
    this.syncKbmStateFromStore();
  }

  createKbmProfile(name: string): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const created: KbmProfile = this.kbmStore.create(name);
    this.syncKbmStateFromStore();
    return created;
  }

  duplicateKbmProfile(id: string, customSuffix: string): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const dup: KbmProfile = this.kbmStore.duplicate(id, customSuffix);
    this.syncKbmStateFromStore();
    return dup;
  }

  renameKbmProfile(id: string, name: string): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.rename(id, name);
    this.syncKbmStateFromStore();
  }

  deleteKbmProfile(id: string): boolean {
    if (this.kbmStore === null) {
      return false;
    }
    const ok: boolean = this.kbmStore.delete(id, Date.now());
    if (ok) {
      this.syncKbmStateFromStore();
      this.kbmUndoVisible = true;
      this.clearKbmUndoTimer();
      this.kbmUndoTimer = setTimeout((): void => {
        this.kbmUndoTimer = -1;
        this.kbmUndoVisible = false;
      }, 3000);
    }
    return ok;
  }

  undoDeleteKbmProfile(): boolean {
    if (this.kbmStore === null) {
      return false;
    }
    const ok: boolean = this.kbmStore.undoDelete(Date.now());
    this.clearKbmUndoTimer();
    this.kbmUndoVisible = false;
    if (ok) {
      this.syncKbmStateFromStore();
    }
    return ok;
  }

  updateKbmLayout(id: string, portrait: boolean, controls: KbmControl[], customSuffix: string): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const updated: KbmProfile = this.kbmStore.updateLayout(id, portrait, controls, customSuffix);
    this.syncKbmStateFromStore();
    return updated;
  }

  updateKbmSettings(
    id: string,
    cameraMode: KbmCameraMode,
    sensitivity: number,
    opacity: number,
    blankTapMode?: KbmBlankTapMode,
    gyroMode?: KbmGyroMode,
    gyroSensitivity?: number,
  ): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const updated: KbmProfile = this.kbmStore.updateSettings(
      id,
      cameraMode,
      sensitivity,
      opacity,
      blankTapMode,
      gyroMode,
      gyroSensitivity,
    );
    this.syncKbmStateFromStore();
    return updated;
  }

  updateKbmBlankTapMode(mode: KbmBlankTapMode): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.updateBlankTapMode(mode);
    this.syncKbmStateFromStore();
  }

  updateKbmGyro(mode: KbmGyroMode, sensitivity: number): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.updateGyro(mode, sensitivity);
    this.syncKbmStateFromStore();
  }

  importKbmShareCode(raw: string): KbmImportResult {
    if (this.kbmStore === null) {
      return VirtualKbmCodec.decodeShareCode(raw);
    }
    const res: KbmImportResult = this.kbmStore.importShareCode(raw);
    if (res.ok) {
      this.syncKbmStateFromStore();
    }
    return res;
  }

  exportKbmShareCode(profile: KbmProfile): string {
    return VirtualKbmCodec.encodeShareCode(profile);
  }

  saveKbmPillPos(portrait: boolean, pos: KbmPillPos): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmPillPositions = this.kbmStore.savePillPos(portrait, pos);
  }

  private syncKbmStateFromStore(): void {
    if (this.kbmStore === null) {
      return;
    }
    const active: KbmProfile = this.kbmStore.currentProfile;
    this.kbmProfiles = this.kbmStore.profiles;
    this.kbmActiveProfile = active;
    this.virtualKbmActiveProfileId = active.id;
    this.virtualKbmRiskNoticeAcknowledged = this.kbmStore.riskNoticeAcknowledged;
    this.kbmPillPositions = this.kbmStore.pillPositions();
    appPrefsStore.setVirtualKbmActiveProfileId(active.id);
  }

  private clearKbmUndoTimer(): void {
    if (this.kbmUndoTimer >= 0) {
      clearTimeout(this.kbmUndoTimer);
      this.kbmUndoTimer = -1;
    }
  }

  // ---- File & Text Transfer Actions ----

  async pickAndSendFiles(peerId: string): Promise<void> {
    const picked: PickedFile[] = await filePicker.pickFiles();
    if (picked.length === 0) {
      return;
    }
    const paths: string[] = [];
    for (let i = 0; i < picked.length; i++) {
      paths.push(picked[i].stagedPath);
    }
    this.sendFilesToPeer(peerId, paths);
  }

  private findDeviceById(peerId: string): DeviceItem | null {
    for (let i = 0; i < this.devices.length; i++) {
      if (this.devices[i].id === peerId) {
        return this.devices[i];
      }
    }
    return null;
  }

  sendFilesToPeer(peerId: string, paths: ReadonlyArray<string>): boolean {
    const zh = windowEnv.isChinese;
    const dev: DeviceItem | null = this.findDeviceById(peerId);
    if (dev === null || !dev.isOnline) {
      this.showToast(fileTargetUnavailable(zh, dev !== null ? dev.status : 'offline'));
      return false;
    }
    if (paths.length === 0) {
      this.showToast(Texts.filesFileNoItems(zh));
      return false;
    }
    const resp: JsonRecord | null = dispatchControlResp({
      'op': 'send_files',
      'payload': JSON.stringify({
        peer: peerId,
        job_id: newTransferIdHex(),
        sources: paths,
      }),
    });
    const ok: boolean = resp !== null && readBool(resp, 'ok', false);
    if (!ok) {
      this.showToast(Texts.filesFileStartError(zh));
    }
    return ok;
  }

  sendTextToPeer(peerId: string, text: string): boolean {
    const zh = windowEnv.isChinese;
    const dev: DeviceItem | null = this.findDeviceById(peerId);
    if (dev === null || !dev.isOnline) {
      this.showToast(fileTargetUnavailable(zh, dev !== null ? dev.status : 'offline'));
      return false;
    }
    if (!validTransferText(text)) {
      this.showToast(Texts.filesTextInvalid(zh));
      return false;
    }
    const resp: JsonRecord | null = dispatchControlResp({
      'op': 'send_file_text',
      'payload': JSON.stringify({
        peer: peerId,
        text,
      }),
    });
    const ok: boolean = resp !== null && readBool(resp, 'ok', false);
    if (!ok) {
      this.showToast(Texts.filesFileStartError(zh));
    }
    return ok;
  }

  cancelFileTransfer(jobId: string): boolean {
    if (jobId.length === 0) {
      return false;
    }
    const resp: JsonRecord | null = dispatchControlResp({
      'op': 'cancel_file_transfer',
      'payload': JSON.stringify({ job_id: jobId }),
    });
    return resp !== null && readBool(resp, 'ok', false);
  }

  retryFileTransfer(jobId: string): boolean {
    if (jobId.length === 0) {
      return false;
    }
    const resp: JsonRecord | null = dispatchControlResp({
      'op': 'retry_file_transfer',
      'payload': JSON.stringify({ job_id: jobId }),
    });
    const ok: boolean = resp !== null && readBool(resp, 'ok', false);
    if (!ok) {
      this.showToast(Texts.filesFileStartError(windowEnv.isChinese));
    }
    return ok;
  }

  private applyFileRows(rows: string[][]): void {
    this.fileRows = rows.map((row: string[]): FileViewRow => {
      const key = row[0] + ':' + row[1];
      return row[0] === 'job' ? { key, job: this.allJobs.get(row[1]) } : { key, text: this.allTexts.get(row[1]) };
    });
  }

  get fileTransfers(): TransferJobSnapshot[] {
    return this.fileRows.filter((r: FileViewRow): boolean => !!r.job).map((r: FileViewRow): TransferJobSnapshot => r.job!);
  }

  get receivedTexts(): ReceivedTextItem[] {
    return this.fileRows.filter((r: FileViewRow): boolean => !!r.text).map((r: FileViewRow): ReceivedTextItem => r.text!);
  }

  private syncTextRows(): void {
    const texts = Array.from(this.allTexts.values()).map((t: IndexedReceivedText): RpcObject => ({ 'id': t.id, 'updated_at_ms': t.updatedAtMs }));
    const reply = mobileRpc({ 'op': 'ui_file_texts', 'texts': texts });
    if (reply['ok'] === true) { this.applyFileRows(reply['rows'] as string[][]); }
  }

  dismissFileTransfer(jobId: string): void {
    const result = mobileRpc({ 'op': 'ui_hide_job', 'id': jobId });
    if (result['ok'] !== true) { return; }
    this.applyFileRows(result['rows'] as string[][]);
    if (jobId === this.lastReceivedFile?.jobId) {
      this.lastReceivedFile = null;
    }
  }

  clearFinishedFileTransfers(): void {
    for (const job of this.fileTransfers) {
      if (!isTransferActive(job.phase)) { this.dismissFileTransfer(job.jobId); }
    }
    this.lastReceivedFile = null;
  }

  copyReceivedText(item: ReceivedTextItem): boolean {
    try {
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      const data: pasteboard.PasteData = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, item.text);
      sysBoard.setDataSync(data);
      this.dismissReceivedText(item);
      return true;
    } catch {
      this.showToast(Texts.filesTextActionFailed(windowEnv.isChinese));
      return false;
    }
  }

  dismissReceivedText(item: ReceivedTextItem): void {
    this.allTexts.delete(item.id);
    this.syncTextRows();
    if (this.incomingTextBanner !== null && this.incomingTextBanner.id === item.id) {
      this.incomingTextBanner = this.receivedTexts[0] ?? null;
    }
    if (this.previewTextItem !== null && this.previewTextItem.id === item.id) {
      this.previewTextItem = null;
    }
  }

  dismissLastReceivedFile(): void {
    this.lastReceivedFile = null;
  }

  openRemoteFileTransferDir(): void {
    dispatchControl({ 'op': 'open_file_transfer_dir' });
  }

  openReceiveFolder(): void {
    const ctx: common.UIAbilityContext | undefined = getActiveAbilityContext();
    const zh = windowEnv.isChinese;
    if (ctx === undefined || ctx.filesDir.length === 0) {
      this.showToast(Texts.filesFileOpenFolderFailed(zh, 'RemoteControl'));
      return;
    }
    const dirPath: string = `${ctx.filesDir}/RemoteControl`;
    try {
      if (!fileIo.accessSync(dirPath)) {
        fileIo.mkdirSync(dirPath, true);
      }
    } catch {
      // Directory may already exist.
    }
    const uri: string = fileUri.getUriFromPath(dirPath);
    const want: Want = {
      action: 'ohos.want.action.viewData',
      uri: uri,
      type: 'resource/folder',
    };
    ctx.startAbility(want).catch(() => {
      const fallbackWant: Want = {
        bundleName: 'com.huawei.hmos.filemanager',
        abilityName: 'MainAbility',
        parameters: {
          fileUri: uri,
        },
      };
      ctx.startAbility(fallbackWant).catch(() => {
        this.showToast(Texts.filesFileOpenFolderFailed(zh, dirPath));
      });
    });
  }

  setSharedItems(items: SharedTransferItems | null): void {
    this.sharedItems = items;
  }

  clearSharedItems(): void {
    this.sharedItems = null;
  }

  openTextPreview(item: ReceivedTextItem): void {
    this.previewTextItem = item;
  }

  closeTextPreview(): void {
    this.previewTextItem = null;
  }

  openSendTextDialog(device: DeviceItem): void {
    this.sendTextTarget = device;
  }

  closeSendTextDialog(): void {
    this.sendTextTarget = null;
  }

  private handleIncomingText(peer: string, text: string, updatedAtMs: number): void {
    if (!validTransferText(text)) {
      return;
    }
    this.textSeq += 1;
    const item: IndexedReceivedText = {
      updatedAtMs,
      id: `txt_${this.textSeq}`,
      peer,
      text,
      isLink: isWebLink(text),
    };
    this.allTexts.set(item.id, item);
    this.syncTextRows();
    this.incomingTextBanner = item;
    if (!windowEnv.pageVisible) {
      const zh = windowEnv.isChinese;
      const preview: string = text.length > 80 ? `${text.slice(0, 80)}...` : text;
      this.publishBackgroundNotification(INCOMING_TEXT_NOTIFICATION_ID, Texts.filesTextReceived(zh), preview);
    }
  }

  private handleFileTransfersUpdated(jobs: ReadonlyArray<TransferJobSnapshot>, rows: string[][]): void {
    const zh = windowEnv.isChinese;
    this.allJobs.clear();

    for (let i = 0; i < jobs.length; i++) {
      const job: TransferJobSnapshot = jobs[i];
      this.allJobs.set(job.jobId, job);
      if (isTransferActive(job.phase)) {
        this.seenTerminalTransfers.delete(job.jobId);
        continue;
      }
      const prevTerminal: string | undefined = this.seenTerminalTransfers.get(job.jobId);
      if (prevTerminal === job.phase) {
        continue;
      }
      this.seenTerminalTransfers.set(job.jobId, job.phase);
      if (job.phase === 'Completed') {
        const path = job.savedFilePaths?.[0];
        if (job.direction === 'Receive' && path) {
          this.lastReceivedFile = {
            jobId: job.jobId,
            name: transferFileName(path),
            uri: path,
          };
        }
        if (!windowEnv.pageVisible) {
          const title = job.title || Texts.filesFileComplete(zh);
          this.publishBackgroundNotification(TRANSFER_DONE_NOTIFICATION_ID, title, Texts.filesFileComplete(zh));
        } else if (job.direction !== 'Receive' || this.layer !== AppLayer.Devices) {
          this.showToast(Texts.filesFileComplete(zh));
        }
      } else if (job.phase === 'Failed') {
        this.showToast(fileTransferError(zh, job.errorMessage));
      }
    }

    for (const id of this.seenTerminalTransfers.keys()) {
      if (!this.allJobs.has(id)) { this.seenTerminalTransfers.delete(id); }
    }
    this.applyFileRows(rows);
    this.syncSessionService();
  }

  private syncSessionService(): void {
    const notif: TransferNotificationContent | null = activeTransferNotification(this.fileTransfers);
    const activeSession: boolean = this.activeDevice !== null && (
      this.sessionPhase === SessionPhase.Connecting ||
      this.sessionPhase === SessionPhase.WaitingConsent ||
      this.sessionPhase === SessionPhase.Connected ||
      this.sessionPhase === SessionPhase.Paused
    );
    const keepAlive: boolean = activeSession || notif !== null;
    if (keepAlive) {
      this.clearSessionStopTimer();
      this.sessionService?.start();
    } else if (this.sessionStopTimer < 0) {
      this.sessionStopTimer = setTimeout((): void => {
        this.sessionStopTimer = -1;
        this.sessionService?.stop();
      }, SessionService.STOP_DELAY_MS);
    }
    if (notif !== null) {
      const now: number = Date.now();
      const titleChanged: boolean = notif.title !== this.lastTransferNotifTitle;
      if (titleChanged || now - this.lastTransferNotifMs >= TRANSFER_PROGRESS_THROTTLE_MS) {
        this.lastTransferNotifMs = now;
        this.lastTransferNotifTitle = notif.title;
        this.sessionService?.updateTransferProgress(notif.title, notif.text);
      }
    } else {
      this.lastTransferNotifMs = 0;
      this.lastTransferNotifTitle = '';
      this.sessionService?.clearTransferProgress();
    }
  }

  private clearSessionStopTimer(): void {
    if (this.sessionStopTimer >= 0) {
      clearTimeout(this.sessionStopTimer);
      this.sessionStopTimer = -1;
    }
  }

  private publishBackgroundNotification(id: number, title: string, text: string): void {
    const req: notificationManager.NotificationRequest = {
      id,
      content: {
        notificationContentType: notificationManager.ContentType.NOTIFICATION_CONTENT_BASIC_TEXT,
        normal: {
          title,
          text,
        },
      },
      isOngoing: false,
      isUnremovable: false,
    };
    notificationManager.publish(req).catch((err: Object): void => {
      hilog.warn(LOG_DOMAIN, LOG_TAG, 'publish background notification failed: %{public}s', String(err));
    });
  }

  // ---- Toast helper ----

  showToast(message: string): void {
    this.toastMessage = message;
    this.clearToastTimer();
    this.toastTimer = setTimeout((): void => {
      this.toastTimer = -1;
      this.toastMessage = null;
    }, TOAST_AUTO_CLEAR_MS);
  }

  private clearToastTimer(): void {
    if (this.toastTimer >= 0) {
      clearTimeout(this.toastTimer);
      this.toastTimer = -1;
    }
  }
}

export const rcAppStore: RcAppStore = new RcAppStore();
