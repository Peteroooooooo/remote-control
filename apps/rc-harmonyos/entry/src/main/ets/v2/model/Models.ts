import { MobileUiTokens } from '../ui/MobileUiSpec';

function clampInt(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

export enum AppLayer {
  Devices = 'Devices',
  Hub = 'Hub',
  Fullscreen = 'Fullscreen',
}

export enum TouchMode {
  Trackpad = 'trackpad',
  Direct = 'direct',
}

export function touchModeFromPref(raw: string | null | undefined): TouchMode {
  return raw === 'direct' ? TouchMode.Direct : TouchMode.Trackpad;
}

export enum FullscreenOrientation {
  Auto = 'auto',
  Landscape = 'landscape',
  Portrait = 'portrait',
}

export function fullscreenOrientationFromPref(raw: string | null | undefined): FullscreenOrientation {
  switch (raw) {
    case 'landscape':
      return FullscreenOrientation.Landscape;
    case 'portrait':
      return FullscreenOrientation.Portrait;
    default:
      return FullscreenOrientation.Auto;
  }
}

export enum ThemeMode {
  System = 'system',
  Light = 'light',
  Dark = 'dark',
}

export function themeModeFromPref(raw: string | null | undefined): ThemeMode {
  switch (raw) {
    case 'light':
      return ThemeMode.Light;
    case 'dark':
      return ThemeMode.Dark;
    default:
      return ThemeMode.System;
  }
}

export enum AppLanguage {
  System = 'system',
  Zh = 'zh',
  En = 'en',
}

export function appLanguageFromPref(raw: string | null | undefined): AppLanguage {
  switch (raw) {
    case 'zh':
      return AppLanguage.Zh;
    case 'en':
      return AppLanguage.En;
    default:
      return AppLanguage.System;
  }
}

export enum HapticLevel {
  OFF = 'off',
  LIGHT = 'light',
  MEDIUM = 'medium',
  STRONG = 'strong',
}

export function hapticLevelNext(level: HapticLevel): HapticLevel {
  switch (level) {
    case HapticLevel.OFF:
      return HapticLevel.LIGHT;
    case HapticLevel.LIGHT:
      return HapticLevel.MEDIUM;
    case HapticLevel.MEDIUM:
      return HapticLevel.STRONG;
    case HapticLevel.STRONG:
      return HapticLevel.OFF;
  }
}

export function hapticLevelFromPref(raw: string | null | undefined): HapticLevel {
  switch (raw) {
    case 'off':
      return HapticLevel.OFF;
    case 'light':
      return HapticLevel.LIGHT;
    case 'medium':
      return HapticLevel.MEDIUM;
    case 'strong':
      return HapticLevel.STRONG;
    default:
      return HapticLevel.LIGHT;
  }
}

export enum CapsuleSize {
  SMALL = 'small',
  MEDIUM = 'medium',
  LARGE = 'large',
}

export function capsuleSizeScale(size: CapsuleSize): number {
  switch (size) {
    case CapsuleSize.SMALL:
      return 1.0;
    case CapsuleSize.LARGE:
      return 1.36;
    default:
      return 1.18;
  }
}

export function capsuleSizeFromPref(raw: string | null | undefined): CapsuleSize {
  switch (raw) {
    case 'small':
      return CapsuleSize.SMALL;
    case 'large':
      return CapsuleSize.LARGE;
    default:
      return CapsuleSize.MEDIUM;
  }
}

export const GLASS_SCALE_BASELINE: number = 50;
export const DEFAULT_GLASS_TRANSLUCENCY: number = 50;

export function clampGlassTranslucency(value: number): number {
  if (!Number.isFinite(value)) {
    return DEFAULT_GLASS_TRANSLUCENCY;
  }
  return Math.max(0, Math.min(100, Math.round(value)));
}

export function glassTranslucencyFromPref(raw: string | null | undefined): number {
  if (raw === null || raw === undefined || raw.length === 0) {
    return DEFAULT_GLASS_TRANSLUCENCY;
  }
  const parsed: number = Number(raw);
  return Number.isFinite(parsed) ? clampGlassTranslucency(parsed) : DEFAULT_GLASS_TRANSLUCENCY;
}

export const DEFAULT_GLASS_BLUR: number = 45;

export function clampGlassBlur(value: number): number {
  if (!Number.isFinite(value)) {
    return DEFAULT_GLASS_BLUR;
  }
  return Math.max(0, Math.min(100, Math.round(value)));
}

export function glassBlurFromPref(raw: string | null | undefined): number {
  if (raw === null || raw === undefined || raw.length === 0) {
    return DEFAULT_GLASS_BLUR;
  }
  const parsed: number = Number(raw);
  return Number.isFinite(parsed) ? clampGlassBlur(parsed) : DEFAULT_GLASS_BLUR;
}

export interface FeedbackPrefsInit {
  trackpadRipple?: boolean;
  trackpadHoldRing?: boolean;
  trackpadHaptic?: HapticLevel;
  directRipple?: boolean;
  directHoldRing?: boolean;
  directHaptic?: HapticLevel;
  nativeTouchHaptic?: HapticLevel;
  keyboardWheelHaptic?: HapticLevel;
  uiHaptic?: HapticLevel;
  showScrollWheel?: boolean;
  showPanWheel?: boolean;
  threeFingerAutoIme?: boolean;
  tapTextAutoIme?: boolean;
  capsuleSize?: CapsuleSize;
  glassTranslucency?: number;
  glassBlur?: number;
}

export class FeedbackPrefs {
  static readonly PREFS_NAME: string = 'rc_feedback_prefs';
  static readonly KEY_TRACKPAD_RIPPLE: string = 'trackpad_ripple';
  static readonly KEY_TRACKPAD_HOLD_RING: string = 'trackpad_hold_ring';
  static readonly KEY_TRACKPAD_HAPTIC: string = 'trackpad_haptic';
  static readonly KEY_DIRECT_RIPPLE: string = 'direct_ripple';
  static readonly KEY_DIRECT_HOLD_RING: string = 'direct_hold_ring';
  static readonly KEY_DIRECT_HAPTIC: string = 'direct_haptic';
  static readonly KEY_NATIVE_TOUCH_HAPTIC: string = 'native_touch_haptic';
  static readonly KEY_KEYBOARD_WHEEL_HAPTIC: string = 'keyboard_wheel_haptic';
  static readonly KEY_UI_HAPTIC: string = 'ui_haptic';
  static readonly KEY_SHOW_SCROLL_WHEEL: string = 'show_scroll_wheel';
  static readonly KEY_SHOW_PAN_WHEEL: string = 'show_pan_wheel';
  static readonly KEY_THREE_FINGER_AUTO_IME: string = 'three_finger_auto_ime';
  static readonly KEY_TAP_TEXT_AUTO_IME: string = 'tap_text_auto_ime';
  static readonly KEY_CAPSULE_SIZE: string = 'capsule_size';
  static readonly KEY_GLASS_TRANSLUCENCY: string = 'glass_translucency';
  static readonly KEY_GLASS_BLUR: string = 'glass_blur';

  readonly trackpadRipple: boolean;
  readonly trackpadHoldRing: boolean;
  readonly trackpadHaptic: HapticLevel;
  readonly directRipple: boolean;
  readonly directHoldRing: boolean;
  readonly directHaptic: HapticLevel;
  readonly nativeTouchHaptic: HapticLevel;
  readonly keyboardWheelHaptic: HapticLevel;
  readonly uiHaptic: HapticLevel;
  readonly showScrollWheel: boolean;
  readonly showPanWheel: boolean;
  readonly threeFingerAutoIme: boolean;
  readonly tapTextAutoIme: boolean;
  readonly capsuleSize: CapsuleSize;
  readonly glassTranslucency: number;
  readonly glassBlur: number;

  constructor(init?: FeedbackPrefsInit) {
    this.trackpadRipple = init !== undefined && init.trackpadRipple !== undefined ? init.trackpadRipple : true;
    this.trackpadHoldRing = init !== undefined && init.trackpadHoldRing !== undefined ? init.trackpadHoldRing : true;
    this.trackpadHaptic = init !== undefined && init.trackpadHaptic !== undefined ? init.trackpadHaptic : HapticLevel.LIGHT;
    this.directRipple = init !== undefined && init.directRipple !== undefined ? init.directRipple : true;
    this.directHoldRing = init !== undefined && init.directHoldRing !== undefined ? init.directHoldRing : true;
    this.directHaptic = init !== undefined && init.directHaptic !== undefined ? init.directHaptic : HapticLevel.LIGHT;
    this.nativeTouchHaptic = init !== undefined && init.nativeTouchHaptic !== undefined ? init.nativeTouchHaptic : HapticLevel.LIGHT;
    this.keyboardWheelHaptic = init !== undefined && init.keyboardWheelHaptic !== undefined ? init.keyboardWheelHaptic : HapticLevel.LIGHT;
    this.uiHaptic = init !== undefined && init.uiHaptic !== undefined ? init.uiHaptic : HapticLevel.LIGHT;
    this.showScrollWheel = init !== undefined && init.showScrollWheel !== undefined ? init.showScrollWheel : true;
    this.showPanWheel = init !== undefined && init.showPanWheel !== undefined ? init.showPanWheel : true;
    this.threeFingerAutoIme = init !== undefined && init.threeFingerAutoIme !== undefined ? init.threeFingerAutoIme : true;
    this.tapTextAutoIme = init !== undefined && init.tapTextAutoIme !== undefined ? init.tapTextAutoIme : true;
    this.capsuleSize = init !== undefined && init.capsuleSize !== undefined ? init.capsuleSize : CapsuleSize.MEDIUM;
    this.glassTranslucency = init !== undefined && init.glassTranslucency !== undefined
      ? clampGlassTranslucency(init.glassTranslucency)
      : DEFAULT_GLASS_TRANSLUCENCY;
    this.glassBlur = init !== undefined && init.glassBlur !== undefined
      ? clampGlassBlur(init.glassBlur)
      : DEFAULT_GLASS_BLUR;
  }

  copy(patch?: FeedbackPrefsInit): FeedbackPrefs {
    return new FeedbackPrefs({
      trackpadRipple: patch !== undefined && patch.trackpadRipple !== undefined ? patch.trackpadRipple : this.trackpadRipple,
      trackpadHoldRing: patch !== undefined && patch.trackpadHoldRing !== undefined ? patch.trackpadHoldRing : this.trackpadHoldRing,
      trackpadHaptic: patch !== undefined && patch.trackpadHaptic !== undefined ? patch.trackpadHaptic : this.trackpadHaptic,
      directRipple: patch !== undefined && patch.directRipple !== undefined ? patch.directRipple : this.directRipple,
      directHoldRing: patch !== undefined && patch.directHoldRing !== undefined ? patch.directHoldRing : this.directHoldRing,
      directHaptic: patch !== undefined && patch.directHaptic !== undefined ? patch.directHaptic : this.directHaptic,
      nativeTouchHaptic: patch !== undefined && patch.nativeTouchHaptic !== undefined ? patch.nativeTouchHaptic : this.nativeTouchHaptic,
      keyboardWheelHaptic: patch !== undefined && patch.keyboardWheelHaptic !== undefined ? patch.keyboardWheelHaptic : this.keyboardWheelHaptic,
      uiHaptic: patch !== undefined && patch.uiHaptic !== undefined ? patch.uiHaptic : this.uiHaptic,
      showScrollWheel: patch !== undefined && patch.showScrollWheel !== undefined ? patch.showScrollWheel : this.showScrollWheel,
      showPanWheel: patch !== undefined && patch.showPanWheel !== undefined ? patch.showPanWheel : this.showPanWheel,
      threeFingerAutoIme: patch !== undefined && patch.threeFingerAutoIme !== undefined ? patch.threeFingerAutoIme : this.threeFingerAutoIme,
      tapTextAutoIme: patch !== undefined && patch.tapTextAutoIme !== undefined ? patch.tapTextAutoIme : this.tapTextAutoIme,
      capsuleSize: patch !== undefined && patch.capsuleSize !== undefined ? patch.capsuleSize : this.capsuleSize,
      glassTranslucency: patch !== undefined && patch.glassTranslucency !== undefined
        ? patch.glassTranslucency
        : this.glassTranslucency,
      glassBlur: patch !== undefined && patch.glassBlur !== undefined
        ? patch.glassBlur
        : this.glassBlur,
    });
  }

  hasHoldCueWarning(): boolean {
    return (!this.trackpadHoldRing && this.trackpadHaptic === HapticLevel.OFF) ||
      (!this.directHoldRing && this.directHaptic === HapticLevel.OFF);
  }

  toPrefMap(): Map<string, string> {
    const map: Map<string, string> = new Map<string, string>();
    map.set(FeedbackPrefs.KEY_TRACKPAD_RIPPLE, String(this.trackpadRipple));
    map.set(FeedbackPrefs.KEY_TRACKPAD_HOLD_RING, String(this.trackpadHoldRing));
    map.set(FeedbackPrefs.KEY_TRACKPAD_HAPTIC, this.trackpadHaptic);
    map.set(FeedbackPrefs.KEY_DIRECT_RIPPLE, String(this.directRipple));
    map.set(FeedbackPrefs.KEY_DIRECT_HOLD_RING, String(this.directHoldRing));
    map.set(FeedbackPrefs.KEY_DIRECT_HAPTIC, this.directHaptic);
    map.set(FeedbackPrefs.KEY_NATIVE_TOUCH_HAPTIC, this.nativeTouchHaptic);
    map.set(FeedbackPrefs.KEY_KEYBOARD_WHEEL_HAPTIC, this.keyboardWheelHaptic);
    map.set(FeedbackPrefs.KEY_UI_HAPTIC, this.uiHaptic);
    map.set(FeedbackPrefs.KEY_SHOW_SCROLL_WHEEL, String(this.showScrollWheel));
    map.set(FeedbackPrefs.KEY_SHOW_PAN_WHEEL, String(this.showPanWheel));
    map.set(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME, String(this.threeFingerAutoIme));
    map.set(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME, String(this.tapTextAutoIme));
    map.set(FeedbackPrefs.KEY_CAPSULE_SIZE, this.capsuleSize);
    map.set(FeedbackPrefs.KEY_GLASS_TRANSLUCENCY, String(this.glassTranslucency));
    map.set(FeedbackPrefs.KEY_GLASS_BLUR, String(this.glassBlur));
    return map;
  }

  static fromPrefReader(
    readBool: (key: string, defaultValue: boolean) => boolean,
    readString: (key: string) => string | null | undefined,
  ): FeedbackPrefs {
    return new FeedbackPrefs({
      trackpadRipple: readBool(FeedbackPrefs.KEY_TRACKPAD_RIPPLE, true),
      trackpadHoldRing: readBool(FeedbackPrefs.KEY_TRACKPAD_HOLD_RING, true),
      trackpadHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_TRACKPAD_HAPTIC)),
      directRipple: readBool(FeedbackPrefs.KEY_DIRECT_RIPPLE, true),
      directHoldRing: readBool(FeedbackPrefs.KEY_DIRECT_HOLD_RING, true),
      directHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_DIRECT_HAPTIC)),
      nativeTouchHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_NATIVE_TOUCH_HAPTIC)),
      keyboardWheelHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_KEYBOARD_WHEEL_HAPTIC)),
      uiHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_UI_HAPTIC)),
      showScrollWheel: readBool(FeedbackPrefs.KEY_SHOW_SCROLL_WHEEL, true),
      showPanWheel: readBool(FeedbackPrefs.KEY_SHOW_PAN_WHEEL, true),
      threeFingerAutoIme: readBool(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME, true),
      tapTextAutoIme: readBool(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME, true),
      capsuleSize: capsuleSizeFromPref(readString(FeedbackPrefs.KEY_CAPSULE_SIZE)),
      glassTranslucency: glassTranslucencyFromPref(readString(FeedbackPrefs.KEY_GLASS_TRANSLUCENCY)),
      glassBlur: glassBlurFromPref(readString(FeedbackPrefs.KEY_GLASS_BLUR)),
    });
  }

  static fromPrefMap(map: ReadonlyMap<string, string | null | undefined>): FeedbackPrefs {
    return FeedbackPrefs.fromPrefReader(
      (key: string, defaultValue: boolean): boolean => {
        const raw = map.get(key);
        if (raw === 'true') {
          return true;
        }
        if (raw === 'false') {
          return false;
        }
        return defaultValue;
      },
      (key: string): string | null | undefined => map.get(key),
    );
  }
}

/** Pure cursor geometry metadata; host pixel buffers live in .ets stores/caches. */
export interface CursorGlyph {
  readonly width: number;
  readonly height: number;
  readonly displayWidth: number;
  readonly displayHeight: number;
  readonly hotX: number;
  readonly hotY: number;
}

export enum SessionPhase {
  Idle = 'Idle',
  Connecting = 'Connecting',
  WaitingConsent = 'WaitingConsent',
  Connected = 'Connected',
  Paused = 'Paused',
  Disconnected = 'Disconnected',
  Error = 'Error',
}

/**
 * Back on the Hub leaves at once (cancelling a dial or the wait for the
 * computer's 允许) unless a live session would be cut off; that one asks for
 * a second Back.
 */
export function backLeavesAtOnce(phase: SessionPhase): boolean {
  return phase !== SessionPhase.Connected && phase !== SessionPhase.Paused;
}

export interface DeviceItemInit {
  id: string;
  shortId: string;
  name: string;
  form?: string;
  status: string;
  rttMs: number;
  path: string;
  onLan: boolean;
  remembered: boolean;
  unlockSettings: boolean;
  hasSelfHostedRelay?: boolean;
  ask?: string;
  error: string;
}

@ObservedV2
export class DeviceItem {
  readonly id: string;
  readonly shortId: string;
  @Trace name: string;
  @Trace form: string;
  @Trace status: string;
  @Trace rttMs: number;
  @Trace path: string;
  @Trace onLan: boolean;
  @Trace remembered: boolean;
  @Trace unlockSettings: boolean;
  @Trace hasSelfHostedRelay: boolean;
  @Trace ask: string;
  @Trace error: string;

  constructor(init: DeviceItemInit) {
    this.id = init.id;
    this.shortId = init.shortId;
    this.name = init.name;
    this.form = init.form !== undefined ? init.form : '';
    this.status = init.status;
    this.rttMs = init.rttMs;
    this.path = init.path;
    this.onLan = init.onLan;
    this.remembered = init.remembered;
    this.unlockSettings = init.unlockSettings;
    this.hasSelfHostedRelay = init.hasSelfHostedRelay !== undefined ? init.hasSelfHostedRelay : false;
    this.ask = init.ask !== undefined ? init.ask : 'none';
    this.error = init.error;
  }

  updateFrom(next: DeviceItem): void {
    this.name = next.name;
    this.form = next.form;
    this.status = next.status;
    this.rttMs = next.rttMs;
    this.path = next.path;
    this.onLan = next.onLan;
    this.remembered = next.remembered;
    this.unlockSettings = next.unlockSettings;
    this.hasSelfHostedRelay = next.hasSelfHostedRelay;
    this.ask = next.ask;
    this.error = next.error;
  }

  get isOnline(): boolean {
    return this.status === 'online';
  }

  get pathLabel(): string {
    switch (this.path) {
      case 'direct':
        return this.onLan ? '局域网直连' : '直连';
      case 'relay':
        return '自建中转';
      case 'public':
        return '正在尝试直连';
      default:
        return this.onLan ? '局域网' : '';
    }
  }
}

export const VDISP_KIND_NONE: number = 0;
export const VDISP_KIND_PERSISTENT: number = 1;
export const VDISP_KIND_TEMP: number = 2;
export const VDISP_KIND_AUTO: number = 3;

export const VDRIVER_NOT_INSTALLED: number = 0;
export const VDRIVER_INSTALLING: number = 1;
export const VDRIVER_INSTALLED: number = 2;
export const VDRIVER_FAILED: number = 3;

export const MAX_GAMEPAD_SLOTS: number = 4;
export const GDRIVER_UNKNOWN: number = -1;
export const GDRIVER_NOT_INSTALLED: number = 0;
export const GDRIVER_INSTALLING: number = 1;
export const GDRIVER_INSTALLED: number = 2;
export const GDRIVER_FAILED: number = 3;

export const GP_DPAD_UP: number = 0x0001;
export const GP_DPAD_DOWN: number = 0x0002;
export const GP_DPAD_LEFT: number = 0x0004;
export const GP_DPAD_RIGHT: number = 0x0008;
export const GP_START: number = 0x0010;
export const GP_BACK: number = 0x0020;
export const GP_LTHUMB: number = 0x0040;
export const GP_RTHUMB: number = 0x0080;
export const GP_LB: number = 0x0100;
export const GP_RB: number = 0x0200;
export const GP_GUIDE: number = 0x0400;
export const GP_A: number = 0x1000;
export const GP_B: number = 0x2000;
export const GP_X: number = 0x4000;
export const GP_Y: number = 0x8000;

export interface GamepadStateInit {
  slot?: number;
  activeMask?: number;
  buttons?: number;
  lt?: number;
  rt?: number;
  lx?: number;
  ly?: number;
  rx?: number;
  ry?: number;
}

export class GamepadState {
  readonly slot: number;
  readonly activeMask: number;
  readonly buttons: number;
  readonly lt: number;
  readonly rt: number;
  readonly lx: number;
  readonly ly: number;
  readonly rx: number;
  readonly ry: number;

  constructor(init?: GamepadStateInit) {
    this.slot = init !== undefined && init.slot !== undefined ? init.slot : 0;
    this.activeMask = init !== undefined && init.activeMask !== undefined ? init.activeMask : 0;
    this.buttons = init !== undefined && init.buttons !== undefined ? init.buttons : 0;
    this.lt = init !== undefined && init.lt !== undefined ? init.lt : 0;
    this.rt = init !== undefined && init.rt !== undefined ? init.rt : 0;
    this.lx = init !== undefined && init.lx !== undefined ? init.lx : 0;
    this.ly = init !== undefined && init.ly !== undefined ? init.ly : 0;
    this.rx = init !== undefined && init.rx !== undefined ? init.rx : 0;
    this.ry = init !== undefined && init.ry !== undefined ? init.ry : 0;
  }
}

export const HINT_NO_DISPLAY: number = 1;
export const HINT_LOCKED: number = 3;
export const HINT_RDP: number = 4;
export const HINT_MAC_PERMISSION: number = 5;
export const HINT_ELEVATED: number = 6;
export const MAX_VIRTUAL_DISPLAYS: number = 4;

export function isBlockingHint(hintCode: number, hasFirstFrame: boolean): boolean {
  if (hintCode === 0 || hintCode === HINT_ELEVATED) {
    return false;
  }
  if (hintCode === HINT_LOCKED) {
    return !hasFirstFrame;
  }
  return true;
}

export interface MonitorInfoInit {
  index: number;
  name: string;
  id?: string;
  x: number;
  y: number;
  width: number;
  height: number;
  primary: boolean;
  rotation: number;
  hz?: number;
  isVirtual?: boolean;
  kind?: number;
  slot?: number;
  dpiPercent?: number;
  dpiSteps?: number[];
  physicalOff?: boolean;
  canPhysicalOff?: boolean;
}

export class MonitorInfo {
  readonly index: number;
  readonly name: string;
  readonly id: string;
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  readonly primary: boolean;
  readonly rotation: number;
  readonly hz: number;
  readonly isVirtual: boolean;
  readonly kind: number;
  readonly slot: number;
  readonly dpiPercent: number;
  readonly dpiSteps: number[];
  /** The host's physical displays are off: its virtual ones are the whole desktop. */
  readonly physicalOff: boolean;
  /** The host can switch them off for this session. */
  readonly canPhysicalOff: boolean;

  constructor(init: MonitorInfoInit) {
    this.index = init.index;
    this.name = init.name;
    this.id = init.id !== undefined ? init.id : '';
    this.x = init.x;
    this.y = init.y;
    this.width = init.width;
    this.height = init.height;
    this.primary = init.primary;
    this.rotation = init.rotation;
    this.hz = init.hz !== undefined ? init.hz : 60;
    this.isVirtual = init.isVirtual !== undefined ? init.isVirtual : false;
    this.kind = init.kind !== undefined ? init.kind : VDISP_KIND_NONE;
    this.slot = init.slot !== undefined ? init.slot : 0;
    this.dpiPercent = init.dpiPercent !== undefined ? init.dpiPercent : 0;
    this.dpiSteps = init.dpiSteps !== undefined ? init.dpiSteps.slice() : [];
    this.physicalOff = init.physicalOff !== undefined ? init.physicalOff : false;
    this.canPhysicalOff = init.canPhysicalOff !== undefined ? init.canPhysicalOff : false;
  }

  get scaleLabel(): string {
    return this.dpiPercent > 0 ? ` · ${this.dpiPercent}%` : '';
  }

  get kindLabel(): string {
    switch (this.kind) {
      case VDISP_KIND_PERSISTENT:
        return '常驻';
      case VDISP_KIND_TEMP:
        return '临时';
      case VDISP_KIND_AUTO:
        return '自动';
      default:
        return '';
    }
  }

  get shortRes(): string {
    const shortSide = Math.min(this.width, this.height);
    if (shortSide >= 2160) {
      return '4K';
    }
    if (shortSide > 0) {
      return `${shortSide}p`;
    }
    return '';
  }
}

export interface RunningWindowItemInit {
  id: string;
  appKey: string;
  appName: string;
  title: string;
  monitor?: number;
  minimized?: boolean;
  rx?: number;
  ry?: number;
  rw?: number;
  rh?: number;
}

export class RunningWindowItem {
  readonly id: string;
  readonly appKey: string;
  readonly appName: string;
  readonly title: string;
  readonly monitor: number;
  readonly minimized: boolean;
  readonly rx: number;
  readonly ry: number;
  readonly rw: number;
  readonly rh: number;

  constructor(init: RunningWindowItemInit) {
    this.id = init.id;
    this.appKey = init.appKey;
    this.appName = init.appName;
    this.title = init.title;
    this.monitor = init.monitor !== undefined ? init.monitor : 0;
    this.minimized = init.minimized !== undefined ? init.minimized : false;
    this.rx = init.rx !== undefined ? init.rx : 0;
    this.ry = init.ry !== undefined ? init.ry : 0;
    this.rw = init.rw !== undefined ? init.rw : 0;
    this.rh = init.rh !== undefined ? init.rh : 0;
  }

  get hasBounds(): boolean {
    return this.rw > 0.02 && this.rh > 0.02;
  }

  copy(patch?: Partial<RunningWindowItemInit>): RunningWindowItem {
    return new RunningWindowItem({
      id: patch !== undefined && patch.id !== undefined ? patch.id : this.id,
      appKey: patch !== undefined && patch.appKey !== undefined ? patch.appKey : this.appKey,
      appName: patch !== undefined && patch.appName !== undefined ? patch.appName : this.appName,
      title: patch !== undefined && patch.title !== undefined ? patch.title : this.title,
      monitor: patch !== undefined && patch.monitor !== undefined ? patch.monitor : this.monitor,
      minimized: patch !== undefined && patch.minimized !== undefined ? patch.minimized : this.minimized,
      rx: patch !== undefined && patch.rx !== undefined ? patch.rx : this.rx,
      ry: patch !== undefined && patch.ry !== undefined ? patch.ry : this.ry,
      rw: patch !== undefined && patch.rw !== undefined ? patch.rw : this.rw,
      rh: patch !== undefined && patch.rh !== undefined ? patch.rh : this.rh,
    });
  }
}

/**
 * Window cards keep their places while the hub is open: a tap brings the window
 * to the front on the PC, whose list then puts it first, and the card would move
 * away from under a slow second tap. New windows go first, closed ones drop out;
 * the PC's order comes back the next time the hub opens.
 */
export function keepCardOrder(shown: ReadonlyArray<string>, windows: ReadonlyArray<RunningWindowItem>): RunningWindowItem[] {
  const place = new Map<string, number>();
  for (let i = 0; i < shown.length; i++) {
    place.set(shown[i], i);
  }
  const known: RunningWindowItem[] = [];
  const fresh: RunningWindowItem[] = [];
  for (let i = 0; i < windows.length; i++) {
    const win = windows[i];
    if (place.has(win.id)) {
      known.push(win);
    } else {
      fresh.push(win);
    }
  }
  known.sort((a: RunningWindowItem, b: RunningWindowItem): number => {
    return place.get(a.id)! - place.get(b.id)!;
  });
  return fresh.concat(known);
}

export interface StreamMetaInit {
  width?: number;
  height?: number;
  encoder?: string;
  softwareEncoder?: boolean;
  fps?: number;
  maxKbps?: number;
}

export class StreamMeta {
  readonly hasReportedSize: boolean;
  readonly softwareEncoder: boolean;
  readonly width: number;
  readonly height: number;
  readonly encoder: string;
  readonly fps: number;
  readonly maxKbps: number;

  constructor(init?: StreamMetaInit) {
    const w = init?.width ?? 0;
    const h = init?.height ?? 0;
    this.hasReportedSize = w > 0 && h > 0;
    // Input geometry uses a 16:9 placeholder until the host reports a size.
    this.width = this.hasReportedSize ? w : 1920;
    this.height = this.hasReportedSize ? h : 1080;
    this.softwareEncoder = init?.softwareEncoder ?? false;
    this.encoder = init !== undefined && init.encoder !== undefined ? init.encoder : '';
    this.fps = init !== undefined && init.fps !== undefined ? init.fps : 60;
    this.maxKbps = init !== undefined && init.maxKbps !== undefined ? init.maxKbps : 20_000;
  }
}

export interface LiveStatsInit {
  fps?: number;
  kbps?: number;
  rttMs?: number;
  pathKind?: string;
}

export class LiveStats {
  readonly fps: number;
  readonly kbps: number;
  readonly rttMs: number;
  readonly pathKind: string;

  constructor(init?: LiveStatsInit) {
    this.fps = init !== undefined && init.fps !== undefined ? init.fps : 0;
    this.kbps = init !== undefined && init.kbps !== undefined ? init.kbps : 0;
    this.rttMs = init !== undefined && init.rttMs !== undefined ? init.rttMs : 0;
    this.pathKind = init !== undefined && init.pathKind !== undefined ? init.pathKind : '';
  }
}

export interface HostCursorInit {
  visible?: boolean;
  normX?: number;
  normY?: number;
}

/** Normalized host cursor position, tracked independently because it moves at up to 60 Hz. */
export class HostCursor {
  readonly visible: boolean;
  readonly normX: number;
  readonly normY: number;

  constructor(init?: HostCursorInit) {
    this.visible = init !== undefined && init.visible !== undefined ? init.visible : false;
    this.normX = init !== undefined && init.normX !== undefined ? init.normX : 0.5;
    this.normY = init !== undefined && init.normY !== undefined ? init.normY : 0.5;
  }

  static fromRaw(visible: boolean, x: number, y: number): HostCursor {
    return new HostCursor({
      visible,
      normX: clampInt(x, 0, 65535) / 65535,
      normY: clampInt(y, 0, 65535) / 65535,
    });
  }
}

export interface QualityPrefsInit {
  resPreset?: number;
  fpsPreset?: number;
  mbpsPreset?: number;
  relayOnly?: boolean;
  relayTcp?: boolean;
  showStatsHud?: boolean;
}

export class QualityPrefs {
  /** 0 = 自动适配屏幕, 1 = 原生(显示器原分辨率), 1440 / 1080 / 720 = 限制短边 */
  readonly resPreset: number;
  /** 0 = 自动, 15 / 30 / 60 / 90 / 120 / 144 */
  readonly fpsPreset: number;
  /** 码率上限：0 = 自动, 2 / 5 / 10 / 20 / 40 / 80 Mbps */
  readonly mbpsPreset: number;
  /** false = 自动(优先直连), true = 只走自建中转 */
  readonly relayOnly: boolean;
  readonly relayTcp: boolean;
  /** 全屏界面常驻显示实时帧率与延迟角标 */
  readonly showStatsHud: boolean;

  constructor(init?: QualityPrefsInit) {
    this.resPreset = init !== undefined && init.resPreset !== undefined ? init.resPreset : 0;
    this.fpsPreset = init !== undefined && init.fpsPreset !== undefined ? init.fpsPreset : 0;
    this.mbpsPreset = init !== undefined && init.mbpsPreset !== undefined ? init.mbpsPreset : 0;
    this.relayOnly = init !== undefined && init.relayOnly !== undefined ? init.relayOnly : false;
    this.relayTcp = init?.relayTcp ?? false;
    this.showStatsHud = init !== undefined && init.showStatsHud !== undefined ? init.showStatsHud : false;
  }
}

export interface AudioStateInit {
  enabled?: boolean;
  volume?: number;
  lastNonzeroVol?: number;
  channels?: number;
  lossless?: boolean;
  activeRateHz?: number;
  hostVolume?: number;
  hostLastNonzeroVol?: number;
}

export class AudioState {
  readonly enabled: boolean;
  readonly volume: number;
  readonly lastNonzeroVol: number;
  readonly channels: number;
  readonly lossless: boolean;
  readonly activeRateHz: number;
  readonly hostVolume: number;
  readonly hostLastNonzeroVol: number;

  constructor(init?: AudioStateInit) {
    this.enabled = init !== undefined && init.enabled !== undefined ? init.enabled : true;
    this.volume = init !== undefined && init.volume !== undefined ? init.volume : 100;
    this.lastNonzeroVol = init !== undefined && init.lastNonzeroVol !== undefined ? init.lastNonzeroVol : 100;
    this.channels = init !== undefined && init.channels !== undefined ? init.channels : 2;
    this.lossless = init !== undefined && init.lossless !== undefined ? init.lossless : false;
    this.activeRateHz = init !== undefined && init.activeRateHz !== undefined ? init.activeRateHz : 48_000;
    this.hostVolume = init !== undefined && init.hostVolume !== undefined ? init.hostVolume : 100;
    this.hostLastNonzeroVol = init !== undefined && init.hostLastNonzeroVol !== undefined ? init.hostLastNonzeroVol : 100;
  }

  get displayVolume(): number {
    return this.enabled ? clampInt(this.volume, 0, 100) : 0;
  }

  get displayHostVolume(): number {
    return clampInt(this.hostVolume, 0, 100);
  }

  copy(patch?: AudioStateInit): AudioState {
    return new AudioState({
      enabled: patch !== undefined && patch.enabled !== undefined ? patch.enabled : this.enabled,
      volume: patch !== undefined && patch.volume !== undefined ? patch.volume : this.volume,
      lastNonzeroVol: patch !== undefined && patch.lastNonzeroVol !== undefined ? patch.lastNonzeroVol : this.lastNonzeroVol,
      channels: patch !== undefined && patch.channels !== undefined ? patch.channels : this.channels,
      lossless: patch !== undefined && patch.lossless !== undefined ? patch.lossless : this.lossless,
      activeRateHz: patch !== undefined && patch.activeRateHz !== undefined ? patch.activeRateHz : this.activeRateHz,
      hostVolume: patch !== undefined && patch.hostVolume !== undefined ? patch.hostVolume : this.hostVolume,
      hostLastNonzeroVol: patch !== undefined && patch.hostLastNonzeroVol !== undefined ? patch.hostLastNonzeroVol : this.hostLastNonzeroVol,
    });
  }

  get statusSummary(): string {
    const hostMuted = this.displayHostVolume === 0;
    if (!this.enabled || this.volume <= 0) {
      return hostMuted ? '未传回本机 · 对方已静音' : '未传回本机';
    }
    const parts: string[] = [];
    parts.push(this.lossless ? '无损 PCM' : 'Opus');
    parts.push(this.channels === 1 ? '单声道' : '立体声');
    if (this.activeRateHz > 0) {
      const rateText = this.activeRateHz % 1000 === 0
        ? `${this.activeRateHz / 1000} kHz`
        : `${(this.activeRateHz / 1000).toFixed(1)} kHz`;
      parts.push(rateText);
    }
    if (hostMuted) {
      parts.push('对方已静音');
    }
    return parts.join(' · ');
  }
}

export interface VdisplayPrefInit {
  lastDisplayId?: string;
  hasAuto?: boolean;
  autoMode?: boolean;
  customW?: number;
  customH?: number;
  customHz?: number;
  autoPrivacy?: boolean;
  privacyOverlay?: boolean;
  lockOnDisconnect?: boolean;
  rememberMonitorDpi?: boolean;
  monitorDpi?: ReadonlyMap<string, number>;
}

export class VdisplayPref {
  readonly lastDisplayId: string;
  readonly hasAuto: boolean;
  readonly autoMode: boolean;
  readonly customW: number;
  readonly customH: number;
  readonly customHz: number;
  readonly autoPrivacy: boolean;
  readonly privacyOverlay: boolean;
  readonly lockOnDisconnect: boolean;
  readonly rememberMonitorDpi: boolean;
  readonly monitorDpi: Map<string, number>;

  constructor(init?: VdisplayPrefInit) {
    this.lastDisplayId = init !== undefined && init.lastDisplayId !== undefined ? init.lastDisplayId : '';
    this.hasAuto = init !== undefined && init.hasAuto !== undefined ? init.hasAuto : false;
    this.autoMode = init !== undefined && init.autoMode !== undefined ? init.autoMode : true;
    this.customW = init !== undefined && init.customW !== undefined ? init.customW : 1920;
    this.customH = init !== undefined && init.customH !== undefined ? init.customH : 1080;
    this.customHz = init !== undefined && init.customHz !== undefined ? init.customHz : 60;
    this.autoPrivacy = init !== undefined && init.autoPrivacy !== undefined ? init.autoPrivacy : false;
    this.privacyOverlay = init !== undefined && init.privacyOverlay !== undefined ? init.privacyOverlay : true;
    this.lockOnDisconnect = init !== undefined && init.lockOnDisconnect !== undefined ? init.lockOnDisconnect : false;
    this.rememberMonitorDpi = init !== undefined && init.rememberMonitorDpi !== undefined ? init.rememberMonitorDpi : false;
    this.monitorDpi = init !== undefined && init.monitorDpi !== undefined
      ? new Map<string, number>(init.monitorDpi)
      : new Map<string, number>();
  }

  copy(patch?: VdisplayPrefInit): VdisplayPref {
    return new VdisplayPref({
      lastDisplayId: patch !== undefined && patch.lastDisplayId !== undefined ? patch.lastDisplayId : this.lastDisplayId,
      hasAuto: patch !== undefined && patch.hasAuto !== undefined ? patch.hasAuto : this.hasAuto,
      autoMode: patch !== undefined && patch.autoMode !== undefined ? patch.autoMode : this.autoMode,
      customW: patch !== undefined && patch.customW !== undefined ? patch.customW : this.customW,
      customH: patch !== undefined && patch.customH !== undefined ? patch.customH : this.customH,
      customHz: patch !== undefined && patch.customHz !== undefined ? patch.customHz : this.customHz,
      autoPrivacy: patch !== undefined && patch.autoPrivacy !== undefined ? patch.autoPrivacy : this.autoPrivacy,
      privacyOverlay: patch !== undefined && patch.privacyOverlay !== undefined ? patch.privacyOverlay : this.privacyOverlay,
      lockOnDisconnect: patch !== undefined && patch.lockOnDisconnect !== undefined ? patch.lockOnDisconnect : this.lockOnDisconnect,
      rememberMonitorDpi: patch !== undefined && patch.rememberMonitorDpi !== undefined ? patch.rememberMonitorDpi : this.rememberMonitorDpi,
      monitorDpi: patch !== undefined && patch.monitorDpi !== undefined ? patch.monitorDpi : this.monitorDpi,
    });
  }
}

export interface PhoneDisplaySpecInit {
  width?: number;
  height?: number;
  hz?: number;
}

export class PhoneDisplaySpec {
  readonly width: number;
  readonly height: number;
  readonly hz: number;

  constructor(init?: PhoneDisplaySpecInit) {
    this.width = init !== undefined && init.width !== undefined ? init.width : MobileUiTokens.displaySpec.followFallbackW;
    this.height = init !== undefined && init.height !== undefined ? init.height : MobileUiTokens.displaySpec.followFallbackH;
    this.hz = init !== undefined && init.hz !== undefined ? init.hz : MobileUiTokens.displaySpec.hzMin;
  }
}

export function normalizePhoneDisplaySpec(screenW: number, screenH: number, screenHz: number): PhoneDisplaySpec {
  const longSide = Math.max(screenW, screenH);
  const shortSide = Math.min(screenW, screenH);
  let w: number;
  let h: number;
  if (longSide >= MobileUiTokens.displaySpec.followMinLong && shortSide >= MobileUiTokens.displaySpec.followMinShort) {
    w = clampInt(longSide, MobileUiTokens.displaySpec.longMin, MobileUiTokens.displaySpec.longMax) & ~1;
    h = clampInt(shortSide, MobileUiTokens.displaySpec.shortMin, MobileUiTokens.displaySpec.shortMax) & ~1;
  } else {
    w = MobileUiTokens.displaySpec.followFallbackW;
    h = MobileUiTokens.displaySpec.followFallbackH;
  }
  const hz = screenHz >= MobileUiTokens.displaySpec.hzMin
    ? clampInt(screenHz, MobileUiTokens.displaySpec.hzMin, MobileUiTokens.displaySpec.hzMax)
    : MobileUiTokens.displaySpec.hzMin;
  return new PhoneDisplaySpec({ width: w, height: h, hz });
}

/** The host's rule (`vdisplay::validate_spec`): long side 1280–3840, short side 720–2160, either orientation. */
export function vdisplaySpecValid(width: number, height: number, hz: number): boolean {
  const longSide = Math.max(width, height);
  const shortSide = Math.min(width, height);
  return longSide >= MobileUiTokens.displaySpec.longMin && longSide <= MobileUiTokens.displaySpec.longMax &&
    shortSide >= MobileUiTokens.displaySpec.shortMin && shortSide <= MobileUiTokens.displaySpec.shortMax &&
    hz >= MobileUiTokens.displaySpec.hzMin && hz <= MobileUiTokens.displaySpec.hzMax;
}

export interface PasteFeedback {
  readonly ok: boolean;
  readonly message: string;
}

export enum NetworkCheckLevel {
  Ok = 'Ok',
  Info = 'Info',
  Warn = 'Warn',
  Error = 'Error',
}

export interface NetworkCheckItem {
  readonly id: string;
  readonly level: NetworkCheckLevel;
  readonly title: string;
  readonly value: string;
  readonly detail: string;
}

export interface NetworkCheckReport {
  readonly ok: boolean;
  readonly level: NetworkCheckLevel;
  readonly summary: string;
  readonly elapsedMs: number;
  readonly checks: NetworkCheckItem[];
  readonly plainText: string;
}

export interface NetworkCheckPhaseIdle {
  readonly kind: 'idle';
}

export interface NetworkCheckPhaseRunning {
  readonly kind: 'running';
}

export interface NetworkCheckPhaseDone {
  readonly kind: 'done';
  readonly report: NetworkCheckReport;
}

export interface NetworkCheckPhaseFailed {
  readonly kind: 'failed';
  readonly message: string;
}

export type NetworkCheckPhase =
  | NetworkCheckPhaseIdle
  | NetworkCheckPhaseRunning
  | NetworkCheckPhaseDone
  | NetworkCheckPhaseFailed;

export const NETWORK_CHECK_IDLE: NetworkCheckPhaseIdle = { kind: 'idle' };
export const NETWORK_CHECK_RUNNING: NetworkCheckPhaseRunning = { kind: 'running' };

export type OwnRelayState = 'home' | 'on' | 'pdown' | 'down' | 'fail' | 'wait' | 'off';
export interface OwnRelay {
  readonly url: string;
  readonly host: string;
  readonly enabled: boolean;
  readonly primary: boolean;
  readonly state: OwnRelayState;
  readonly rttMs: number | null;
  readonly via: string | null;
  readonly pendingRemove: boolean;
}

export interface UnlockVaultMeta {
  readonly isPin: boolean;
  readonly auto: boolean;
}

export interface CursorVisualStateInit {
  cursorGlyphs?: ReadonlyMap<number, CursorGlyph>;
  currentCursorId?: number;
  cursorVisible?: boolean;
  cursorHiddenSeq?: number;
  cursorMetaKind?: number;
  arrowGlyph?: CursorGlyph | null;
}

export class CursorVisualState {
  readonly cursorGlyphs: Map<number, CursorGlyph>;
  readonly currentCursorId: number;
  readonly cursorVisible: boolean;
  readonly cursorHiddenSeq: number;
  /** 0 other/custom, 1 interactive/hand/resize, 2 text ibeam, 3 standard arrow */
  readonly cursorMetaKind: number;
  readonly arrowGlyph: CursorGlyph | null;

  constructor(init?: CursorVisualStateInit) {
    this.cursorGlyphs = init !== undefined && init.cursorGlyphs !== undefined
      ? new Map<number, CursorGlyph>(init.cursorGlyphs)
      : new Map<number, CursorGlyph>();
    this.currentCursorId = init !== undefined && init.currentCursorId !== undefined ? init.currentCursorId : 0;
    this.cursorVisible = init !== undefined && init.cursorVisible !== undefined ? init.cursorVisible : true;
    this.cursorHiddenSeq = init !== undefined && init.cursorHiddenSeq !== undefined ? init.cursorHiddenSeq : 0;
    this.cursorMetaKind = init !== undefined && init.cursorMetaKind !== undefined ? init.cursorMetaKind : 0;
    this.arrowGlyph = init !== undefined && init.arrowGlyph !== undefined ? init.arrowGlyph : null;
  }
}

export interface EasyTierPeer {
  readonly uri: string;
  readonly public_key: string | null;
}

export interface EasyTierRoom {
  readonly name: string;
  readonly secret: string;
  readonly peers: EasyTierPeer[];
  readonly relay_peer?: EasyTierPeer | null;
  readonly secure_mode: boolean;
}

export enum EasyTierOp {
  Idle = 'Idle',
  Installing = 'Installing',
  Uninstalling = 'Uninstalling',
}

export interface EasyTierStateInit {
  installed?: boolean;
  enabled?: boolean;
  op?: EasyTierOp;
  room?: EasyTierRoom | null;
  error?: string | null;
}

export class EasyTierState {
  readonly installed: boolean;
  readonly enabled: boolean;
  readonly op: EasyTierOp;
  readonly room: EasyTierRoom | null;
  readonly error: string | null;

  constructor(init?: EasyTierStateInit) {
    this.installed = init !== undefined && init.installed !== undefined ? init.installed : false;
    this.enabled = init !== undefined && init.enabled !== undefined ? init.enabled : false;
    this.op = init !== undefined && init.op !== undefined ? init.op : EasyTierOp.Idle;
    this.room = init !== undefined && init.room !== undefined ? init.room : null;
    this.error = init !== undefined && init.error !== undefined ? init.error : null;
  }

  get busy(): boolean {
    return this.op !== EasyTierOp.Idle;
  }
}
