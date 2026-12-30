import { MobileUiStrings as Texts } from './MobileUiSpec';
import { Want } from '@kit.AbilityKit';
import { curves, window } from '@kit.ArkUI';
import { pasteboard } from '@kit.BasicServicesKit';
import { http } from '@kit.NetworkKit';
import { getActiveAbilityContext, getActiveWindow } from '../../entryability/EntryAbility';
import {
  AppLanguage,
  DeviceItem,
  EasyTierRoom,
  NetworkCheckItem,
  NetworkCheckLevel,
  OwnRelay,
  ThemeMode,
} from '../model/Models';
import {
  easyTierRooms,
  rcAppStore,
  RcAppStore,
} from '../state/RcAppStore';
import { EasyTierPublicPeer, peerLine } from '../state/EasyTierPrefs';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { ReleaseNotesPayload, ReleaseNotesPrefs, ReleaseNotesStore } from '../update/ReleaseNotesStore';
import {
  parseUpdateManifest,
  resolveUpToDateVariant,
  selectBestUpdateCandidate,
  UpdateCandidate,
  UpdateChannel,
  UpToDateVariant,
} from '../update/UpdateLogic';
import { AutoUnlockCredentialSheet, AutoUnlockExpandedContent } from './AutoUnlockSettingsCard';
import {
  AmbientWallpaperBackground,
  HairlineDivider,
  LiquidGlassGroup,
  LiquidRowPillButton,
  LiquidRowSplitPillButton,
  LiquidSheetButton,
  NavBackButton,
  PillButtonStyle,
  RcSwitch,
  RcSymbols,
  SectionHeader,
  StatusDot,
} from './DesignSystem';
import { createGlassBackdrop, GlassBackdrop, scaleGlassBlurRadius } from './GlassBackdrop';
import { MotionParams, SCALE_PRESS_PILL } from './Motion';
import { GlassRimDrawModifier } from './OhosGlassEffect';
import { QrScannerScreen } from './QrScannerScreen';
import { ReleaseNotesOverlay } from './ReleaseNotesOverlay';
import {
  DARK_GLASS_RIM_STOPS,
  getRcPalette,
  LIGHT_GLASS_RIM_STOPS,
  RcPalette,
  RcRadii,
} from './Theme';

const EASYTIER_PLUGIN_REPO_URL: string = 'https://github.com/Peteroooooooo/rc-easytier-plugin';
const RELEASES_FALLBACK_URL: string = 'https://github.com/Peteroooooooo/remote-control/releases';
const UPDATE_MANIFEST_URLS: string[] = [
  'https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/latest.json',
  'https://raw.githubusercontent.com/Peteroooooooo/remote-control/release-manifests/latest.json',
  'https://github.com/Peteroooooooo/remote-control/releases/latest/download/latest.json',
];
const UPDATE_PRERELEASE_MANIFEST_URLS: string[] = [
  'https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/prerelease.json',
  'https://raw.githubusercontent.com/Peteroooooooo/remote-control/release-manifests/prerelease.json',
];
const MAX_DEVICE_NAME_LEN: number = 32;

interface SegmentChoice {
  readonly id: string;
  readonly label: string;
}

function truncateDeviceId(id: string): string {
  if (id.length <= 16) {
    return id;
  }
  return `${id.slice(0, 8)}…${id.slice(id.length - 8)}`;
}

function copyPlainText(text: string): boolean {
  try {
    const data: pasteboard.PasteData = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text);
    pasteboard.getSystemPasteboard().setDataSync(data);
    return true;
  } catch {
    return false;
  }
}

function netCheckLevelColor(level: NetworkCheckLevel, p: RcPalette): string {
  switch (level) {
    case NetworkCheckLevel.Ok:
      return p.greenText;
    case NetworkCheckLevel.Info:
      return p.label2;
    case NetworkCheckLevel.Warn:
      return p.warnText;
    case NetworkCheckLevel.Error:
      return p.redText;
  }
}

@ComponentV2
struct CompactSegmentedControl {
  @Param choices: SegmentChoice[] = [];
  @Param selectedId: string = '';
  @Param controlWidth: number = 204;
  @Event onSelect: (id: string) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressedId: string = '';
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get selectedIndex(): number {
    for (let i = 0; i < this.choices.length; i++) {
      if (this.choices[i].id === this.selectedId) {
        return i;
      }
    }
    return 0;
  }

  @Computed
  get segWidth(): number {
    const count: number = Math.max(1, this.choices.length);
    return (this.controlWidth - 6) / count;
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      Column()
        .width(this.segWidth)
        .height(30)
        .borderRadius(RcRadii.pill)
        .backgroundColor(this.palette.segThumb)
        .border({ width: 0.5, color: this.palette.segThumbBorder, radius: RcRadii.pill })
        .shadow(
          !this.env.isDark
            ? { radius: 3, color: this.palette.segThumbShadow, offsetX: 0, offsetY: 1 }
            : { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 },
        )
        .translate({ x: this.segWidth * this.selectedIndex })
        .animation({ curve: curves.interpolatingSpring(0, 1, 460, 30.8) })
        .hitTestBehavior(HitTestMode.None)
        .focusable(false)

      Row() {
        ForEach(this.choices, (choice: SegmentChoice) => {
          Stack({ alignContent: Alignment.Center }) {
            Text(choice.label)
              .fontSize(12)
              .fontWeight(this.selectedId === choice.id ? 600 : FontWeight.Medium)
              .fontColor(this.selectedId === choice.id ? this.palette.label : this.palette.label2)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .animation({ duration: 180, curve: Curve.EaseInOut })
          }
          .layoutWeight(1)
          .height(30)
          .padding({ left: 4, right: 4 })
          .borderRadius(RcRadii.pill)
          .scale({
            x: this.pressedId === choice.id ? SCALE_PRESS_PILL : 1.0,
            y: this.pressedId === choice.id ? SCALE_PRESS_PILL : 1.0,
          })
          .animation(MotionParams.liquidPress(this.pressedId === choice.id))
          .onTouch((event: TouchEvent) => {
            if (event.type === TouchType.Down) {
              this.pressedId = choice.id;
            } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
              if (this.pressedId === choice.id) {
                this.pressedId = '';
              }
            }
          })
          .onClick(() => {
            if (this.selectedId !== choice.id) {
              this.onHaptic();
              this.onSelect(choice.id);
            }
          })
        }, (choice: SegmentChoice) => `${choice.id}_${choice.label}`)
      }
      .width('100%')
      .height(30)
      .alignItems(VerticalAlign.Center)
    }
    .width(this.controlWidth)
    .height(36)
    .padding(3)
    .borderRadius(RcRadii.pill)
    .backgroundColor(this.palette.segTrack)
  }
}

@ComponentV2
export struct SettingsScreen {
  @Param appVersion: string = '1.2.3';
  @Param appVersionCode: number = 123;
  @Param showQrScanner: boolean = false;
  @Event onQrScannerChange: (open: boolean) => void = () => {};
  @Event onConfirmRelayRoom: (room: EasyTierRoom) => void = () => {};
  @Event onBack: () => void = () => {};
  @Event onRegisterBackHandler: (handler: (() => boolean) | null) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private scrolled: boolean = false;
  @Local private copiedId: boolean = false;
  @Local private copiedNetReport: boolean = false;
  @Local private netCollapsed: boolean = false;
  @Local private showRenameDialog: boolean = false;
  @Local private nameDraft: string = '';
  @Local private nameInputFocused: boolean = false;
  @Local private autoUnlockExpanded: boolean = false;
  @Local private editingAutoUnlockDevice: DeviceItem | null = null;

  @Local private relayFormOpen: boolean = false;
  @Local private relayCode: string = '';
  @Local private relayAdding: boolean = false;
  private scanningRelay: boolean = false;

  // EasyTier form state
  @Local private easyTierExpanded: boolean = false;
  @Local private easyTierAdvancedOpen: boolean = false;
  @Local private easyTierName: string = '';
  @Local private easyTierPassword: string = '';
  @Local private easyTierShowPassword: boolean = false;
  @Local private easyTierPresets: EasyTierPublicPeer[] = [];
  @Local private easyTierSelectedPublic: string[] = [];
  @Local private easyTierSecure: boolean = false;
  @Local private easyTierQr: string = '';
  @Local private easyTierCustomPeers: string = '';
  @Local private easyTierRelayPeer: string = '';
  @Local private easyTierFormError: string | null = null;
  @Local private easyTierCustomPeerError: string | null = null;
  @Local private easyTierSaving: boolean = false;
  @Local private easyTierShowSaved: boolean = false;

  // Update check state
  @Local private updatePhase: 'idle' | 'checking' | 'upToDate' | 'available' | 'failed' = 'idle';
  @Local private updateChannel: UpdateChannel = 'prerelease';
  @Local private latestVersion: string = '';
  @Local private latestIsPrerelease: boolean = false;
  @Local private latestNotes: string = '';
  @Local private latestDownloadUrl: string = '';
  @Local private updateError: string = '';
  @Local private updateMenuOpen: boolean = false;

  // IME keyboard avoidance state
  @Local private rootHeightVp: number = 0;
  @Local private keyboardHeightVp: number = 0;

  @Local private localReleaseNotes: ReleaseNotesPayload | null = null;

  private store: RcAppStore = rcAppStore;
  private env: WindowEnvStore = windowEnv;
  private scroller: Scroller = new Scroller();
  private sheetBackdrop: GlassBackdrop = createGlassBackdrop(true, 26, 1.0);
  private readonly updateMenuRimModifier: GlassRimDrawModifier = new GlassRimDrawModifier(
    18,
    0.9,
    DARK_GLASS_RIM_STOPS,
  );
  private releaseNotesPrefs: ReleaseNotesPrefs = new ReleaseNotesPrefs();
  private copiedIdTimer: number = -1;
  private copiedNetTimer: number = -1;
  private easyTierSavedTimer: number = -1;
  private keyboardWindow: window.Window | undefined = undefined;
  private readonly onKeyboardHeight = (heightPx: number): void => {
    this.keyboardHeightVp = this.getUIContext().px2vp(heightPx);
  };

  aboutToAppear(): void {
    this.store.probeOwnRelays(true);
    try {
      this.easyTierPresets = easyTierRooms.publicPeers();
    } catch {
      this.store.showToast(this.env.isChinese ? '无法加载公共节点' : 'Could not load public peers.');
    }
    this.syncEasyTierFormFromRoom(this.store.easyTier.room);
    this.onRegisterBackHandler((): boolean => this.handleBack());
    const win = getActiveWindow();
    if (win !== undefined) {
      win.on('keyboardHeightChange', this.onKeyboardHeight);
      this.keyboardWindow = win;
      this.onKeyboardHeight(win.getWindowAvoidArea(window.AvoidAreaType.TYPE_KEYBOARD).bottomRect.height);
    }
  }

  aboutToDisappear(): void {
    this.store.probeOwnRelays(false);
    this.onRegisterBackHandler(null);
    if (this.keyboardWindow !== undefined) {
      this.keyboardWindow.off('keyboardHeightChange', this.onKeyboardHeight);
      this.keyboardWindow = undefined;
    }
    this.keyboardHeightVp = 0;
    if (this.copiedIdTimer >= 0) {
      clearTimeout(this.copiedIdTimer);
      this.copiedIdTimer = -1;
    }
    if (this.copiedNetTimer >= 0) {
      clearTimeout(this.copiedNetTimer);
      this.copiedNetTimer = -1;
    }
    if (this.easyTierSavedTimer >= 0) {
      clearTimeout(this.easyTierSavedTimer);
      this.easyTierSavedTimer = -1;
    }
  }

  private handleBack(): boolean {
    if (this.updateMenuOpen) {
      this.updateMenuOpen = false;
      return true;
    }
    if (this.easyTierQr) { this.easyTierQr = ''; return true; }

    if (this.editingAutoUnlockDevice !== null) {
      this.editingAutoUnlockDevice = null;
      return true;
    }
    if (this.easyTierAdvancedOpen) {
      this.easyTierAdvancedOpen = false;
      return true;
    }
    if (this.showRenameDialog) {
      this.showRenameDialog = false;
      return true;
    }
    if (this.localReleaseNotes !== null) {
      this.localReleaseNotes = null;
      return true;
    }
    return false;
  }

  @Monitor('store.networkCheck')
  onNetworkCheckChanged(): void {
    if (this.store.networkCheck.kind === 'running' || this.store.networkCheck.kind === 'done') {
      this.netCollapsed = false;
    }
  }

  @Monitor('store.easyTier')
  onEasyTierStateChanged(): void {
    this.syncEasyTierFormFromRoom(this.store.easyTier.room);
  }

  private syncEasyTierFormFromRoom(room: EasyTierRoom | null): void {
    const presets = this.easyTierPresets.map((p: EasyTierPublicPeer): string => p.uri);
    this.easyTierName = room?.name ?? '';
    this.easyTierPassword = room?.secret ?? '';
    this.easyTierSecure = room?.secure_mode ?? false;
    const relay = room?.relay_peer;
    this.easyTierRelayPeer = relay == null ? '' : peerLine(relay);
    const lines = room === null ? presets : room.peers.map(peerLine);
    this.easyTierSelectedPublic = lines.filter((line: string): boolean => presets.includes(line));
    this.easyTierCustomPeers = lines.filter((line: string): boolean => !presets.includes(line)).join('\n');
    this.easyTierFormError = null;
    this.easyTierCustomPeerError = null;
  }

  private collectEasyTierPeers(): string[] {
    return this.easyTierSelectedPublic.concat(this.easyTierCustomPeers.split(/\s+/).filter((line: string): boolean => line.length > 0));
  }

  private draftRoom(): EasyTierRoom {
    const room: EasyTierRoom = {
      name: this.easyTierName, secret: this.easyTierPassword,
      peers: easyTierRooms.parsePeers(this.collectEasyTierPeers()), secure_mode: this.easyTierSecure,
      relay_peer: easyTierRooms.parseRelayPeer(this.easyTierRelayPeer),
    };
    return easyTierRooms.normalize(room);
  }

  private roomError(field: string): string {
    const zh = this.env.isChinese;
    switch (field) {
      case 'code': return zh ? '房间配置超过 512 字符，无法生成二维码。仍可完整保存。' : 'Room code exceeds 512 characters. You can still save the full room.';
      case 'name':
      case 'secret': return zh ? '请填写房间名和密码' : 'Enter a room name and password.';
      case 'peers': return zh ? '请至少选择或填写一个节点' : 'Select or enter at least one peer.';
      case 'relay_peer.mismatch': return zh ? '核心未保留指定中转地址或公钥，未应用设置。' : 'The core did not retain the specified relay and key. Settings were not applied.';
      case 'relay_peer': return zh ? '请填写自建节点，不可使用公共发现节点。' : 'Use a self-hosted relay, not a public discovery peer.';
      case 'peers.uri': return zh ? '节点地址格式不正确' : 'Check the peer address format.';
      case 'peers.public_key': return zh ? '节点公钥无效，或同一地址的公钥冲突' : 'A peer key is invalid or conflicts with another key for that address.';
      case 'secure_mode': return zh ? '固定节点公钥前请先开启安全模式' : 'Enable Secure mode before pinning peer public keys.';
      default: return zh ? '无法应用房间设置' : 'Could not apply room settings.';
    }
  }

  private async applyRoomForm(enable: boolean): Promise<void> {
    if (this.easyTierSaving) { return; }
    this.easyTierSaving = true;
    this.easyTierFormError = null;
    try {
      const room = enable ? this.draftRoom() : null;
      const ok = await this.store.setEasyTier(room, enable);
      if (ok && enable) { this.triggerEasyTierSavedBadge(); }
      if (!ok) { this.easyTierFormError = this.roomError('rpc'); }
    } catch (error) {
      this.easyTierFormError = this.roomError((error as Error).message);
    } finally {
      if (this.easyTierFormError !== null) { this.easyTierExpanded = true; }
      this.easyTierSaving = false;
    }
  }

  private togglePublicPeer(url: string): void {
    const next: string[] = [];
    let found: boolean = false;
    for (let i = 0; i < this.easyTierSelectedPublic.length; i++) {
      if (this.easyTierSelectedPublic[i] === url) {
        found = true;
      } else {
        next.push(this.easyTierSelectedPublic[i]);
      }
    }
    if (!found) {
      next.push(url);
    }
    this.easyTierSelectedPublic = next;
    this.easyTierFormError = null;
  }

  private triggerEasyTierSavedBadge(): void {
    this.easyTierShowSaved = true;
    if (this.easyTierSavedTimer >= 0) {
      clearTimeout(this.easyTierSavedTimer);
    }
    this.easyTierSavedTimer = setTimeout((): void => {
      this.easyTierSavedTimer = -1;
      this.easyTierShowSaved = false;
    }, 1500);
  }

  private openExternalUrl(uri: string): void {
    const ctx = getActiveAbilityContext();
    if (ctx === undefined || uri.trim().length === 0) {
      return;
    }
    const want: Want = {
      action: 'ohos.want.action.viewData',
      entities: ['entity.system.browsable'],
      uri: uri.trim(),
    };
    ctx.startAbility(want).catch(() => {});
  }

  private openEasyTierRepo(): void {
    this.openExternalUrl(EASYTIER_PLUGIN_REPO_URL);
  }

  private async fetchUpdateManifest(urls: string[]): Promise<UpdateCandidate | null> {
    for (let i = 0; i < urls.length; i++) {
      const req = http.createHttp();
      try {
        const resp = await req.request(urls[i], {
          method: http.RequestMethod.GET,
          connectTimeout: 8000,
          readTimeout: 8000,
          expectDataType: http.HttpDataType.STRING,
        });
        if (resp.responseCode >= 200 && resp.responseCode < 300 && typeof resp.result === 'string') {
          const candidate: UpdateCandidate | null = parseUpdateManifest(resp.result);
          if (candidate !== null) {
            return candidate;
          }
        }
      } catch {
        // Try next mirror URL.
      } finally {
        req.destroy();
      }
    }
    return null;
  }

  private async triggerUpdateCheck(channel?: UpdateChannel): Promise<void> {
    if (this.updatePhase === 'checking') {
      return;
    }
    const targetChannel: UpdateChannel = channel ?? this.updateChannel;
    this.updateChannel = targetChannel;
    this.updateMenuOpen = false;
    this.updatePhase = 'checking';
    this.updateError = '';
    this.latestVersion = '';
    this.latestIsPrerelease = false;
    this.latestNotes = '';
    this.latestDownloadUrl = '';

    let candidates: Array<UpdateCandidate | null>;
    if (targetChannel === 'stable') {
      const stableCandidate: UpdateCandidate | null = await this.fetchUpdateManifest(UPDATE_MANIFEST_URLS);
      if (stableCandidate === null) {
        this.updateError = !this.env.isChinese ? 'Unable to reach update server' : '无法获取版本信息，请检查网络';
        this.updatePhase = 'failed';
        return;
      }
      candidates = [stableCandidate];
    } else {
      const fetched: Array<UpdateCandidate | null> = await Promise.all([
        this.fetchUpdateManifest(UPDATE_MANIFEST_URLS),
        this.fetchUpdateManifest(UPDATE_PRERELEASE_MANIFEST_URLS),
      ]);
      if (fetched[0] === null && fetched[1] === null) {
        this.updateError = !this.env.isChinese ? 'Unable to reach update server' : '无法获取版本信息，请检查网络';
        this.updatePhase = 'failed';
        return;
      }
      candidates = fetched;
    }

    const best: UpdateCandidate | null = selectBestUpdateCandidate(
      candidates,
      targetChannel,
      this.appVersion,
      this.appVersionCode,
    );
    if (best !== null) {
      this.latestVersion = best.version;
      this.latestIsPrerelease = best.isPrerelease;
      this.latestNotes = best.notes;
      this.latestDownloadUrl = best.downloadUrl;
      this.updatePhase = 'available';
    } else {
      this.updatePhase = 'upToDate';
    }
  }

  @Computed
  get bottomInset(): number {
    const removedHeight: number = this.rootHeightVp > 0 ? this.env.windowHeightVp - this.rootHeightVp : 0;
    return Math.max(this.env.safeBottom, this.keyboardHeightVp - Math.max(0, removedHeight));
  }

  @Computed
  get aboutSubtitle(): string {
    const zh: boolean = this.env.isChinese;
    if (this.updatePhase === 'checking') {
      return Texts.settingsUpdChecking(zh);
    }
    if (this.updatePhase === 'upToDate') {
      const variant: UpToDateVariant = resolveUpToDateVariant(this.updateChannel, this.appVersion);
      switch (variant) {
        case 'onPrereleaseNoNewerStable':
          return Texts.settingsUpdUpToDateOnPrerelease(zh);
        case 'stable':
          return Texts.settingsUpdUpToDateStable(zh);
        case 'prerelease':
          return Texts.settingsUpdUpToDatePrerelease(zh);
        default:
          return Texts.settingsUpdUpToDate(zh);
      }
    }
    if (this.updatePhase === 'available') {
      const prefix: string = this.latestIsPrerelease
        ? Texts.settingsUpdFoundPrereleasePrefix(zh)
        : Texts.settingsUpdFoundStablePrefix(zh);
      const firstLine: string = this.latestNotes.split('\n')[0].trim();
      return firstLine.length > 0
        ? `${prefix}${this.latestVersion} · ${firstLine}`
        : `${prefix}${this.latestVersion}`;
    }
    if (this.updatePhase === 'failed') {
      return `${Texts.settingsUpdFailedPrefix(zh)}${this.updateError}`;
    }
    return `v${this.appVersion}`;
  }

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get isWide(): boolean {
    return this.env.windowWidthVp >= 600;
  }

  @Computed
  get isCompact(): boolean {
    return this.env.windowWidthVp < 360;
  }

  @Computed
  get horizontalPad(): number {
    return this.isWide ? 24 : 16;
  }

  @Computed
  get maxContentWidth(): number {
    return this.isWide ? 960 : 640;
  }

  @Computed
  get displayDeviceName(): string {
    const custom: string = this.store.customName.trim();
    if (custom.length > 0) {
      return custom;
    }
    return this.store.modelName.length > 0 ? this.store.modelName : 'HarmonyOS';
  }

  private shortRelayHost(host: string): string {
    const h = host.trim().replace(/^\[+|\]+$/g, '');
    if (/[a-zA-Z]/.test(h) && !h.includes(':')) {
      return h.split('.')[0];
    }
    return h;
  }

  private relayStatusColor(relay: OwnRelay): string {
    if (relay.state === 'pdown' || relay.state === 'down' || relay.state === 'fail') {
      return this.palette.warnText;
    }
    return this.palette.label2;
  }

  private relayStatus(relay: OwnRelay): string {
    const zh = this.env.isChinese;
    let label: string;
    switch (relay.state) {
      case 'home': label = Texts.settingsRelayStateHome(zh); break;
      case 'on': label = Texts.settingsRelayStateOn(zh); break;
      case 'pdown': label = relay.via ? Texts.settingsRelayStatePdownVia(zh) + this.shortRelayHost(relay.via) : Texts.settingsRelayStatePdown(zh); break;
      case 'down': label = Texts.settingsRelayStateDown(zh); break;
      case 'fail': label = Texts.settingsRelayStateFail(zh); break;
      case 'off': return Texts.settingsRelayStateOff(zh);
      case 'wait': label = Texts.settingsRelayStateWait(zh); break;
    }
    if (relay.rttMs !== null) {
      return label + ' · ' + Math.max(1, relay.rttMs) + ' ms';
    }
    if (relay.state === 'wait') {
      return label + Texts.settingsRelayTestingSuffix(zh);
    }
    return relay.state === 'down' || relay.state === 'pdown' ? label + Texts.settingsRelayTimeoutSuffix(zh) : label;
  }

  private relayColor(relay: OwnRelay): string {
    switch (relay.state) {
      case 'home':
      case 'on': return this.palette.greenText;
      case 'pdown':
      case 'down':
      case 'fail': return this.palette.warnText;
      default: return this.palette.label3;
    }
  }

  private async submitRelay(code: string): Promise<void> {
    this.relayAdding = true;
    this.relayCode = code.trim();
    try {
      if (await this.store.claimOwnRelay(this.relayCode)) {
        this.relayCode = '';
        this.relayFormOpen = false;
      }
    } finally {
      this.relayAdding = false;
    }
  }

  private async pasteRelayCode(): Promise<void> {
    try {
      const data = await pasteboard.getSystemPasteboard().getData();
      const code = data.getPrimaryText()?.trim();
      if (code) {
        this.relayCode = code;
        return;
      }
    } catch {}
    this.store.showToast(Texts.clipboardFsClipboardUnavailable(this.env.isChinese));
  }

  private async importEasyTierRoom(room: EasyTierRoom): Promise<void> {
    if (room.relay_peer != null) {
      this.onConfirmRelayRoom(room);
      return;
    }
    if (await this.store.setEasyTier(room, true)) {
      this.easyTierFormError = null;
      this.store.showToast(Texts.commonSavedTick(this.env.isChinese));
    } else {
      this.easyTierFormError = this.env.isChinese ? '应用 EasyTier 房间失败' : 'Failed to apply EasyTier room.';
    }
  }

  private async pasteEasyTierRoomCode(): Promise<void> {
    try {
      const data = await pasteboard.getSystemPasteboard().getData();
      const code = data.getPrimaryText()?.trim();
      if (!code) {
        this.store.showToast(Texts.clipboardFsClipboardUnavailable(this.env.isChinese));
        return;
      }
      const parsed = easyTierRooms.decode(code);
      if (parsed === null) {
        this.easyTierFormError = !this.env.isChinese ? 'Invalid EasyTier room code.' : '无效的 EasyTier 房间码';
        return;
      }
      await this.importEasyTierRoom(parsed);
    } catch {
      this.store.showToast(Texts.clipboardFsClipboardUnavailable(this.env.isChinese));
    }
  }

  @Computed
  get themeChoices(): SegmentChoice[] {
    return [
      { id: ThemeMode.System, label: Texts.settingsThemeSystem(this.env.isChinese) },
      { id: ThemeMode.Light, label: Texts.settingsThemeLight(this.env.isChinese) },
      { id: ThemeMode.Dark, label: Texts.settingsThemeDark(this.env.isChinese) },
    ];
  }

  @Computed
  get langChoices(): SegmentChoice[] {
    return [
      { id: AppLanguage.System, label: Texts.settingsLangSystem(this.env.isChinese) },
      { id: AppLanguage.Zh, label: Texts.settingsLangZh(this.env.isChinese) },
      { id: AppLanguage.En, label: Texts.settingsLangEn(this.env.isChinese) },
    ];
  }

  @Computed
  get totalEasyTierPeerCount(): number {
    return this.collectEasyTierPeers().length;
  }

  @Computed
  get easyTierSubtitle(): string {
    const en: boolean = !this.env.isChinese;
    if (!this.store.easyTier.installed) {
      return en ? 'Unavailable on HarmonyOS' : '鸿蒙版暂不支持';
    }
    if (this.store.easyTier.enabled) {
      const room: EasyTierRoom | null = this.store.easyTier.room;
      if (room !== null && room.name.trim().length > 0) {
        return room.name;
      }
      return en ? 'On' : '已开启';
    }
    return en ? 'Off' : '未启用';
  }

  @Computed
  get autoUnlockSubtitle(): string {
    const en: boolean = !this.env.isChinese;
    const count: number = this.store.unlockVaultMeta.size;
    if (count > 0) {
      return en ? `${count} saved` : `已配置 ${count} 台`;
    }
    return en ? 'Not configured' : '未配置';
  }

  private copyDeviceId(): void {
    if (this.store.localDeviceId.length === 0) {
      return;
    }
    if (copyPlainText(this.store.localDeviceId)) {
      this.copiedId = true;
      if (this.copiedIdTimer >= 0) {
        clearTimeout(this.copiedIdTimer);
      }
      this.copiedIdTimer = setTimeout((): void => {
        this.copiedIdTimer = -1;
        this.copiedId = false;
      }, 1500);
    }
  }

  private copyNetworkReport(plainText: string): void {
    if (copyPlainText(plainText)) {
      this.copiedNetReport = true;
      if (this.copiedNetTimer >= 0) {
        clearTimeout(this.copiedNetTimer);
      }
      this.copiedNetTimer = setTimeout((): void => {
        this.copiedNetTimer = -1;
        this.copiedNetReport = false;
      }, 1500);
    }
  }

  private openReleaseNotesModal(): void {
    const payload: ReleaseNotesPayload | null = ReleaseNotesStore.currentNotes(
      this.releaseNotesPrefs,
      this.appVersion,
      this.appVersionCode,
      !this.env.isChinese,
    );
    if (payload !== null) {
      this.localReleaseNotes = payload;
    } else {
      this.store.showToast(`v${this.appVersion} (${this.appVersionCode})`);
    }
  }

  private saveDeviceName(): void {
    this.store.setCustomName(this.nameDraft.trim());
    this.showRenameDialog = false;
  }

  @Builder
  private buildTopBar(): void {
    Column() {
      Row({ space: 8 }) {
        NavBackButton({
          compact: false,
          accessibilityLabel: Texts.commonBack(this.env.isChinese),
          onAction: () => {
            this.onBack();
          },
          onHaptic: () => this.onHaptic(),
        })

        Text(Texts.commonSettings(this.env.isChinese))
          .fontSize(18)
          .fontWeight(600)
          .fontColor(this.palette.label)
          .letterSpacing(-0.2)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
      }
      .width('100%')
      .constraintSize({ maxWidth: this.maxContentWidth })
      .height(56)
      .padding({
        left: this.horizontalPad + this.env.safeLeft,
        right: this.horizontalPad + this.env.safeRight,
      })
      .alignItems(VerticalAlign.Center)

      if (this.scrolled) {
        HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })
      }
    }
    .width('100%')
    .padding({ top: this.env.safeTop })
    .backgroundColor(this.scrolled ? this.palette.navStuck : '#00000000')
    .backdropBlur(this.scrolled ? Math.max(0, Math.round(scaleGlassBlurRadius(22, this.env.glassBlur))) : 0)
    .alignItems(HorizontalAlign.Center)
  }

  // ---- Section 1: This Device ----

  @Builder
  private buildThisDeviceSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: Texts.settingsSecThisDevice(this.env.isChinese), darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        // Device Name row
        Row({ space: 10 }) {
          Text(Texts.settingsDeviceNameLabel(this.env.isChinese))
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          Text(this.displayDeviceName)
            .fontSize(14.5)
            .fontColor(this.palette.label2)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .constraintSize({ maxWidth: 180 })
            .textAlign(TextAlign.End)

          SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
            .fontSize(16)
            .fontColor([this.palette.label3])
            .renderingStrategy(SymbolRenderingStrategy.SINGLE)
        }
        .width('100%')
        .constraintSize({ minHeight: 52 })
        .padding({ left: 16, right: 16, top: 10, bottom: 10 })
        .alignItems(VerticalAlign.Center)
        .onClick(() => {
          this.onHaptic();
          this.nameDraft = this.store.customName;
          this.showRenameDialog = true;
        })

        // Device ID row (hidden when blank)
        if (this.store.localDeviceId.trim().length > 0) {
          HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

          Row({ space: 10 }) {
            Text(Texts.settingsDeviceIdLabel(this.env.isChinese))
              .fontSize(15)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)

            if (this.copiedId) {
              Row({ space: 4 }) {
                SymbolGlyph(RcSymbols.CHECK)
                  .fontSize(14)
                  .fontColor([this.palette.greenText])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                Text(!this.env.isChinese ? 'Copied' : '已复制')
                  .fontSize(13.5)
                  .fontWeight(600)
                  .fontColor(this.palette.greenText)
                  .maxLines(1)
              }
              .alignItems(VerticalAlign.Center)
              .transition(TransitionEffect.OPACITY.animation({ duration: 150, curve: Curve.EaseOut }))
            } else {
              Text(truncateDeviceId(this.store.localDeviceId))
                .fontSize(14)
                .fontFamily('monospace')
                .fontColor(this.palette.label2)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .transition(TransitionEffect.OPACITY.animation({ duration: 150, curve: Curve.EaseOut }))
            }
          }
          .width('100%')
          .constraintSize({ minHeight: 52 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            this.onHaptic();
            this.copyDeviceId();
          })
        }
      }
    }
    .width('100%')
  }

  // ---- Section 2: Appearance & Language ----

  @Builder
  private buildAppearanceSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: Texts.settingsSecAppearance(this.env.isChinese), darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Row({ space: 10 }) {
          Text(Texts.settingsThemeTitle(this.env.isChinese))
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          CompactSegmentedControl({
            choices: this.themeChoices,
            selectedId: this.store.themeMode,
            controlWidth: this.isCompact ? 188 : 204,
            onSelect: (id: string) => {
              this.store.setThemeMode(id as ThemeMode);
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .constraintSize({ minHeight: 52 })
        .padding({ left: 16, right: 16, top: 8, bottom: 8 })
        .alignItems(VerticalAlign.Center)

        HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

        Row({ space: 10 }) {
          Text(Texts.settingsLangTitle(this.env.isChinese))
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          CompactSegmentedControl({
            choices: this.langChoices,
            selectedId: this.store.appLanguage,
            controlWidth: this.isCompact ? 188 : 204,
            onSelect: (id: string) => {
              this.store.setAppLanguage(id as AppLanguage);
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .constraintSize({ minHeight: 52 })
        .padding({ left: 16, right: 16, top: 8, bottom: 8 })
        .alignItems(VerticalAlign.Center)
      }
    }
    .width('100%')
  }

  // ---- Section 3: Relay management ----

  @Builder
  private buildRelaySection(): void {
    Column({ space: 8 }) {
      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Row({ space: 12 }) {
          Column({ space: 4 }) {
            Text(Texts.settingsPublicRelaysTitle(this.env.isChinese)).fontSize(15).fontColor(this.palette.label)
            Text(Texts.settingsPublicRelaysDesc(this.env.isChinese)).fontSize(12.5).fontColor(this.palette.label2)
          }.alignItems(HorizontalAlign.Start).layoutWeight(1)
          RcSwitch({
            checked: this.store.publicRelays, darkOverlay: false,
            onCheckedChange: (enabled: boolean) => { this.store.setPublicRelays(enabled); },
            onHaptic: () => this.onHaptic(),
          }).accessibilityText(Texts.settingsPublicRelaysTitle(this.env.isChinese))
        }.width('100%').padding(16)
      }

      SectionHeader({
        title: Texts.settingsSecPrivateRelays(this.env.isChinese),
        trailingText: this.store.relayProbeRunning ? Texts.settingsRelayProbing(this.env.isChinese) : Texts.settingsRelayReprobe(this.env.isChinese),
        onTrailingClick: () => {
          if (this.store.ownRelayCount > 0 && !this.store.relayProbeRunning) {
            this.store.probeOwnRelays();
          }
        },
      })
      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Repeat<OwnRelay>(this.store.ownRelays)
          .each((ri: RepeatItem<OwnRelay>) => {
            Column() {
              if (ri.item.pendingRemove) {
                Row({ space: 8 }) {
                  Text(Texts.settingsRelayRemovedPrefix(this.env.isChinese) + this.shortRelayHost(ri.item.host))
                    .fontSize(13.5).fontColor(this.palette.label2).layoutWeight(1)
                    .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
                  LiquidRowPillButton({
                    text: Texts.settingsRelayUndo(this.env.isChinese),
                    onAction: () => { this.store.undoRemoveOwnRelay(ri.item.url); },
                    onHaptic: () => this.onHaptic(),
                  })
                }.width('100%').padding({ left: 14, right: 14, top: 8, bottom: 8 })
              } else {
                Row({ space: 8 }) {
                  StatusDot({ color: this.relayColor(ri.item), dotSize: 7, breathing: false })
                  Column({ space: 1 }) {
                    Text(this.shortRelayHost(ri.item.host))
                      .fontSize(13.5).fontWeight(FontWeight.Medium)
                      .fontColor(ri.item.enabled ? this.palette.label : this.palette.label3)
                      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
                    Text(this.relayStatus(ri.item))
                      .fontSize(11.5).fontColor(this.relayStatusColor(ri.item))
                      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
                  }.alignItems(HorizontalAlign.Start).layoutWeight(1)
                  if (ri.item.enabled) {
                    Text(ri.item.primary
                      ? (this.env.isChinese ? '首选' : 'Primary')
                      : (this.env.isChinese ? '设首选' : 'Pin'))
                      .fontSize(11.5).fontWeight(FontWeight.Medium)
                      .fontColor(ri.item.primary ? this.palette.accent : this.palette.label2)
                      .backgroundColor(ri.item.primary ? this.palette.accentTint : this.palette.bgField)
                      .border({ width: 0.75, color: ri.item.primary ? this.palette.accent : this.palette.popBorder })
                      .borderRadius(999)
                      .padding({ left: 8, right: 8, top: 4, bottom: 4 })
                      .accessibilityText(ri.item.primary
                        ? Texts.settingsRelayClearPrimary(this.env.isChinese)
                        : Texts.settingsRelaySetPrimary(this.env.isChinese))
                      .onClick(() => {
                        this.onHaptic();
                        this.store.setPrimaryRelay(ri.item.primary ? '' : ri.item.url);
                      })
                  }
                  RcSwitch({
                    checked: ri.item.enabled, darkOverlay: false,
                    onCheckedChange: (enabled: boolean) => { this.store.setOwnRelayEnabled(ri.item.url, enabled); },
                    onHaptic: () => this.onHaptic(),
                  }).accessibilityText(this.shortRelayHost(ri.item.host))
                  Text('×')
                    .fontSize(16).fontColor(this.palette.label3)
                    .width(26).height(26).textAlign(TextAlign.Center)
                    .accessibilityText(Texts.settingsRelayRemove(this.env.isChinese))
                    .onClick(() => {
                      this.onHaptic();
                      this.store.removeOwnRelay(ri.item.url);
                    })
                }.width('100%').padding({ left: 14, right: 14, top: 8, bottom: 8 })
              }
              HairlineDivider({ insetStart: 14, darkOverlay: false })
            }.width('100%')
          })
          .key((r: OwnRelay) => r.url)

        Column({ space: 8 }) {
          if (this.store.ownRelays.length === 0) {
            Text(Texts.settingsRelayEmptyHint(this.env.isChinese)).fontSize(12.5).fontColor(this.palette.label2)
          }
          if (!this.store.publicRelays && this.store.ownRelayCount === 0) {
            Text(Texts.settingsRelayAllDisabledNotice(this.env.isChinese)).fontSize(12.5).fontColor(this.palette.warnText)
          }
          LiquidRowPillButton({
            text: Texts.settingsRelayAddRow(this.env.isChinese), isEnabled: !this.relayAdding,
            onAction: () => { this.relayFormOpen = !this.relayFormOpen; },
            onHaptic: () => this.onHaptic(),
          })
          if (this.relayFormOpen) {
            TextInput({ text: this.relayCode, placeholder: Texts.settingsRelayCodeHint(this.env.isChinese) })
              .width('100%').enabled(!this.relayAdding)
              .onChange((code: string) => { this.relayCode = code; })
            Row({ space: 8 }) {
              PasteButton({ text: PasteDescription.PASTE, buttonType: ButtonType.Capsule })
                .height(36).fontSize(13).enabled(!this.relayAdding)
                .onClick((_e: ClickEvent, result: PasteButtonOnClickResult) => {
                  if (result === PasteButtonOnClickResult.SUCCESS) { this.pasteRelayCode(); }
                })
              LiquidRowPillButton({
                text: Texts.settingsRelayScanBtn(this.env.isChinese), isEnabled: !this.relayAdding,
                onAction: () => { this.scanningRelay = true; this.onQrScannerChange(true); },
                onHaptic: () => this.onHaptic(),
              })
              LiquidRowPillButton({
                text: this.relayAdding ? Texts.settingsRelayAddingBtn(this.env.isChinese) : Texts.settingsRelayAddBtn(this.env.isChinese),
                primary: true, isEnabled: !this.relayAdding && this.relayCode.trim().length > 0,
                onAction: () => { this.submitRelay(this.relayCode); },
                onHaptic: () => this.onHaptic(),
              })
            }
          }
        }.width('100%').padding(16).alignItems(HorizontalAlign.Start)
      }
    }.width('100%')
  }

  // ---- Section 4: Network ----

  @Builder
  private buildNetworkSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: Texts.settingsSecNetwork(this.env.isChinese), darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Column() {
          Row({ space: 10 }) {
            Column({ space: 2 }) {
              Text(Texts.settingsNetCheckTitle(this.env.isChinese))
                .fontSize(15)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })

              if (this.store.networkCheck.kind === 'running') {
                Text(Texts.settingsNetCheckRunning(this.env.isChinese))
                  .fontSize(12.5)
                  .fontColor(this.palette.label2)
                  .lineHeight(17)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              } else if (this.store.networkCheck.kind === 'done') {
                Text(
                  `${this.store.networkCheck.report.summary} · ${(this.store.networkCheck.report.elapsedMs / 1000).toFixed(1)}s`,
                )
                  .fontSize(12.5)
                  .fontColor(netCheckLevelColor(this.store.networkCheck.report.level, this.palette))
                  .lineHeight(17)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              } else if (this.store.networkCheck.kind === 'failed') {
                Text(Texts.settingsNetCheckFailedPrefix(this.env.isChinese) + this.store.networkCheck.message)
                  .fontSize(12.5)
                  .fontColor(this.palette.redText)
                  .lineHeight(17)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              }
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            Row({ space: 8 }) {
              if (this.store.networkCheck.kind === 'idle') {
                LiquidRowPillButton({
                  text: Texts.settingsNetCheckStart(this.env.isChinese),
                  primary: false,
                  onAction: () => {
                    this.store.runNetworkDiagnosis();
                  },
                  onHaptic: () => this.onHaptic(),
                })
              } else if (this.store.networkCheck.kind === 'running') {
                LiquidRowPillButton({
                  text: Texts.settingsNetCheckBusy(this.env.isChinese),
                  primary: false,
                  isEnabled: false,
                  onAction: () => {},
                  onHaptic: () => {},
                })
              } else if (this.store.networkCheck.kind === 'done') {
                LiquidRowPillButton({
                  text: Texts.settingsNetCheckRetest(this.env.isChinese),
                  primary: false,
                  onAction: () => {
                    this.store.runNetworkDiagnosis();
                  },
                  onHaptic: () => this.onHaptic(),
                })
                if (this.store.networkCheck.report.checks.length > 0) {
                  SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                    .fontSize(16)
                    .fontColor([this.palette.label2])
                    .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                    .rotate({ angle: !this.netCollapsed ? 270 : 90 })
                    .animation({ duration: 200, curve: Curve.EaseInOut })
                }
              } else {
                LiquidRowPillButton({
                  text: Texts.commonRetry(this.env.isChinese),
                  primary: false,
                  onAction: () => {
                    this.store.runNetworkDiagnosis();
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
            }
            .alignItems(VerticalAlign.Center)
          }
          .width('100%')
          .constraintSize({ minHeight: this.store.networkCheck.kind === 'idle' ? 52 : 64 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            if (
              this.store.networkCheck.kind === 'done' &&
              this.store.networkCheck.report.checks.length > 0
            ) {
              this.onHaptic();
              this.netCollapsed = !this.netCollapsed;
            }
          })

          if (
            this.store.networkCheck.kind === 'done' &&
            this.store.networkCheck.report.checks.length > 0 &&
            !this.netCollapsed
          ) {
            Column() {
              HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })

              ForEach(this.store.networkCheck.report.checks, (item: NetworkCheckItem, idx: number) => {
                Column() {
                  if (idx > 0) {
                    HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })
                  }
                  Column() {
                    Row() {
                      StatusDot({
                        color: netCheckLevelColor(item.level, this.palette),
                        breathing: false,
                        dotSize: 7,
                      })
                      Blank().width(9)
                      Text(item.title)
                        .fontSize(14)
                        .fontWeight(FontWeight.Medium)
                        .fontColor(this.palette.label)
                        .maxLines(1)
                        .textOverflow({ overflow: TextOverflow.Ellipsis })
                        .layoutWeight(1)
                      Blank().width(8)
                      Text(item.value)
                        .fontSize(13)
                        .fontWeight(FontWeight.Medium)
                        .fontColor(netCheckLevelColor(item.level, this.palette))
                        .maxLines(1)
                    }
                    .width('100%')
                    .alignItems(VerticalAlign.Center)

                    if (item.detail.length > 0) {
                      Text(item.detail)
                        .fontSize(12)
                        .fontColor(this.palette.label2)
                        .lineHeight(17)
                        .padding({ left: 16, top: 3 })
                        .width('100%')
                    }
                  }
                  .width('100%')
                  .padding({ left: 16, right: 16, top: 11, bottom: 11 })
                  .alignItems(HorizontalAlign.Start)
                }
                .width('100%')
              }, (item: NetworkCheckItem) => item.id)

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              Row() {
                Blank()
                LiquidRowPillButton({
                  text: this.copiedNetReport ? Texts.settingsCopiedTick(this.env.isChinese) : Texts.settingsNetCheckCopyReport(this.env.isChinese),
                  primary: false,
                  onAction: () => {
                    if (this.store.networkCheck.kind === 'done') {
                      this.copyNetworkReport(this.store.networkCheck.report.plainText);
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .padding({ left: 16, right: 16, top: 10, bottom: 10 })
              .alignItems(VerticalAlign.Center)
            }
            .width('100%')
            .backgroundColor(this.palette.bgGroupedMuted)
          }
        }
        .width('100%')
      }
    }
    .width('100%')
  }

  // ---- Section 5: Plugins (EasyTier + Auto-Unlock in single card) ----

  @Builder
  private buildPluginsSection(): void {
    Column({ space: 8 }) {
      SectionHeader({
        title: !this.env.isChinese ? 'Plugins' : '插件',
        darkOverlay: false,
      })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        // ---- EasyTier ----
        Column() {
          Row({ space: 10 }) {
            Column({ space: 2 }) {
              Text('EasyTier')
                .fontSize(15)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
              Text(this.easyTierSubtitle)
                .fontSize(12.5)
                .fontColor(this.store.easyTier.enabled ? this.palette.greenText : this.palette.label2)
                .lineHeight(17)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            if (this.store.easyTier.installed) {
              Row({ space: 8 }) {
                RcSwitch({
                  checked: this.store.easyTier.enabled,
                  darkOverlay: false,
                  onCheckedChange: (enable: boolean) => { this.applyRoomForm(enable); },
                  onHaptic: () => this.onHaptic(),
                })

                SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                  .fontSize(16)
                  .fontColor([this.palette.label2])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                  .rotate({ angle: this.easyTierExpanded ? 270 : 90 })
                  .animation({ duration: 200, curve: Curve.EaseInOut })
              }
              .alignItems(VerticalAlign.Center)
            }
          }
          .width('100%')
          .constraintSize({ minHeight: 64 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            if (!this.store.easyTier.installed) {
              return;
            }
            this.onHaptic();
            this.easyTierExpanded = !this.easyTierExpanded;
          })

          if (this.store.easyTier.installed && this.easyTierExpanded) {
            Column() {
              HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })

              // Room name row
              Row({ space: 10 }) {
                Text(!this.env.isChinese ? 'Room name' : '房间名')
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .constraintSize({ minWidth: 76 })

                TextInput({
                  text: this.easyTierName,
                  placeholder: !this.env.isChinese ? 'Enter room name' : '输入房间名',
                })
                  .fontSize(14.5)
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .caretColor(this.palette.accent)
                  .textAlign(TextAlign.End)
                  .backgroundColor('#00000000')
                  .padding(0)
                  .layoutWeight(1)
                  .onChange((val: string) => {
                    this.easyTierName = val.replace(/\n/g, '');
                    this.easyTierFormError = null;
                  })
              }
              .width('100%')
              .constraintSize({ minHeight: 50 })
              .padding({ left: 16, right: 16, top: 6, bottom: 6 })
              .alignItems(VerticalAlign.Center)

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              // Room password row
              Row({ space: 10 }) {
                Text(!this.env.isChinese ? 'Password' : '房间密码')
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .constraintSize({ minWidth: 76 })

                TextInput({
                  text: this.easyTierPassword,
                  placeholder: !this.env.isChinese ? 'Enter password' : '输入房间密码',
                })
                  .type(this.easyTierShowPassword ? InputType.Normal : InputType.Password)
                  .showPasswordIcon(false)
                  .fontSize(14.5)
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .caretColor(this.palette.accent)
                  .textAlign(TextAlign.End)
                  .backgroundColor('#00000000')
                  .padding(0)
                  .layoutWeight(1)
                  .onChange((val: string) => {
                    this.easyTierPassword = val.replace(/\n/g, '');
                    this.easyTierFormError = null;
                  })

                Stack({ alignContent: Alignment.Center }) {
                  SymbolGlyph(this.easyTierShowPassword ? RcSymbols.EYE_SLASH : $r('sys.symbol.eye'))
                    .fontSize(18)
                    .fontColor([this.palette.label2])
                    .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                }
                .width(34)
                .height(34)
                .borderRadius(17)
                .onClick(() => {
                  this.onHaptic();
                  this.easyTierShowPassword = !this.easyTierShowPassword;
                })
              }
              .width('100%')
              .constraintSize({ minHeight: 50 })
              .padding({ left: 16, right: 10, top: 6, bottom: 6 })
              .alignItems(VerticalAlign.Center)

              if (this.easyTierFormError !== null) {
                Text(this.easyTierFormError)
                  .fontSize(12)
                  .fontColor(this.palette.redText)
                  .lineHeight(16)
                  .width('100%')
                  .padding({ left: 16, right: 16, bottom: 8 })
              }

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              Row({ space: 10 }) {
                Column({ space: 2 }) {
                  Text(this.env.isChinese ? '安全模式' : 'Secure mode')
                    .fontSize(14.5)
                    .fontWeight(FontWeight.Medium)
                    .fontColor(this.palette.label)
                  Text(this.env.isChinese ? '启用 Noise XX 握手，同房间各端须一致' : 'Noise XX handshake; must match across the room')
                    .fontSize(12)
                    .fontColor(this.palette.label2)
                }
                .alignItems(HorizontalAlign.Start)
                .layoutWeight(1)

                RcSwitch({
                  checked: this.easyTierSecure,
                  darkOverlay: false,
                  onCheckedChange: (v: boolean) => { this.easyTierSecure = v; },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .constraintSize({ minHeight: 50 })
              .padding({ left: 16, right: 16, top: 8, bottom: 8 })
              .alignItems(VerticalAlign.Center)

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              Row({ space: 10 }) {
                Column({ space: 2 }) {
                  Text(this.env.isChinese ? '允许 IPv6 直连' : 'Allow direct IPv6')
                    .fontSize(14.5)
                    .fontWeight(FontWeight.Medium)
                    .fontColor(this.palette.label)
                  Text(this.env.isChinese ? '关闭时仅走 IPv4，仅对本机生效' : 'Applies to this device only')
                    .fontSize(12)
                    .fontColor(this.palette.label2)
                }
                .alignItems(HorizontalAlign.Start)
                .layoutWeight(1)

                RcSwitch({
                  checked: this.store.easyTierIpv6,
                  darkOverlay: false,
                  onCheckedChange: (v: boolean) => { this.store.setEasyTierIpv6(v); },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .constraintSize({ minHeight: 50 })
              .padding({ left: 16, right: 16, top: 8, bottom: 8 })
              .alignItems(VerticalAlign.Center)

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              // Room code actions (Paste / Show QR)
              Row({ space: 8 }) {
                Text(this.env.isChinese ? '房间码' : 'Room code')
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .layoutWeight(1)

                LiquidRowPillButton({
                  text: this.env.isChinese ? '粘贴' : 'Paste',
                  onAction: () => { this.pasteEasyTierRoomCode(); },
                  onHaptic: () => this.onHaptic(),
                })
                LiquidRowPillButton({
                  text: this.env.isChinese ? '显示二维码' : 'Show QR',
                  onAction: () => {
                    try {
                      this.easyTierQr = easyTierRooms.encode(this.draftRoom());
                      this.easyTierFormError = null;
                    } catch (error) {
                      this.easyTierFormError = this.roomError((error as Error).message);
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .constraintSize({ minHeight: 48 })
              .padding({ left: 16, right: 16, top: 8, bottom: 8 })
              .alignItems(VerticalAlign.Center)

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              // Advanced Nodes row
              Row({ space: 8 }) {
                Text(!this.env.isChinese ? 'Advanced Nodes' : '高级节点')
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .layoutWeight(1)

                Text(
                  !this.env.isChinese
                    ? `${this.totalEasyTierPeerCount} selected`
                    : `已选 ${this.totalEasyTierPeerCount} 个`,
                )
                  .fontSize(13)
                  .fontColor(this.palette.label2)
                  .maxLines(1)

                SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                  .fontSize(16)
                  .fontColor([this.palette.label3])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              }
              .width('100%')
              .constraintSize({ minHeight: 48 })
              .padding({ left: 16, right: 16, top: 8, bottom: 8 })
              .alignItems(VerticalAlign.Center)
              .onClick(() => {
                this.onHaptic();
                this.easyTierAdvancedOpen = true;
              })

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              // Action bar: Scan QR left, Saved + Save right
              Row({ space: 8 }) {
                LiquidRowPillButton({
                  text: !this.env.isChinese ? 'Scan QR' : '扫码同步',
                  primary: false,
                  onAction: () => {
                    this.scanningRelay = false;
                    this.onQrScannerChange(true);
                  },
                  onHaptic: () => this.onHaptic(),
                })

                Blank()

                if (this.easyTierShowSaved) {
                  Text(!this.env.isChinese ? 'Saved' : '已保存')
                    .fontSize(12)
                    .fontWeight(600)
                    .fontColor(this.palette.greenText)
                    .transition(TransitionEffect.OPACITY.animation({ duration: 150, curve: Curve.EaseOut }))
                }

                LiquidRowPillButton({
                  text: this.easyTierSaving
                    ? (!this.env.isChinese ? 'Saving…' : '保存中…')
                    : (!this.env.isChinese ? 'Save & Apply' : '保存并应用'),
                  pillStyle: PillButtonStyle.Primary,
                  isEnabled: !this.easyTierSaving,
                  onAction: () => { this.applyRoomForm(true); },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .padding({ left: 16, right: 16, top: 10, bottom: 10 })
              .alignItems(VerticalAlign.Center)
            }
            .width('100%')
            .backgroundColor(this.palette.bgGroupedMuted)
          }
        }
        .width('100%')

        HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

        // ---- Auto-Unlock ----
        Column() {
          Row({ space: 10 }) {
            Column({ space: 2 }) {
              Text(!this.env.isChinese ? 'Auto-Unlock' : '自动解锁')
                .fontSize(15)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
              Text(this.autoUnlockSubtitle)
                .fontSize(12.5)
                .fontColor(this.store.unlockVaultMeta.size > 0 ? this.palette.greenText : this.palette.label2)
                .lineHeight(17)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
              .fontSize(16)
              .fontColor([this.palette.label2])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              .rotate({ angle: this.autoUnlockExpanded ? 270 : 90 })
              .animation({ duration: 200, curve: Curve.EaseInOut })
          }
          .width('100%')
          .constraintSize({ minHeight: 64 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            this.onHaptic();
            this.autoUnlockExpanded = !this.autoUnlockExpanded;
          })

          if (this.autoUnlockExpanded) {
            Column() {
              HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })
              AutoUnlockExpandedContent({
                devices: this.store.devices,
                vaultMeta: this.store.unlockVaultMeta,
                darkOverlay: false,
                onSelectDevice: (device: DeviceItem) => {
                  this.editingAutoUnlockDevice = device;
                },
                onSetAuto: (hostId: string, auto: boolean) => {
                  this.store.setUnlockAuto(hostId, auto);
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .backgroundColor(this.palette.bgGroupedMuted)
          }
        }
        .width('100%')
      }
    }
    .width('100%')
  }

  // ---- Section 6: About ----

  @Builder
  private buildUpdateChannelMenuItem(
    channel: UpdateChannel,
    title: string,
    desc: string,
  ): void {
    Row({ space: 10 }) {
      Column({ space: 2 }) {
        Text(title)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
        Text(desc)
          .fontSize(12)
          .fontColor(this.palette.label2)
          .lineHeight(16)
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)

      if (this.updateChannel === channel) {
        SymbolGlyph(RcSymbols.CHECK)
          .fontSize(16)
          .fontColor([this.palette.accent])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width('100%')
    .padding({ left: 12, right: 12, top: 10, bottom: 10 })
    .borderRadius(12)
    .alignItems(VerticalAlign.Center)
    .onClick(() => {
      this.onHaptic();
      this.updateMenuOpen = false;
      this.triggerUpdateCheck(channel);
    })
  }

  @Builder
  private buildUpdateChannelPopover(): void {
    Stack({ alignContent: Alignment.TopStart }) {
      Column() {
        this.buildUpdateChannelMenuItem(
          'prerelease',
          Texts.settingsUpdChannelPrerelease(this.env.isChinese),
          Texts.settingsUpdChannelPrereleaseDesc(this.env.isChinese),
        )
        Column() {
          HairlineDivider({ insetStart: 10, insetEnd: 10, darkOverlay: false })
        }
        .width('100%')
        .padding({ top: 2, bottom: 2 })
        this.buildUpdateChannelMenuItem(
          'stable',
          Texts.settingsUpdChannelStable(this.env.isChinese),
          Texts.settingsUpdChannelStableDesc(this.env.isChinese),
        )
      }
      .width(252)
      .padding(6)
    }
    .width(252)
    .borderRadius(18)
    .clip(true)
    .linearGradient({
      angle: 180,
      colors: this.env.isDark
        ? [
          ['#F5252730', 0.0],
          ['#F01B1C23', 1.0],
        ]
        : [
          ['#FCFFFFFF', 0.0],
          ['#F7F7F8FC', 1.0],
        ],
    })
    .drawModifier(
      this.updateMenuRimModifier.update(
        18,
        0.9,
        this.env.isDark ? DARK_GLASS_RIM_STOPS : LIGHT_GLASS_RIM_STOPS,
      ),
    )
  }

  @Computed
  get updateButtonText(): string {
    const zh: boolean = this.env.isChinese;
    if (this.updatePhase === 'checking') {
      return Texts.settingsUpdCheckingBtn(zh);
    }
    if (this.updatePhase === 'upToDate') {
      return Texts.settingsUpdRecheckBtn(zh);
    }
    if (this.updatePhase === 'available') {
      return Texts.settingsUpdNowBtn(zh);
    }
    if (this.updatePhase === 'failed') {
      return Texts.commonRetry(zh);
    }
    return Texts.settingsUpdCheckBtn(zh);
  }

  @Builder
  private buildAboutSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: Texts.settingsSecAbout(this.env.isChinese), darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Row({ space: 10 }) {
          Column({ space: 2 }) {
            Text('Remote Control')
              .fontSize(15)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
            Text(this.aboutSubtitle)
              .fontSize(12.5)
              .fontColor(this.updatePhase === 'failed' ? this.palette.redText : this.palette.label2)
              .lineHeight(17)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)

          Stack() {
            LiquidRowSplitPillButton({
              text: this.updateButtonText,
              pillStyle: this.updatePhase === 'available' ? PillButtonStyle.Primary : PillButtonStyle.Secondary,
              isEnabled: this.updatePhase !== 'checking',
              onAction: () => {
                if (this.updatePhase === 'available') {
                  this.openExternalUrl(
                    this.latestDownloadUrl.length > 0 ? this.latestDownloadUrl : RELEASES_FALLBACK_URL,
                  );
                } else {
                  this.triggerUpdateCheck();
                }
              },
              onMenuAction: () => {
                this.updateMenuOpen = !this.updateMenuOpen;
              },
              onHaptic: () => this.onHaptic(),
            })
          }
          .bindPopup(this.updateMenuOpen, {
            builder: this.buildUpdateChannelPopover,
            placement: Placement.TopRight,
            offset: { x: 0, y: -4 },
            enableArrow: false,
            popupColor: '#00000000',
            backgroundBlurStyle: BlurStyle.NONE,
            radius: 18,
            shadow: {
              radius: 20,
              color: this.env.isDark ? '#80000000' : '#2E19243E',
              offsetX: 0,
              offsetY: 8,
            },
            mask: false,
            autoCancel: true,
            onStateChange: (e) => {
              if (!e.isVisible) {
                this.updateMenuOpen = false;
              }
            },
          })
        }
        .width('100%')
        .constraintSize({ minHeight: 64 })
        .padding({ left: 16, right: 16, top: 10, bottom: 10 })
        .alignItems(VerticalAlign.Center)
        .onClick(() => {
          this.onHaptic();
          this.openReleaseNotesModal();
        })
      }
    }
    .width('100%')
  }

  // ---- Centered Device Name Edit Dialog (Android parity) ----

  @Builder
  private buildRenameDialog(): void {
    if (this.showRenameDialog) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.palette.sheetBackdrop)
          .onClick(() => {
            this.showRenameDialog = false;
          })

        Column({ space: 14 }) {
          Text(Texts.settingsDeviceNameLabel(this.env.isChinese))
            .fontSize(17)
            .fontWeight(600)
            .fontColor(this.palette.label)
            .letterSpacing(-0.2)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .width('100%')

          TextInput({
            text: this.nameDraft,
            placeholder: this.store.modelName.length > 0 ? this.store.modelName : 'HarmonyOS',
          })
            .fontSize(15)
            .fontColor(this.palette.label)
            .placeholderColor(this.palette.label3)
            .caretColor(this.palette.accent)
            .backgroundColor(this.palette.bgField)
            .borderRadius(14)
            .border(
              this.nameInputFocused
                ? { width: 1.25, color: this.palette.accent, radius: 14 }
                : { width: 0, color: '#00000000' },
            )
            .height(46)
            .padding({ left: 14, right: 14 })
            .maxLength(MAX_DEVICE_NAME_LEN)
            .enterKeyType(EnterKeyType.Done)
            .width('100%')
            .onFocus(() => {
              this.nameInputFocused = true;
            })
            .onBlur(() => {
              this.nameInputFocused = false;
            })
            .onChange((val: string) => {
              this.nameDraft = val.replace(/\n/g, '').slice(0, MAX_DEVICE_NAME_LEN);
            })
            .onSubmit(() => {
              this.saveDeviceName();
            })

          Row({ space: 10 }) {
            Column() {
              LiquidSheetButton({
                text: Texts.commonCancel(this.env.isChinese),
                primary: false,
                onAction: () => {
                  this.showRenameDialog = false;
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .layoutWeight(1)

            Column() {
              LiquidSheetButton({
                text: !this.env.isChinese ? 'Save' : '保存',
                primary: true,
                onAction: () => {
                  this.saveDeviceName();
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .layoutWeight(1)
          }
          .width('100%')
        }
        .width('92%')
        .constraintSize({ maxWidth: 420 })
        .padding(20)
        .margin({ bottom: this.bottomInset })
        .borderRadius(24)
        .backgroundColor(this.palette.isDark ? '#FF1A1C26' : '#FFFFFFFF')
        .border({ width: 1, color: this.palette.isDark ? this.palette.popBorder : this.palette.separator, radius: 24 })
        .onClick(() => {})
      }
      .width('100%')
      .height('100%')
    }
  }

  // ---- EasyTier Advanced Nodes Bottom Sheet ----

  @Builder
  private buildEasyTierAdvancedNodesSheet(): void {
    if (this.easyTierAdvancedOpen) {
      Stack({ alignContent: Alignment.Bottom }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.palette.sheetBackdrop)
          .onClick(() => {
            this.easyTierAdvancedOpen = false;
          })

        Column() {
          // Drag handle
          Column()
            .width(36)
            .height(4.5)
            .borderRadius(3)
            .backgroundColor(this.palette.label3)
            .opacity(0.55)
            .margin({ top: 10, bottom: 4 })

          Scroll() {
            Column({ space: 14 }) {
              // Header: title + Reset + Close
              Row({ space: 12 }) {
                Text(!this.env.isChinese ? 'Advanced Nodes' : '高级节点')
                  .fontSize(18)
                  .fontWeight(FontWeight.Bold)
                  .fontColor(this.palette.label)
                  .letterSpacing(-0.2)
                  .layoutWeight(1)

                Text(!this.env.isChinese ? 'Reset' : '恢复默认')
                  .fontSize(13)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.accent)
                  .onClick(() => {
                    this.onHaptic();
                    this.easyTierSelectedPublic = this.easyTierPresets.map((p: EasyTierPublicPeer): string => p.uri);
                    this.easyTierCustomPeers = '';
                    this.easyTierRelayPeer = '';
                    this.easyTierFormError = null;
                    this.easyTierCustomPeerError = null;
                  })

                Stack({ alignContent: Alignment.Center }) {
                  SymbolGlyph(RcSymbols.CLOSE)
                    .fontSize(14)
                    .fontColor([this.palette.label2])
                    .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                }
                .width(30)
                .height(30)
                .borderRadius(15)
                .backgroundColor(this.palette.bgField)
                .onClick(() => {
                  this.onHaptic();
                  this.easyTierAdvancedOpen = false;
                })
              }
              .width('100%')
              .alignItems(VerticalAlign.Center)

              // Public peers (multi-select chips)
              Column({ space: 8 }) {
                Text(!this.env.isChinese ? 'Public peers' : '公共节点（多选）')
                  .fontSize(12.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label2)
                  .width('100%')

                Flex({ wrap: FlexWrap.Wrap }) {
                  ForEach(this.easyTierPresets, (preset: EasyTierPublicPeer) => {
                    Stack({ alignContent: Alignment.Center }) {
                      Text(!this.env.isChinese ? preset.label_en : preset.label_zh)
                        .fontSize(12.5)
                        .fontWeight(
                          this.easyTierSelectedPublic.indexOf(preset.uri) >= 0
                            ? 600
                            : FontWeight.Medium,
                        )
                        .fontColor(
                          this.easyTierSelectedPublic.indexOf(preset.uri) >= 0
                            ? this.palette.accent
                            : this.palette.label2,
                        )
                        .maxLines(1)
                    }
                    .padding({ left: 12, right: 12, top: 7, bottom: 7 })
                    .margin({ right: 8, bottom: 8 })
                    .borderRadius(RcRadii.pill)
                    .backgroundColor(
                      this.easyTierSelectedPublic.indexOf(preset.uri) >= 0
                        ? this.palette.accentTint
                        : this.palette.bgField,
                    )
                    .border({
                      width: 0.75,
                      color: this.easyTierSelectedPublic.indexOf(preset.uri) >= 0
                        ? this.palette.accent
                        : this.palette.chipBorder,
                      radius: RcRadii.pill,
                    })
                    .onClick(() => {
                      this.onHaptic();
                      this.togglePublicPeer(preset.uri);
                    })
                  }, (preset: EasyTierPublicPeer) => preset.uri)
                }
                .width('100%')
              }
              .width('100%')
              .alignItems(HorizontalAlign.Start)

              // Custom peers multiline input
              Column({ space: 8 }) {
                Text(
                  !this.env.isChinese
                    ? 'Custom peers, one per line. Append #pubkey=<base64> to pin a key in secure mode.'
                    : '自定义节点，每行一个。安全模式可在地址末尾加 #pubkey=<base64> 绑定公钥。',
                )
                  .fontSize(12.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label2)
                  .width('100%')

                TextArea({
                  text: this.easyTierCustomPeers,
                  placeholder: 'tcp://node.example:11010\nwss://node.example:11011/ws',
                })
                  .fontSize(12.5)
                  .fontFamily('monospace')
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .caretColor(this.palette.accent)
                  .backgroundColor(this.palette.bgField)
                  .borderRadius(14)
                  .padding({ left: 12, right: 12, top: 10, bottom: 10 })
                  .constraintSize({ minHeight: 72 })
                  .width('100%')
                  .onChange((val: string) => {
                    this.easyTierCustomPeers = val;
                    this.easyTierFormError = null;
                    this.easyTierCustomPeerError = null;
                  })

                Text(this.env.isChinese ? '自建中转（可选）：仅在直连失败时使用。留空则仅直连。' : 'Optional self-hosted relay if direct connection fails. Leave blank for direct only.')
                  .fontSize(12.5)
                  .fontColor(this.palette.label2)
                  .width('100%')
                TextInput({ text: this.easyTierRelayPeer, placeholder: 'tcp://relay.example:11010' })
                  .fontSize(12.5)
                  .fontFamily('monospace')
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .backgroundColor(this.palette.bgField)
                  .onChange((value: string) => {
                    this.easyTierRelayPeer = value;
                    this.easyTierFormError = null;
                    this.easyTierCustomPeerError = null;
                  })

                if (this.easyTierCustomPeerError !== null) {
                  Text(this.easyTierCustomPeerError)
                    .fontSize(12)
                    .fontColor(this.palette.redText)
                    .lineHeight(16)
                    .width('100%')
                }
              }
              .width('100%')
              .alignItems(HorizontalAlign.Start)

              // Proxy footnote + GitHub link
              Row({ space: 12 }) {
                Text(
                  !this.env.isChinese
                    ? 'Bypass loopback traffic in your proxy. Restart app after reinstall.'
                    : '请让回环流量绕过代理。重装插件后需重启应用生效。',
                )
                  .fontSize(11.5)
                  .fontColor(this.palette.label3)
                  .lineHeight(16)
                  .layoutWeight(1)

                Text('GitHub ↗')
                  .fontSize(12.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.accent)
                  .onClick(() => {
                    this.onHaptic();
                    this.openEasyTierRepo();
                  })
              }
              .width('100%')
              .alignItems(VerticalAlign.Center)

              // Done button
              LiquidSheetButton({
                text: !this.env.isChinese ? 'Done' : '完成',
                primary: true,
                onAction: () => {
                  try {
                    easyTierRooms.parsePeers(this.collectEasyTierPeers());
                    easyTierRooms.parseRelayPeer(this.easyTierRelayPeer);
                    this.easyTierCustomPeerError = null;
                    this.easyTierAdvancedOpen = false;
                  } catch (error) {
                    this.easyTierCustomPeerError = this.roomError((error as Error).message);
                  }
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .padding({ left: 20, right: 20, top: 6, bottom: this.bottomInset + 20 })
          }
          .scrollBar(BarState.Off)
          .constraintSize({ maxHeight: Math.max(320, this.env.windowHeightVp * 0.78) })
        }
        .width('100%')
        .constraintSize({ maxWidth: 640 })
        .backgroundColor(this.palette.sheetBg)
        .backdropBlur(Math.max(0, Math.round(scaleGlassBlurRadius(26, this.env.glassBlur))))
        .borderRadius({ topLeft: 28, topRight: 28 })
        .border({ width: 0.75, color: this.palette.sheetBorder, radius: { topLeft: 28, topRight: 28 } })
        .clip(true)
        .onClick(() => {})
      }
      .width('100%')
      .height('100%')
    }
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      AmbientWallpaperBackground()

      Column() {
        this.buildTopBar()

        Scroll(this.scroller) {
          Column({ space: 18 }) {
            this.buildThisDeviceSection()
            this.buildAppearanceSection()
            this.buildRelaySection()
            this.buildNetworkSection()
            this.buildPluginsSection()
            this.buildAboutSection()
          }
          .width('100%')
          .constraintSize({ maxWidth: this.maxContentWidth })
          .padding({
            left: this.horizontalPad + this.env.safeLeft,
            right: this.horizontalPad + this.env.safeRight,
            top: 8,
            bottom: this.env.safeBottom + 42,
          })
          .alignItems(HorizontalAlign.Center)
        }
        .layoutWeight(1)
        .width('100%')
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
        .align(Alignment.Top)
        .onDidScroll(() => {
          const offset = this.scroller.currentOffset();
          const nextScrolled: boolean = offset !== undefined && offset.yOffset > 6;
          if (nextScrolled !== this.scrolled) {
            this.scrolled = nextScrolled;
          }
        })
      }
      .width('100%')
      .height('100%')

      this.buildRenameDialog()
      this.buildEasyTierAdvancedNodesSheet()
      if (this.easyTierQr.length > 0) {
        Column({ space: 16 }) {
          Text(this.env.isChinese ? '二维码含房间密码，仅向信任的人展示' : 'This QR includes the room password. Show it only to people you trust.')
            .fontSize(13)
            .fontColor(this.palette.label2)
            .textAlign(TextAlign.Center)
          QRCode(this.easyTierQr).width(232).height(232).backgroundColor(Color.White).padding(12).borderRadius(14)
          Row({ space: 12 }) {
            LiquidSheetButton({
              text: this.env.isChinese ? '复制分享码' : 'Copy code',
              primary: false,
              onAction: () => {
                if (copyPlainText(this.easyTierQr)) {
                  this.store.showToast(this.env.isChinese ? '已复制' : 'Copied');
                }
              },
              onHaptic: () => this.onHaptic(),
            })
            LiquidSheetButton({
              text: this.env.isChinese ? '关闭' : 'Close',
              primary: true,
              onAction: () => { this.easyTierQr = ''; },
              onHaptic: () => this.onHaptic(),
            })
          }
        }.width('100%').height('100%').padding(24).justifyContent(FlexAlign.Center)
        .backgroundColor(this.palette.sheetBg).hitTestBehavior(HitTestMode.Block)
      }

      if (this.editingAutoUnlockDevice !== null) {
        AutoUnlockCredentialSheet({
          device: this.editingAutoUnlockDevice,
          existingMeta: this.store.unlockVaultMeta.get(this.editingAutoUnlockDevice.id) ?? null,
          darkOverlay: false,
          backdrop: this.sheetBackdrop,
          onSave: (hostId: string, secret: string, isPin: boolean, auto: boolean): Promise<boolean> => {
            return this.store.saveUnlockCredential(hostId, secret, isPin, auto);
          },
          onClear: (hostId: string) => {
            this.store.removeUnlockCredential(hostId);
          },
          onDismiss: () => {
            this.editingAutoUnlockDevice = null;
          },
          onHaptic: () => this.onHaptic(),
        })
      }

      if (this.showQrScanner) {
        QrScannerScreen({
          open: true,
          onDecodedCode: async (code: string, parsed: EasyTierRoom | null) => {
            this.onQrScannerChange(false);
            if (this.scanningRelay) {
              if (parsed === null) { await this.submitRelay(code); }
              else { this.store.showToast(this.env.isChinese ? '请扫描中转码' : 'Scan a relay code.'); }
              return;
            }
            if (parsed !== null) {
              await this.importEasyTierRoom(parsed);
            } else {
              this.easyTierFormError = !this.env.isChinese
                ? 'Invalid EasyTier QR code.'
                : '无效的 EasyTier 二维码';
            }
          },
          useInlinePaste: true,
          onClose: () => {
            this.onQrScannerChange(false);
          },
          onHaptic: () => this.onHaptic(),
        })
      }

      ReleaseNotesOverlay({
        payload: this.localReleaseNotes,
        darkOverlay: false,
        onDismiss: () => {
          this.localReleaseNotes = null;
        },
        onHaptic: () => this.onHaptic(),
      })
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.bg)
    .onAreaChange((_old: Area, area: Area) => {
      const h: number = typeof area.height === 'number' ? area.height : 0;
      if (h > 0) {
        this.rootHeightVp = h;
      }
    })
  }
}
