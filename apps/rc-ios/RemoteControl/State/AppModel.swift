import Combine
import Network
import SwiftUI
import UIKit

/// Devices list, the hub (desktop preview and window cards) and the fullscreen desktop, as on
/// Android (AppLayer in Models.kt).
enum AppLayer: String { case devices, hub, fullscreen }

enum TouchMode { case trackpad, direct, native }

enum SessionPhase: String { case idle, connecting, waitingConsent = "waiting_consent", connected, paused, disconnected, error }

struct LiveStats: Equatable {
    var fps = 0
    var kbps = 0
    var rttMs = 0
    var pathKind = ""

    var pathLabel: String { pathLabel(isEnglish: false) }

    func pathLabel(isEnglish: Bool) -> String {
        switch pathKind {
        case "direct": return isEnglish ? "Direct" : "直连"
        case "relay": return isEnglish ? "Relay" : "中转"
        case "public": return isEnglish ? "Waiting for direct" : "等待直连"
        case "": return ""
        default: return pathKind
        }
    }
}

final class SessionTelemetry: ObservableObject {
    @Published var stats = LiveStats()
    @Published var vpnActive = false
    @Published var vpnDefaultRoute: Bool?

    /// Active VPN while the session is stuck waiting for direct or on high-latency relay.
    var isVpnDegraded: Bool {
        VpnRouteClassifier.shouldWarnInSession(vpnActive: vpnActive, defaultRoute: vpnDefaultRoute, path: stats.pathKind, rttMs: stats.rttMs)
    }
}

struct Feedback: Equatable {
    var ok: Bool
    var message: String
}

/// App state, the iOS counterpart of Android's RcViewModel. Used on the main queue only;
/// engine calls that may block go to a background queue.
final class AppModel: ObservableObject {
    @Published var layer: AppLayer = .devices {
        didSet {
            guard layer != oldValue else { return }
            if oldValue == .fullscreen {
                if fullscreenOrientation != .auto { unlockOrientation() }
            }
            if layer == .fullscreen && fullscreenOrientation != .auto {
                applyFullscreenOrientation()
            }
        }
    }
    @Published var localDeviceId = ""
    @Published var publicRelays = true
    @Published var relayProbeRunning = false
    @Published var ownRelayCount = 0
    @Published var ownRelays: [OwnRelay] = []
    @Published var devices: [DeviceItem] = []
    @Published var activeDevice: DeviceItem?
    @Published private var sessionDrafts: [String: String] = [:]
    @Published var phase: SessionPhase = .idle
    @Published var sessionMessage = ""
    @Published var streamSize = CGSize(width: 1920, height: 1080)
    @Published private(set) var softwareEncoder = false
    let telemetry = SessionTelemetry()
    @Published var monitors: [MonitorInfo] = []
    @Published private(set) var currentMonitor = -1
    private var streamWindowList: [RunningWindowItem] = []
    @Published private(set) var hubWindows: [RunningWindowItem] = []
    @Published var appIcons: [String: UIImage] = [:]
    @Published var dockIcons: [String: UIImage] = [:]
    @Published var windowThumbs: [UInt64: UIImage] = [:]
    @Published var activeWindow: RunningWindowItem?
    @Published private(set) var vdriverStatus: VirtualDisplayDriverStatus = .notInstalled
    @Published private(set) var vdriverError = ""
    @Published private(set) var vdisplayError: String?
    @Published private(set) var vdisplayPreferences = VirtualDisplayPreferences()
    @Published private(set) var createVirtualDisplayOpen = false
    @Published private(set) var creatingDisplayForNoDisplay = false
    @Published private(set) var sessionMonitorDpi: [String: Int] = [:]
    @Published private(set) var privacyNotice = ""
    @Published private(set) var privacyScreen = false
    @Published private(set) var privacyAllowed = false
    @Published private(set) var privacyPhysical = false
    @Published private(set) var pendingPrivacy: Bool?
    @Published private(set) var canRetryPrivacyWithOverlay = false
    private var privacyReported = false
    @Published private(set) var remoteLocked = false
    @Published private(set) var remoteCanUnlock = false
    @Published private(set) var remoteRelativeMouse = false
    @Published private(set) var unlockCredentials: [String: UnlockCredentialMeta] = [:] {
        didSet { refreshCredentialRow() }
    }
    @Published private(set) var hasActiveUnlockCredential = false
    /// The host is a Mac (`Streaming::host_mac`, sent with every stream info): the session shows
    /// the Mac keys, shortcuts and display controls instead of the Windows ones. Remembered per
    /// computer, so a reconnect does not flash the Windows controls first.
    @Published private(set) var hostMac = false
    /// The host is Linux (`Streaming::host_linux`, sent with every stream info): e.g. physical screen off is unavailable.
    @Published private(set) var hostLinux = false
    @Published var hintCode = 0
    @Published var hintMessage = ""
    @Published var toast: String?
    @Published var pasteFeedback: Feedback?
    @Published var pasteBusy = false
    @Published var hasFirstFrame = false
    @Published private(set) var touchMode: TouchMode = .trackpad
    @Published private(set) var touchCapable = false
    @Published private(set) var nativeMultiTouch = false
    @Published private(set) var scrollSpeedPct = 100
    @Published private(set) var trackpadSensitivityPct = 100
    @Published private(set) var gamepadDriver = GamepadDriver.unknown
    @Published private(set) var gamepadDriverError = ""
    @Published private(set) var physicalGamepadCount = 0
    @Published var gamepadEnabled = true
    @Published var gamepadRumbleEnabled = true
    @Published private(set) var directEditor: ImeEditor?
    var directIme: Bool { directEditor != nil }
    private var driverInstallTimeout: DispatchWorkItem?
    var onGamepadRumble: (UInt64, Int, UInt8, UInt8) -> Void = { _, _, _, _ in }
    @Published var cursor: CursorGlyph?
    @Published var cursorVisible = true
    @Published var cursorMetaKind = 0
    let hostCursor = HostCursorState()
    @Published var initError: String?
    @Published var customName = ""
    @Published var relayOnly = false
    @Published var relayTcp = false
    /// Built-in EasyTier mesh room configuration (no external plugin install required on iOS).
    @Published private(set) var easyTierEnabled = false
    @Published private(set) var easyTierRoomUnavailable = false
    let easyTierPublicPeers: [EasyTierPublicPeer]
    @Published private(set) var easyTierIPv6 = true
    @Published private(set) var easyTierRoom = EasyTierRoom(name: "", secret: "", peers: [])
    /// Controller-wide audio opt-in, separate from the per-computer stream volume and mute.
    @Published private(set) var audioEnabled = false
    @Published private(set) var audio = SessionAudioState()
    /// Bidirectional clipboard sync with the connected computer.
    @Published private(set) var clipboardSyncEnabled = false
    /// Automatically push newly copied iOS clipboard content when returning to foreground.
    @Published private(set) var clipboardAutoPush = true
    @Published private(set) var lastClipboardStatus: ClipboardSyncStatus?
    @Published var showStatsHud = false
    @Published var appLanguage: AppLanguage = .system
    @Published var quality = QualityPrefs()
    @Published var feedbackPrefs = FeedbackPrefs()
    @Published var networkCheck: NetworkCheckPhase = .idle
    @Published var updatePhase: AppUpdatePhase = .idle
    @Published var updateChannel: UpdateChannel = .prerelease
    /// One-shot post-update changelog card shown on the devices screen after an upgrade.
    @Published var postUpdateReleaseNotes: ReleaseNotesPayload?
    private var checkedLaunchReleaseNotes = false
    /// The user denied Local Network access: LAN discovery and same-network direct paths fail.
    @Published var localNetworkDenied = false
    @Published private(set) var hasLanTargets = false
    private var lanProbeGeneration = 0
    /// Interface orientations the app allows right now (the ⟳ button locks one).
    @Published private(set) var fullscreenOrientation = FullscreenOrientation.auto
    @Published private(set) var orientationLock: UIInterfaceOrientationMask = .all

    let modelName: String
    let bridge = RcBridge.shared
    let gamepads: GamepadController
    private let audioPlayer = AudioPlayer()
    private var playingAudio = false
    private let pictureInPicture = PictureInPictureCoordinator()
    @Published private(set) var pictureInPicturePhase: PictureInPicturePhase = .idle
    private var pictureInPictureBackgroundPolicy = PictureInPictureBackgroundPolicy()
    @Published private(set) var controlPage: String?
    @Published private(set) var privacyMode: String?
    private var localAudioVolume = LocalAudioVolume()
    private let clipboardBridge = ClipboardBridge()
    private var clipboardSync = ClipboardSyncEngine()
    private let unlockVault = UnlockVault()
    private var unlockPolicy = AutoUnlockPolicy()
    private var autoImeSeq: UInt32 = 0
    private var autoImeActiveField: UInt32 = 0
    private var lockOnDisconnectSynced = false
    @Published private var monitorSwitch = MonitorSwitchGate()
    private var monitorSwitchTimeout: DispatchWorkItem?
    private var previewNeedsFreshCapture = false
    private var hasReportedMonitors = false
    private(set) var sessionGeneration: UInt64 = 0
    func matchesSessionToken(_ token: UInt64) -> Bool { token != 0 && token == sessionGeneration && sessionIsAlive && inSession }

    func draftBinding(for id: String) -> Binding<String> {
        Binding(get: { self.activeDevice?.id == id ? self.sessionDrafts[id] ?? "" : "" }, set: { text in
            if self.activeDevice?.id == id { self.sessionDrafts[id] = text }
        })
    }

    private var preferredTouchMode: TouchMode = .trackpad
    private var controllerSpec = VirtualDisplaySpec()
    private var hasVdisplayPreferences = false
    private var autoDisplayPromptHandled = false
    @Published private var hubSheetPresented = false
    @Published private(set) var unlockOverlayPresented = false
    var sessionSheetPresented: Bool { hubSheetPresented || controlPage != nil }
    private var cursorGlyphs: [Int: CursorGlyph] = [:]
    /// Cursor ids, least recently used first. The host keeps 256 shapes by recent use and
    /// only sends an id for a shape it sent before, so the client must keep at least as many.
    private var cursorOrder: [Int] = []
    private static let cursorCacheSize = 256
    private var currentCursorId = 0
    private enum InitState { case idle, starting, ready, failed }
    private var initState: InitState = .idle
    private var toastWork: DispatchWorkItem?
    private var privacyTimeoutWork: DispatchWorkItem?
    let io = DispatchQueue(label: "rc.io", qos: .userInitiated)
    /// The network check blocks for seconds; it must never hold up input on `io`.
    private let checkQueue = DispatchQueue(label: "rc.netcheck", qos: .userInitiated)
    /// Pasting a code blocks for up to tens of seconds (claims, relay registration): never on `io`.
    private let pasteQueue = DispatchQueue(label: "rc.paste", qos: .userInitiated)
    /// Bumped by every paste and every new Add sheet: a late result from an older one is dropped.
    private var pasteSeq = 0
    private let defaults = UserDefaults.standard
    private let easyTierPreferences = EasyTierRoomPreferences(
        defaults: .standard, readItem: EasyTierRoomStore.read,
        writeItem: EasyTierRoomStore.write, removeItem: EasyTierRoomStore.remove
    )
    @Published private(set) var shortcutCatalog = ShortcutCatalog.load()
    private var hasDeviceSnapshot = false
    private var shortcutForeground = false
    private var queuedShortcut: ShortcutLaunchRequest?
    private var activeShortcut: ShortcutLaunchRequest?
    private var shortcutTimeout: DispatchWorkItem?
    private var shortcutSnapshotTimeout: DispatchWorkItem?
    private var shortcutHasWindows = false
    private var shortcutLiveDisplayID: String?
    private var shortcutSelectedDisplay = false
    private var shortcutRaisedWindow = false
    private var forgettingHosts: Set<String> = []
    private let networkMonitor: NetworkMonitor
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid
    private var backgroundSince: Date? { pictureInPictureBackgroundPolicy.enteredAt }

    static let maxNameLength = 32
    static let noDisplayHintCode = 1
    static let uacHintCode = 2
    static let lockedHintCode = CaptureHint.locked
    static let rdpHintCode = 4
    static let elevatedHintCode = CaptureHint.elevated
    static let maxVirtualDisplays = 4
    var hasBlockingHint: Bool {
        CaptureHint.isBlocking(hintCode, hasFirstFrame: hasFirstFrame)
    }
    /// The engine ends a session after this long in the background (BACKGROUND_LIMIT in engine.rs).
    static let backgroundLimit: TimeInterval = 180

    @MainActor
    init() {
        easyTierPublicPeers = (try? RcBridge.shared.rooms.publicPeers()) ?? []
        networkMonitor = NetworkMonitor()
        gamepads = GamepadController()
        modelName = DeviceModelName.resolveDefaultName(
            systemDeviceName: UIDevice.current.name,
            hardwareIdentifier: NetEnvCollector.hardwareModel(),
            simulatorModelIdentifier: ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"],
            fallbackModel: UIDevice.current.model,
            maxLength: Self.maxNameLength
        )
        customName = defaults.string(forKey: "device_name") ?? ""
        audioEnabled = defaults.bool(forKey: "audio_enabled")
        clipboardAutoPush = (defaults.object(forKey: "clipboard_auto_push") as? Bool) ?? true
        clipboardSync = ClipboardSyncEngine(
            enabled: clipboardSyncEnabled,
            autoPushOnForeground: clipboardAutoPush
        )
        clipboardSync.syncBaseline(changeCount: clipboardBridge.changeCount)
        appLanguage = AppLanguage.from(defaults.string(forKey: AppLanguage.defaultsKey))
        gamepads.$names.combineLatest($layer)
            .map { names, layer in layer == .fullscreen ? names.count : 0 }
            .removeDuplicates().assign(to: &$physicalGamepadCount)
        if let data = defaults.data(forKey: Self.feedbackPrefsKey),
           let decoded = try? JSONDecoder().decode(FeedbackPrefs.self, from: data) {
            feedbackPrefs = decoded
        }
        unlockCredentials = unlockVault.listMeta()
        loadEasyTierRoom()
        bridge.model = self
        audioPlayer.onMediaServicesReset = { [weak self] in
            guard let self else { return }
            self.pictureInPicture.cancel()
            guard self.playingAudio else { return }
            self.setAudioEnabled(false)
            self.showToast("系统音频服务已重置，可在声音选项中重新开启播放")
        }
        bridge.setAudioPCMHandler { [weak self] token, rate, channels, samples in
            self?.audioPlayer.enqueue(sampleRate: rate, channels: channels, samples: samples, sessionToken: token)
        }
        pictureInPicture.onPhaseChange = { [weak self] phase in
            guard let self else { return }
            self.pictureInPicturePhase = phase
            if phase == .idle { self.audioPlayer.endPictureInPicture() }
            if self.pictureInPictureBackgroundPolicy.reconcile(at: Date(), phase: phase) {
                self.pauseForBackground()
            }
        }
        pictureInPicture.onFailure = { [weak self] message in
            self?.showToast(message ?? "画中画启动失败，请稍后重试。")
        }
        pictureInPicture.canRestore = { [weak self] in
            guard let self else { return false }
            return self.inSession && self.phase == .connected && self.hasFirstFrame && !self.hasBlockingHint
        }
        bridge.video.onFirstFrame = { [weak self] in
            guard let self, self.sessionIsAlive, !self.hasNoDisplay,
                  !(self.hasReportedMonitors && self.monitors.isEmpty) else { return }
            if self.monitorSwitch.isPending {
                guard self.monitorSwitch.awaitsFreshPicture,
                      !self.hasBlockingHint || self.hintCode == Self.lockedHintCode,
                      self.backgroundSince == nil else { return }
                guard self.bridge.confirmInitialDisplay(sessionToken: self.sessionGeneration) else {
                    self.failMonitorSwitch("The selected display could no longer be confirmed.")
                    return
                }
                self.resetMonitorSwitch()
            }
            self.hasFirstFrame = true
            self.rememberWorkspace()
            self.advanceShortcut()
        }
        bridge.video.onSizeChange = { [weak self] size in
            guard let self, !self.monitorSwitch.isPending || self.monitorSwitch.awaitsFreshPicture else { return }
            self.streamSize = size
        }
        bridge.video.onRendererReplaced = { [weak self] layer in
            guard let self else { return }
            if self.sessionIsAlive { self.hasFirstFrame = false }
            self.pictureInPicture.rendererWasReplaced(layer)
        }
        bridge.video.onDecodeError = { [weak self] message in self?.showToast(message) }
        bridge.video.onHevcFallbackNeeded = { [weak self] token in
            guard let self, self.matchesSessionToken(token) else { return }
            self.io.async { _ = self.bridge.fallbackToH264(sessionToken: token) }
        }
        networkMonitor.onChange = { [weak self] in self?.networkChanged() }
        networkMonitor.onVpnRoute = { [weak self] active, route in
            guard let telemetry = self?.telemetry else { return }
            if telemetry.vpnActive != active { telemetry.vpnActive = active }
            if telemetry.vpnDefaultRoute != route { telemetry.vpnDefaultRoute = route }
        }
        clipboardBridge.onPasteboardChanged = { [weak self] in self?.autoPushLocalClipboardIfNeeded() }
    }

    var deviceName: String { customName.isEmpty ? modelName : customName }

    var isEnglish: Bool { appLanguage.resolvedIsEnglish() }

    // MARK: - System entry points (main queue, like the engine callbacks)

    func setShortcutForeground(_ active: Bool) {
        shortcutForeground = active
        if active {
            RemoteControlSpotlight.retryIfNeeded()
            advanceShortcut()
        } else if activeShortcut != nil {
            cancelShortcut()
        }
    }

    func enqueueShortcutLaunch(_ request: ShortcutLaunchRequest) {
        cancelShortcut()
        queuedShortcut = request
        let timeout = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.cancelShortcut(self.tr("未等到电脑的最新状态，请在 App 中手动选择。", "Timed out waiting for the computer. Select it in the app."))
        }
        shortcutTimeout = timeout
        DispatchQueue.main.asyncAfter(deadline: .now() + 60, execute: timeout)
        advanceShortcut()
    }

    private func cancelShortcut(_ message: String? = nil) {
        queuedShortcut = nil
        activeShortcut = nil
        shortcutSelectedDisplay = false
        shortcutRaisedWindow = false
        shortcutTimeout?.cancel()
        shortcutTimeout = nil
        shortcutSnapshotTimeout?.cancel()
        shortcutSnapshotTimeout = nil
        if let message { showToast(message) }
    }

    private func reconcileShortcutCatalog() {
        let remembered = Set(devices.filter(\.remembered).map(\.id))
        forgettingHosts.formIntersection(remembered)
        var next = shortcutCatalog
        next.reconcile(devices.filter { !forgettingHosts.contains($0.id) })
        let changed = next != shortcutCatalog
        if changed { shortcutCatalog = next; next.save() }
        if changed || !hasDeviceSnapshot {
            RemoteControlSpotlight.update(next.computers)
            RemoteControlShortcuts.updateAppShortcutParameters()
        }
        hasDeviceSnapshot = true
        advanceShortcut()
    }

    func setShortcutDefault(_ id: String?) {
        guard let i = shortcutCatalog.computers.firstIndex(where: { $0.host == activeDevice?.id }),
              id == nil || ShortcutWorkspace.monitor(id ?? "", in: monitors) != nil else { return }
        shortcutCatalog.computers[i].defaultDisplay = id
        shortcutCatalog.save()
    }

    private var shortcutHasPicture: Bool {
        shortcutForeground && UIApplication.shared.applicationState == .active && backgroundSince == nil && phase == .connected && hasFirstFrame
            && hasReportedMonitors && !hasBlockingHint && !monitorSwitch.isPending && !previewNeedsFreshCapture
    }

    private func rememberWorkspace() {
        guard activeShortcut == nil, queuedShortcut == nil, shortcutHasPicture,
              let i = shortcutCatalog.computers.firstIndex(where: { $0.host == activeDevice?.id }),
              let liveID = shortcutLiveDisplayID, let m = ShortcutWorkspace.monitor(liveID, in: monitors),
              m.index == currentMonitor else { return }
        let link = shortcutCatalog.computers[i].link
        let fingerprint: String?
        if let w = activeWindow {
            guard shortcutHasWindows, w.monitor == m.index, let fresh = streamWindowList.first(where: { $0 == w }),
                  let key = ShortcutWorkspace.fingerprint(fresh, link: link) else { return }
            fingerprint = key
        } else { fingerprint = nil }
        let workspace = ShortcutWorkspace(display: m.displayID, fullscreen: layer == .fullscreen, windowFingerprint: fingerprint)
        guard shortcutCatalog.recent != link || shortcutCatalog.computers[i].workspace != workspace else { return }
        shortcutCatalog.remember(workspace, for: link)
        shortcutCatalog.save()
    }

    private func requestShortcutWindowSnapshot() {
        guard shortcutSnapshotTimeout == nil else { return }
        let token = sessionGeneration
        io.async { self.bridge.setWatchWindows(WindowWatchMode.full.rawValue) }
        // Older hosts may not resend an unchanged list. Never focus a cached handle.
        let timeout = DispatchWorkItem { [weak self] in
            guard let self, self.matchesSessionToken(token), self.activeShortcut != nil, !self.shortcutHasWindows else { return }
            self.cancelShortcut(self.tr("未收到最新窗口列表，已保留预览。请手动选择窗口。",
                                        "No fresh window list. Select a window in the preview."))
        }
        shortcutSnapshotTimeout = timeout
        DispatchQueue.main.asyncAfter(deadline: .now() + 4, execute: timeout)
    }

    private func advanceShortcut() {
        guard let request = activeShortcut ?? queuedShortcut, shortcutForeground, UIApplication.shared.applicationState == .active,
              backgroundSince == nil else { return }
        if initState == .failed { cancelShortcut(tr("连接服务未就绪，请重新打开 App。", "Connection service unavailable. Reopen the app.")); return }
        guard initState == .ready, hasDeviceSnapshot else { return }
        guard let record = shortcutCatalog.computers.first(where: { $0.link == request.link }),
              let device = devices.first(where: { $0.id == record.host && $0.remembered }) else {
            cancelShortcut(tr("这台电脑已不在记住列表中，请重新选择。", "This computer is no longer remembered. Select another one.")); return
        }
        if let queued = queuedShortcut {
            guard !inSession || activeDevice?.id == device.id else {
                cancelShortcut(tr("另一台电脑的会话仍在打开。请先手动断开，再使用快捷指令。", "Disconnect the other computer before running this shortcut.")); return
            }
            guard !inSession || (layer == .hub && !monitorSwitch.isPending && !sessionSheetPresented && !createVirtualDisplayOpen) else {
                cancelShortcut(tr("当前会话保持不变。请先返回电脑预览，再打开快捷指令。", "Return to the computer preview before running a shortcut.")); return
            }
            activeShortcut = queued
            queuedShortcut = nil
            if !sessionIsAlive {
                guard DeviceStatus(device: device).tapAction == .connect else { cancelShortcut(tr("电脑当前不可连接，请在列表中检查状态。", "Computer unavailable. Check its status in the list.")); return }
                connect(device, initialDisplay: nil)
                return
            }
        }
        guard activeDevice?.id == device.id, layer == .hub else { cancelShortcut(); return }
        guard !hasBlockingHint, !previewNeedsFreshCapture, !sessionSheetPresented, !createVirtualDisplayOpen else { cancelShortcut(tr("当前画面不可恢复，请手动选择。", "Cannot restore this view. Select it manually.")); return }
        guard shortcutHasPicture else { return }
        let saved = request.restore ? record.workspace : nil
        if request.restore && saved == nil { cancelShortcut(tr("还没有可恢复的工作区，已打开电脑预览。", "No saved workspace. Showing the computer preview.")); return }
        guard let liveID = shortcutLiveDisplayID else {
            cancelShortcut(tr("未能确认当前显示器，已保留电脑预览。", "Could not confirm the current display. Staying in preview."))
            return
        }
        let id = saved?.display ?? record.defaultDisplay ?? monitors.first(where: { $0.primary })?.displayID ?? ""
        guard let target = ShortcutWorkspace.monitor(id, in: monitors) else { cancelShortcut(tr("原显示器不可用，已保留当前预览。", "Display unavailable. Staying in preview.")); return }
        if target.displayID != liveID {
            if !privacyReported && pendingPrivacy == nil && !privacyScreen { return }
            guard !shortcutSelectedDisplay else { cancelShortcut(tr("显示器已改变，请手动选择。", "Display changed. Select it manually.")); return }
            shortcutSelectedDisplay = true
            reconnectForDisplay(target)
            return
        }
        if let saved, saved.windowFingerprint != nil {
            guard shortcutHasWindows else {
                requestShortcutWindowSnapshot()
                return
            }
            guard let w = saved.match(in: streamWindowList, link: record.link, monitor: currentMonitor) else {
                cancelShortcut(tr("未找到唯一匹配的窗口，已保留电脑预览。", "No unique window match. Staying in preview.")); return
            }
            if activeWindow?.hwnd != w.hwnd {
                guard !shortcutRaisedWindow else { cancelShortcut(tr("窗口已改变，请手动选择。", "Window changed. Select it manually.")); return }
                shortcutRaisedWindow = true
                focusWindow(w, fromShortcut: true)
                return
            }
            cancelShortcut()
            if saved.fullscreen { focusWindow(w) } else { rememberWorkspace() }
        } else {
            cancelShortcut()
            if saved?.fullscreen != false {
                enterFullscreen()
            } else if activeWindow != nil {
                selectMonitor(target.index)
            } else {
                rememberWorkspace()
            }
        }
    }

    func tr(_ zh: String, _ en: String) -> String {
        appLanguage.choose(zh, en)
    }

    func setAppLanguage(_ next: AppLanguage) {
        guard next != appLanguage else { return }
        appLanguage = next
        defaults.set(next.rawValue, forKey: AppLanguage.defaultsKey)
        let lang = isEnglish ? "en" : "zh"
        io.async { self.bridge.setLanguage(lang) }
    }

    var incomingRememberRequest: DeviceItem? {
        guard inSession else { return nil }
        if let activeId = activeDevice?.id,
           let match = devices.first(where: { $0.id == activeId && $0.ask == "in" }) {
            return match
        }
        return devices.first(where: { $0.ask == "in" })
    }

    /// True while a session exists (dialing, waiting, live or paused).
    var inSession: Bool { layer != .devices }

    var isPictureInPictureSupported: Bool { pictureInPicture.isSupported }
    var canStartPictureInPicture: Bool {
        isPictureInPictureSupported && hasLivePicture && UIApplication.shared.applicationState == .active
    }

    func togglePictureInPicture() {
        if pictureInPicturePhase != .idle {
            pictureInPicture.stop()
            return
        }
        guard canStartPictureInPicture, bridge.video.currentHost?.window != nil else { return }
        pictureInPicture.start(with: bridge.video.displayLayer, prepareAudio: audioPlayer.preparePictureInPicture)
    }

    /// The default touch mode for new sessions (Settings).
    var defaultTouchMode: TouchMode { preferredTouchMode }
    var canCancelDisplaySwitch: Bool { monitorSwitch.isPending && monitorSwitch.step != .waitingForFocus }
    var virtualDisplayCount: Int { monitors.filter(\.isVirtual).count }
    /// A Mac host uses macOS virtual displays when available (never Windows driver installation).
    var canOpenVirtualDisplay: Bool {
        (!hostMac || vdriverStatus == .installed) && !monitorSwitch.isPending && (phase == .connected || hasNoDisplay) && virtualDisplayCount < Self.maxVirtualDisplays
    }
    var canTogglePrivacy: Bool {
        guard !monitorSwitch.isPending, phase == .connected || hasNoDisplay else { return false }
        // A driver can enable physical screen-off but never grants control permission.
        return privacyScreen || privacyAllowed
    }
    /// The computer in short English text: Mac for a Mac host, else PC.
    var hostShortName: String { hostMac ? "Mac" : "PC" }
    // A headless host can send the hint after consent but before it can send stream metadata.
    var hasNoDisplay: Bool {
        sessionIsAlive && phase != .paused && hintCode == Self.noDisplayHintCode
    }

    // MARK: - Lifecycle

    @MainActor
    func start() {
        if !checkedLaunchReleaseNotes {
            checkedLaunchReleaseNotes = true
            postUpdateReleaseNotes = ReleaseNotesStore.pendingOnLaunch(
                defaults: defaults,
                currentVersion: Self.appVersion,
                isEnglish: isEnglish
            )
        }
        switch initState {
        case .ready:
            refreshLan()
            return
        case .starting:
            return
        case .idle, .failed:
            initState = .starting
        }
        networkMonitor.start()
        let dir = Self.filesDir()
        let name = deviceName
        let lang = isEnglish ? "en" : "zh"
        let platform = UIDevice.current.userInterfaceIdiom == .pad ? "ipados" : "ios"
        let selfForm = UIDevice.current.userInterfaceIdiom == .pad ? 4 : 3
        let hevcSupported = VideoPipeline.supportsHevcDecoding()
        let audioOptIn = audioEnabled
        let etRoom = activeEasyTierJSON
        let lan = refreshLanSnapshot()
        io.async {
            var error = self.bridge.start(
                filesDir: dir,
                deviceName: name,
                platform: platform,
                lang: lang,
                audioAllowed: audioOptIn
            )
            if error == nil {
                let state = self.bridge.dispatchResponse(["op": "get_mobile_prefs"])
                if state?["migrated"] as? Bool != true {
                    let migrated = self.bridge.dispatchResponse(LegacyMobilePrefs.request(self.defaults))
                    if migrated?["ok"] as? Bool != true { error = migrated?["error"] as? String ?? "Could not migrate device preferences." }
                }
            }
            if error == nil {
                self.bridge.setHevcSupported(hevcSupported)
                self.bridge.setSelfForm(selfForm)
                self.bridge.setLocalSubnets(lan.subnets)
                self.bridge.setLanTargets(lan.csv)
                self.bridge.triggerScan()
                self.bridge.setAudioEnabled(audioOptIn)
                if !etRoom.isEmpty {
                    self.bridge.setEasyTier(etRoom)
                }
            }
            DispatchQueue.main.async {
                self.initState = error == nil ? .ready : .failed
                self.initError = error
                if error == nil { self.refreshPrefs() }
                self.advanceShortcut()
            }
        }
    }

    /// Probes Local Network access on a LAN address (nothing to probe off Wi-Fi / Ethernet).
    @MainActor
    private func refreshLanSnapshot() -> LanTargets.Snapshot {
        let snapshot = LanTargets.read()
        let available = !snapshot.csv.isEmpty
        if hasLanTargets != available { hasLanTargets = available }
        lanProbeGeneration += 1
        let generation = lanProbeGeneration
        guard let host = snapshot.probeHost else {
            localNetworkDenied = false
            return snapshot
        }
        LocalNetworkProbe.probe(host: host) { [weak self] outcome in
            guard let self, self.lanProbeGeneration == generation else { return }
            switch outcome {
            case .denied: self.localNetworkDenied = true
            case .allowed: self.localNetworkDenied = false
            case .unknown: break
            }
        }
        return snapshot
    }

    func openAppSettings() {
        guard let url = URL(string: UIApplication.openSettingsURLString) else { return }
        UIApplication.shared.open(url)
    }

    @MainActor
    func refreshLan() {
        guard initState == .ready else {
            start()
            return
        }
        let lan = refreshLanSnapshot()
        io.async {
            self.bridge.setLocalSubnets(lan.subnets)
            self.bridge.setLanTargets(lan.csv)
            self.bridge.listDevices()
        }
    }

    @MainActor
    private func networkChanged() {
        // Empty too: the old Wi-Fi's addresses are no use on cellular.
        let lan = refreshLanSnapshot()
        io.async {
            self.bridge.setLocalSubnets(lan.subnets)
            self.bridge.setLanTargets(lan.csv)
            self.bridge.networkChanged()
        }
    }

    /// Even an active PiP stream is view-only when the app is in the background.
    func didEnterBackground() {
        shortcutForeground = false
        shortcutHasWindows = false
        cancelShortcut()
        retireDirectIme()
        if inSession { bridge.releaseAll() }
        onReleasedAll()
        finishVolumeEdits()
        if pictureInPicturePhase == .starting { pictureInPicture.cancel() }
        if pictureInPictureBackgroundPolicy.background(at: Date(), phase: pictureInPicturePhase) {
            pauseForBackground()
        }
    }

    private func pauseForBackground() {
        io.async { self.bridge.onBackground() }
        guard inSession else { return }
        if monitorSwitch.keepsLivePreview {
            recoverPreviewAfterFocusFailure("Window selection interrupted. Select the window again after returning.")
        }
        if monitorSwitch.awaitsFreshPicture {
            monitorSwitchTimeout?.cancel()
            monitorSwitchTimeout = nil
        }
        syncAudioPlayback()
        if backgroundTask == .invalid {
            backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "rc.session") { [weak self] in
                self?.endBackgroundTask()
            }
        }
    }

    @MainActor
    func didBecomeActive() {
        endBackgroundTask()
        if easyTierRoomUnavailable {
            loadEasyTierRoom()
            let code = activeEasyTierJSON
            if !code.isEmpty && (initState == .starting || initState == .ready) {
                io.async { self.bridge.setEasyTier(code) }
            }
        }
        // .active also follows a mere .inactive (Control Center, Notification Center), where
        // the host never paused the picture: only a real trip to the background needs recovery.
        let pausedDuration = pictureInPictureBackgroundPolicy.foreground(at: Date())
        let wasBackground = pausedDuration != nil
        let away = pausedDuration ?? 0
        // The engine's timer may not have run while iOS had the app suspended. A session that
        // already ended keeps its own message.
        if inSession && sessionIsAlive && away > Self.backgroundLimit {
            endSessionAfterBackground()
        }
        if initState == .idle || initState == .failed { start() }
        let lan = refreshLanSnapshot()
        io.async {
            self.bridge.setLocalSubnets(lan.subnets)
            self.bridge.setLanTargets(lan.csv)
            self.bridge.onForeground()
        }
        if wasBackground && layer == .hub && sessionIsAlive {
            // Re-subscribe even for a short suspension (the host may not have polled while away).
            shortcutHasWindows = false
            io.async { self.bridge.setWatchWindows(WindowWatchMode.full.rawValue) }
        }
        if inSession && sessionIsAlive && wasBackground && monitorSwitch.awaitsFreshPicture {
            armMonitorSwitchTimeout(seconds: 15)
        }
        if inSession && sessionIsAlive && wasBackground && (!monitorSwitch.isPending || monitorSwitch.awaitsFreshPicture) {
            awaitNewPicture()
        }
        syncAudioPlayback()
        if playingAudio { audioPlayer.retryPlaybackIfNeeded() }
        if inSession && sessionIsAlive {
            flushPendingRemoteClipboard()
            autoPushLocalClipboardIfNeeded()
        }
    }

    /// Dialing, waiting for consent, live or paused: the engine still has the session.
    private var sessionIsAlive: Bool {
        switch phase {
        case .connecting, .waitingConsent, .connected, .paused: return true
        case .idle, .disconnected, .error: return false
        }
    }

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    private func endSessionAfterBackground() {
        stopEngineSession()
        onSessionState("disconnected", "切到后台超过 3 分钟，已自动断开连接")
    }

    private static func filesDir() -> String {
        let fm = FileManager.default
        let base = (try? fm.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true))
            ?? fm.temporaryDirectory
        var dir = base.appendingPathComponent("rc", isDirectory: true)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        // The engine keeps this device's private identity key here (device.key). Like Android's
        // allowBackup="false", it must not travel to iCloud or computer backups: a restored copy
        // would be a second device with the same identity.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? dir.setResourceValues(values)
        // Rust writes incoming transfers under <filesDir>/RemoteControl. Point it at
        // Documents/RemoteControl so received trees land directly in the user-visible Files app.
        let documentsRecv = URL.documentsDirectory.appendingPathComponent("RemoteControl", isDirectory: true)
        try? fm.createDirectory(at: documentsRecv, withIntermediateDirectories: true)
        let engineRecv = dir.appendingPathComponent("RemoteControl", isDirectory: false)
        if let attrs = try? fm.attributesOfItem(atPath: engineRecv.path),
           let type = attrs[.type] as? FileAttributeType {
            if type == .typeSymbolicLink {
                if (try? fm.destinationOfSymbolicLink(atPath: engineRecv.path)) != documentsRecv.path {
                    try? fm.removeItem(at: engineRecv)
                }
            } else {
                if let items = try? fm.contentsOfDirectory(at: engineRecv, includingPropertiesForKeys: nil) {
                    for item in items {
                        let dst = documentsRecv.appendingPathComponent(item.lastPathComponent)
                        if !fm.fileExists(atPath: dst.path) { try? fm.moveItem(at: item, to: dst) }
                    }
                }
                try? fm.removeItem(at: engineRecv)
            }
        }
        if (try? fm.attributesOfItem(atPath: engineRecv.path)) == nil {
            try? fm.createSymbolicLink(at: engineRecv, withDestinationURL: documentsRecv)
        }
        return dir.path
    }

    // MARK: - Devices

    func pasteCode(_ raw: String, showToastResult: Bool = false, confirmRelay: (EasyTierRoom) -> Void) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        pasteSeq += 1
        func finish(_ result: Feedback) {
            self.pasteBusy = false
            self.pasteFeedback = showToastResult ? nil : result
            if showToastResult { self.showToast(result.message) }
        }
        guard !text.isEmpty else {
            finish(Feedback(ok: false, message: tr("请先粘贴连接码、中转码或房间码", "Paste a connection, relay, or room code first")))
            return
        }
        if text.hasPrefix("rcet1:") {
            pasteBusy = false
            pasteFeedback = nil
            if let result = requestEasyTierImport(text, confirmRelay: confirmRelay) { finish(result) }
            return
        }
        let seq = pasteSeq
        pasteBusy = true
        pasteFeedback = nil
        pasteQueue.async {
            let res = self.bridge.pasteCode(text)
            DispatchQueue.main.async {
                // A newer paste or a reopened Add sheet owns the feedback now.
                guard seq == self.pasteSeq else { return }
                let text = res?.message ?? "连接码解析失败，请检查后重试"
                finish(Feedback(ok: res?.ok ?? false, message: Self.forThisDevice(text)))
            }
        }
    }

    /// A fresh Add sheet: forget the feedback and busy state of earlier pastes. An earlier paste
    /// still finishes in the engine; only its result is not shown here.
    func beginPasteSession() {
        pasteSeq += 1
        pasteBusy = false
        pasteFeedback = nil
    }

    func setDeviceName(_ raw: String) {
        let cleaned = raw.replacingOccurrences(of: "[\\t\\r\\n]", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespaces)
        let name = String(cleaned.prefix(Self.maxNameLength))
        let custom = name == modelName ? "" : name
        guard custom != customName else { return }
        customName = custom
        defaults.set(custom, forKey: "device_name")
        let shown = deviceName
        io.async { self.bridge.setDeviceName(shown) }
    }

    func remember(_ d: DeviceItem) { io.async { self.bridge.remember(d.id) } }
    func agreeRemember(_ d: DeviceItem) { io.async { self.bridge.agreeRemember(d.id) } }
    func refuseRemember(_ d: DeviceItem) { io.async { self.bridge.refuseRemember(d.id) } }
    func cancelRemember(_ d: DeviceItem) { io.async { self.bridge.cancelRemember(d.id) } }
    func forget(_ d: DeviceItem) {
        forgettingHosts.insert(d.id)
        reconcileShortcutCatalog()
        io.async { self.bridge.forget(d.id) }
    }
    func retry(_ d: DeviceItem) { io.async { self.bridge.retry(d.id) } }
    func rename(_ d: DeviceItem, alias: String) {
        let cleaned = alias.replacingOccurrences(of: "[\\t\\r\\n]", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespaces)
        let capped = String(cleaned.prefix(64))
        io.async { self.bridge.renameDevice(id: d.id, alias: capped) }
    }

    func setPublicRelays(_ enabled: Bool) {
        io.async { self.bridge.setPublicRelays(enabled) }
    }

    func setOwnRelayEnabled(_ url: String, enabled: Bool) {
        io.async { self.bridge.setOwnRelayEnabled(url, enabled: enabled) }
    }

    func probeOwnRelays(watch: Bool? = nil) {
        io.async { self.bridge.probeOwnRelays(watch: watch) }
    }

    func claimOwnRelay(_ code: String, completion: @escaping (Feedback) -> Void) {
        pasteQueue.async {
            let result = self.bridge.claimOwnRelay(code)
            DispatchQueue.main.async {
                if result?["ok"] as? Bool == true, let host = result?["host"] as? String {
                    completion(Feedback(ok: true, message: MobileUiStrings.settingsRelayAddedPrefix(isChinese: !self.isEnglish) + host))
                } else {
                    completion(Feedback(ok: false, message: result?["error"] as? String
                        ?? self.tr("添加中转失败", "Could not add relay")))
                }
            }
        }
    }

    func undoRemoveOwnRelay(_ url: String) {
        io.async { self.bridge.undoRemoveOwnRelay(url) }
    }

    /// "" clears the primary relay: every connection takes the best one.
    func setPrimaryRelay(_ url: String) {
        io.async { self.bridge.setPrimaryRelay(url) }
    }

    func removeOwnRelay(_ url: String) {
        io.async { self.bridge.removeOwnRelay(url) }
    }

    // MARK: - Built-in EasyTier

    private func loadEasyTierRoom() {
        do {
            if let room = try easyTierPreferences.load(decode: bridge.rooms.decode) {
                easyTierRoom = room
                easyTierEnabled = easyTierPreferences.enabled
            } else {
                easyTierRoom.peers = easyTierPublicPeers.map { EasyTierRoom.Peer(uri: $0.uri) }
            }
            easyTierRoomUnavailable = false
        } catch {
            easyTierRoomUnavailable = true
        }
    }

    private var activeEasyTierJSON: String {
        easyTierEnabled ? easyTierRoom.storageJSON : ""
    }

    func setEasyTierIPv6(_ on: Bool) {
        savePref("easytier_ipv6", on)
    }

    func disableEasyTier() {
        easyTierPreferences.enabled = false
        easyTierEnabled = false
        io.async { self.bridge.setEasyTier("") }
    }

    func saveEasyTierRoom(_ room: EasyTierRoom, enable: Bool? = nil) -> Feedback {
        let cleaned: EasyTierRoom
        do {
            cleaned = try bridge.rooms.normalize(room)
        } catch let error as EasyTierRoomRPC.Failure where error.field == "secure_mode" {
            return Feedback(ok: false, message: tr("固定节点公钥前请先开启安全模式", "Enable Secure mode before pinning peer public keys."))
        } catch let error as EasyTierRoomRPC.Failure where error.field == "peers.public_key" {
            return Feedback(ok: false, message: tr("公钥无效，或同一地址存在不同的公钥", "Invalid public key or conflicting key for the same peer."))
        } catch {
            return Feedback(ok: false, message: tr("请检查房间名称、密码和节点。中转不能使用内置公共节点。", "Check the room name, password, and nodes. Built-in public nodes cannot be used as relays."))
        }
        return persistEasyTierRoom(cleaned, enable: enable)
    }

    private func persistEasyTierRoom(_ cleaned: EasyTierRoom, enable: Bool?) -> Feedback {
        do {
            try easyTierPreferences.save(cleaned)
        } catch {
            return Feedback(ok: false, message: tr("无法安全保存房间，请解锁设备后重试", "Could not securely save the room. Unlock the device and try again."))
        }
        let nextEnabled = enable ?? easyTierEnabled
        easyTierPreferences.enabled = nextEnabled
        easyTierEnabled = nextEnabled
        easyTierRoom = cleaned
        easyTierRoomUnavailable = false
        let active = activeEasyTierJSON
        io.async {
            if !self.bridge.setEasyTier(active) {
                DispatchQueue.main.async {
                    self.showToast(self.tr("组网设置已保存，但应用失败", "Room saved, but the mesh settings could not be applied."))
                }
            }
        }
        return Feedback(ok: true, message: easyTierEnabled
            ? tr("已保存，已请求启用组网", "Room saved; activation requested.")
            : tr("已保存，打开上方开关即可启用", "Saved; turn on the switch above to enable"))
    }

    /// A relay-bearing import is only a preview until the user authorizes this exact room.
    func requestEasyTierImport(_ raw: String, confirmRelay: (EasyTierRoom) -> Void) -> Feedback? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let decoded = try? bridge.rooms.decode(trimmed) else {
            return Feedback(ok: false, message: tr("EasyTier 房间码无效，请检查后重试", "Invalid EasyTier room code"))
        }
        if decoded.relayPeer != nil {
            confirmRelay(decoded)
            return nil
        }
        return importEasyTierRoom(decoded)
    }

    func importEasyTierRoom(_ decoded: EasyTierRoom) -> Feedback {
        let result = persistEasyTierRoom(decoded, enable: true)
        guard result.ok else { return result }
        return Feedback(
            ok: true,
            message: tr("已导入 EasyTier 房间「\(decoded.name)」", "Imported EasyTier room \"\(decoded.name)\"")
        )
    }

    // MARK: - Network check

    @MainActor
    func runNetworkCheck() {
        if case .running = networkCheck { return }
        networkCheck = .running
        let env = NetEnvCollector.collect(path: networkMonitor.lastPath, appVersion: Self.appVersion, lang: isEnglish ? "en" : "zh")
        let platform = NetEnvCollector.platformName
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        checkQueue.async {
            let json = (try? JSONEncoder().encode(env)).flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
            let raw = self.bridge.diagnoseNetwork(netInfoJson: json, platform: platform)
            let report = (try? JSONDecoder().decode(NetworkCheckReport.self, from: Data(raw.utf8)))
                .map { DoctorReportAdapter.adaptReport($0, platform: platform, isPad: isPad) }
            DispatchQueue.main.async {
                if let report {
                    self.networkCheck = .done(report)
                } else {
                    self.networkCheck = .failed("检测结果解析失败，请重试")
                }
            }
        }
    }

    /// The check is shared with Android: say 设备 instead of 手机, and replace the per-app
    /// VPN bypass advice, which iOS proxy apps cannot do, with rules they do support.
    func copyNetworkReport() {
        guard case .done(let report) = networkCheck, !report.plainText.isEmpty else { return }
        UIPasteboard.general.string = DoctorReportAdapter.copyableReport(
            report,
            localNetworkDenied: localNetworkDenied,
            isEnglish: isEnglish
        )
    }

    @discardableResult
    func copyNetworkAiContext() -> Bool {
        guard case .done(let report) = networkCheck,
              let ai = DoctorReportAdapter.aiContextOnly(report) else { return false }
        UIPasteboard.general.string = ai
        return true
    }

    static var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
    }

    @MainActor
    func checkForUpdates(channel: UpdateChannel? = nil) {
        if let channel { updateChannel = channel }
        guard updatePhase != .checking else { return }
        let activeChannel = updateChannel
        updatePhase = .checking
        let version = Self.appVersion
        Task { [weak self] in
            let phase = await UpdateChecker.check(currentVersion: version, channel: activeChannel)
            guard let self else { return }
            if case .available(let release) = phase {
                ReleaseNotesStore.cacheNotes(defaults: self.defaults, version: release.version, notes: release.notes)
            }
            self.updatePhase = phase
        }
    }

    @MainActor
    func dismissPostUpdateReleaseNotes() {
        ReleaseNotesStore.markSeen(defaults: defaults, currentVersion: Self.appVersion)
        postUpdateReleaseNotes = nil
    }

    @MainActor
    func currentReleaseNotesPayload() -> ReleaseNotesPayload {
        ReleaseNotesStore.currentNotes(
            defaults: defaults,
            currentVersion: Self.appVersion,
            isEnglish: isEnglish
        )
    }

    @MainActor
    func availableReleaseNotesPayload(for release: AppReleaseInfo) -> ReleaseNotesPayload {
        ReleaseNotesStore.availableNotes(for: release, isEnglish: isEnglish)
    }

    // MARK: - Session

    func connect(_ device: DeviceItem) {
        cancelShortcut()
        connect(device, initialDisplay: nil)
    }

    private func connect(_ device: DeviceItem, initialDisplay: MonitorInfo?, window: RunningWindowItem? = nil) {
        guard initState == .ready else { return }
        canRetryPrivacyWithOverlay = false
        pictureInPicture.cancel()
        let targetLayer: AppLayer = initialDisplay == nil ? .hub : layer
        let returnToHub = targetLayer == .hub && layer == .fullscreen && activeDevice?.id == device.id
        let watchMode: WindowWatchMode = targetLayer == .hub ? .full : (window == nil ? .off : .list)
        loadStreamPreferences(for: device.id)
        let request = targetLayer == .fullscreen ? quality.hostRequest : QualityPrefs.hubPreview
        sessionGeneration += 1
        let generation = sessionGeneration
        bridge.setActiveSessionToken(generation)
        if device.id != activeDevice?.id {
            sessionDrafts.removeAll()
            setDirectIme(false)
            gamepadEnabled = true
            gamepadRumbleEnabled = true
        }
        resetMonitorSwitch()
        if let initialDisplay { monitorSwitch.requestFreshConnection(initialDisplay) }
        hasReportedMonitors = false
        shortcutSnapshotTimeout?.cancel()
        shortcutSnapshotTimeout = nil
        shortcutHasWindows = false
        shortcutLiveDisplayID = nil
        localAudioVolume = LocalAudioVolume()
        controlPage = nil
        unlockOverlayPresented = false
        // For an explicit switch, discard video until this connection confirms the target.
        bridge.video.reset(sessionToken: initialDisplay == nil ? generation : 0)
        audioPlayer.reset(sessionToken: generation)
        layer = targetLayer
        activeDevice = device
        let seenMac = rememberedHostMac(device.id)
        if hostMac != seenMac { hostMac = seenMac }
        hostLinux = false
        phase = .connecting
        sessionMessage = initialDisplay == nil ? "正在连接 \(device.displayName)…" : "正在连接所选显示器…"
        syncAudioPlayback()
        audio = SessionAudioState()
        clearCaptureViews()
        // v0.5.7 raises the HWND and streams the whole monitor. Keep the HWND and
        // bounds in Swift for local framing; replaying FocusWindow after Hello could
        // change the capture again if the window moved while dialing.
        activeWindow = window
        resetVirtualDisplayControls()
        telemetry.stats = LiveStats()
        hintCode = 0
        hintMessage = ""
        hasFirstFrame = false
        touchMode = preferredTouchMode
        cursorGlyphs = [:]
        cursorOrder = []
        cursor = nil
        cursorVisible = true
        cursorMetaKind = 0
        hostCursor.update(nil)
        UIApplication.shared.isIdleTimerDisabled = true
        let relay = relayOnly && (ownRelayCount > 0 || device.hasSelfHostedRelay)
        let relayTcpMode = relayTcp
        let displayOverride = initialDisplay?.displayID
        if initialDisplay != nil { armMonitorSwitchTimeout(seconds: 45) }
        let spec = Self.controllerScreenSpec()
        controllerSpec = VirtualDisplaySpec.followingController(width: spec.width, height: spec.height, hz: spec.hz)
        io.async {
            // Native resolution up to 4K, with automatic step-down on weak connections.
            if let err = self.bridge.connect(
                id: device.id, fitW: 3840, fitH: 2160, fps: 60, relayOnly: relay, relayTcp: relayTcpMode,
                screenW: spec.width, screenH: spec.height, screenHz: spec.hz,
                watchWindows: watchMode.rawValue, sessionToken: generation, displayOverride: displayOverride
            ) {
                DispatchQueue.main.async {
                    guard self.sessionGeneration == generation else { return }
                    self.onSessionState("error", err)
                }
            } else {
                if returnToHub { _ = self.bridge.ui(generation, ["action": "hub"]) }
                self.sendHostQuality(request)
            }
        }
    }

    func reconnect() {
        if let d = activeDevice { connect(d) }
    }

    /// Explicit user action only: never retry an auto-private connection in the clear.
    func retryPrivacyWithOverlay() {
        guard canRetryPrivacyWithOverlay, !sessionIsAlive, let device = activeDevice else { return }
        let token = sessionGeneration
        canRetryPrivacyWithOverlay = false
        io.async {
            let changed = self.bridge.retryPrivacyWithOverlay(id: device.id)
            DispatchQueue.main.async {
                guard self.sessionGeneration == token, self.activeDevice?.id == device.id, !self.sessionIsAlive else { return }
                if changed {
                    self.connect(device)
                } else {
                    self.canRetryPrivacyWithOverlay = true
                    self.showToast(self.tr("未能切换隐私方式，请稍后重试。", "Could not change privacy mode. Try again shortly."))
                }
            }
        }
    }

    private static func controllerScreenSpec() -> VirtualDisplaySpec {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else {
            return VirtualDisplaySpec()
        }
        let screen = scene.screen
        return VirtualDisplaySpec(
            width: Int(screen.nativeBounds.width), height: Int(screen.nativeBounds.height),
            hz: screen.maximumFramesPerSecond
        )
    }

    /// Ends the session and goes back to the devices list.
    func disconnect() {
        pictureInPicture.cancel()
        cancelShortcut()
        canRetryPrivacyWithOverlay = false
        let leaving = sessionGeneration
        sessionGeneration += 1
        bridge.setActiveSessionToken(0)
        pendingRemoteClipboardFingerprint = 0
        setDirectIme(false)
        sessionDrafts.removeAll()
        localAudioVolume = LocalAudioVolume()
        resetMonitorSwitch()
        controlPage = nil
        unlockOverlayPresented = false
        audioPlayer.reset(sessionToken: 0)
        bridge.video.reset(sessionToken: 0)
        io.async {
            self.bridge.releaseAll()
            self.bridge.disconnect(leaving)
        }
        layer = .devices
        activeDevice = nil
        loadStreamPreferences(for: nil)
        hostMac = false
        hostLinux = false
        phase = .idle
        syncAudioPlayback()
        sessionMessage = ""
        clearCaptureViews()
        activeWindow = nil
        resetVirtualDisplayControls()
        hasFirstFrame = false
        touchMode = preferredTouchMode
        cursor = nil
        cursorVisible = true
        hostCursor.update(nil)
        UIApplication.shared.isIdleTimerDisabled = false
    }

    /// Hub -> fullscreen on the whole desktop.
    func enterFullscreen() {
        cancelShortcut()
        defer { rememberWorkspace() }
        guard layer == .hub, phase == .connected, !monitorSwitch.isPending, !hasNoDisplay else { return }
        if previewNeedsFreshCapture {
            guard let target = monitors.first(where: { $0.index == currentMonitor }), !target.displayID.isEmpty else {
                showToast("The host did not provide a display ID. Reconnect to control the desktop.")
                return
            }
            guard navigate(["action": "fullscreen", "hwnd": "0"]) else { return }
            reconnectForDisplay(target)
            return
        }
        let clearWindow = activeWindow != nil
        guard navigate(["action": "fullscreen", "hwnd": "0"]) else { return }
        activeWindow = nil
        io.async {
            if clearWindow { self.bridge.focusWindow(0) }
            self.bridge.setWatchWindows(WindowWatchMode.off.rawValue)
        }
        syncHostQuality()
    }

    /// Fullscreen -> hub; restore the desktop and resume window list and thumbnails.
    func returnToHub() {
        pictureInPicture.cancel()
        cancelShortcut()
        defer { rememberWorkspace() }
        guard layer == .fullscreen else { return }
        if canCancelDisplaySwitch {
            disconnect()
            return
        }
        let restore = activeWindow != nil
        guard navigate(["action": "hub"]) else { return }
        retireDirectIme()
        bridge.releaseAll()
        onReleasedAll()
        hubWindows = WindowCardOrder.reconcile(shown: [], incoming: streamWindowList)
        hubSheetPresented = false
        unlockOverlayPresented = false
        activeWindow = nil
        io.async {
            if restore { self.bridge.focusWindow(0) }
            self.bridge.setWatchWindows(WindowWatchMode.full.rawValue)
        }
        syncHostQuality()
    }

    func moveWindowToMonitor(_ window: RunningWindowItem, monitorIndex: Int) {
        guard phase == .connected, !remoteLocked, !hasBlockingHint, !monitorSwitch.isPending,
              streamWindowList.contains(where: { $0.hwnd == window.hwnd }),
              monitors.contains(where: { $0.index == monitorIndex }) else { return }
        io.async { self.bridge.moveWindowToMonitor(window.hwnd, monitor: monitorIndex) }
    }

    /// First tap raises the window for the hub preview; tapping the selected card again enters fullscreen.
    func focusWindow(_ window: RunningWindowItem, fromShortcut: Bool = false) {
        if !fromShortcut { cancelShortcut() }
        defer { rememberWorkspace() }
        guard layer == .hub, phase == .connected else { return }
        let alreadyPreviewing = activeWindow?.hwnd == window.hwnd
        guard !monitorSwitch.isPending else { return }
        if alreadyPreviewing, !previewNeedsFreshCapture, hasFirstFrame, !hasBlockingHint, window.monitor == currentMonitor {
            guard navigate(["action": "fullscreen", "hwnd": String(window.hwnd)]) else { return }
            io.async { self.bridge.setWatchWindows(WindowWatchMode.list.rawValue) }
            syncHostQuality()
            return
        }
        guard let target = monitors.first(where: { $0.index == window.monitor }), !target.displayID.isEmpty else {
            showToast("The host did not provide a display ID for this window.")
            return
        }
        // Raising a window on the live display does not change what the host captures.
        // Keep that picture playing, but block fullscreen until the host reports the target.
        guard navigate(["action": "focus", "hwnd": String(window.hwnd)]) else { return }
        activeWindow = window
        releaseAllInput()
        onPictureChange()
        let liveDisplay = hasFirstFrame && !hasBlockingHint && !previewNeedsFreshCapture
            ? monitors.first(where: { $0.index == currentMonitor }) : nil
        monitorSwitch.requestFocus(target, liveDisplay: liveDisplay, fromShortcut: fromShortcut)
        if !monitorSwitch.keepsLivePreview {
            hasFirstFrame = false
            hostCursor.update(nil)
            bridge.video.reset(sessionToken: 0)
        }
        armMonitorSwitchTimeout(seconds: 5)
        let token = sessionGeneration
        io.async { self.bridge.focusWindowForPreview(window.hwnd, sessionToken: token) }
    }

    func selectMonitor(_ index: Int) {
        cancelShortcut()
        defer { rememberWorkspace() }
        guard phase == .connected, !monitorSwitch.isPending, let target = monitors.first(where: { $0.index == index }) else { return }
        if index != currentMonitor {
            guard bridge.ui(sessionGeneration, ["action": "resolve_display", "id": target.displayID])?["index"] as? Int == index else {
                showToast("电脑未提供显示器标识，无法安全切换")
                return
            }
            reconnectForDisplay(target)
            return
        }
        let stopWatching = layer == .fullscreen && activeWindow != nil
        guard navigate(["action": "focus", "hwnd": "0"]) else { return }
        activeWindow = nil
        io.async {
            if stopWatching { self.bridge.setWatchWindows(WindowWatchMode.off.rawValue) }
            self.bridge.focusWindow(0)
        }
    }

    private func resetMonitorSwitch() {
        monitorSwitchTimeout?.cancel()
        monitorSwitchTimeout = nil
        previewNeedsFreshCapture = false
        monitorSwitch.reset()
    }

    private func armMonitorSwitchTimeout(seconds: TimeInterval) {
        monitorSwitchTimeout?.cancel()
        let generation = sessionGeneration
        let timeout = DispatchWorkItem { [weak self] in
            guard let self, self.sessionGeneration == generation, self.monitorSwitch.isPending else { return }
            guard !self.monitorSwitch.awaitsFreshPicture || self.backgroundSince == nil else { return }
            if self.monitorSwitch.step == .waitingForFocus {
                self.recoverPreviewAfterFocusFailure("The selected window is no longer available.")
            } else {
                self.failMonitorSwitch("Timed out waiting for the selected display and its picture.")
            }
        }
        monitorSwitchTimeout = timeout
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: timeout)
    }

    private func recoverPreviewAfterFocusFailure(_ message: String, redialing: Bool = false) {
        guard monitorSwitch.step == .waitingForFocus else { return }
        resetMonitorSwitch()
        activeWindow = nil
        // The old host does not acknowledge a failed raise. The hub can recover
        // its read-only preview, but fullscreen must start on a fresh capture.
        previewNeedsFreshCapture = true
        hasFirstFrame = false
        // A redial resets the renderer below and waits for the new stream's Info instead.
        if !redialing {
            bridge.video.reset(sessionToken: sessionGeneration)
            bridge.video.noteStreamInfo()
        }
        showToast(message)
    }

    private func failMonitorSwitch(_ message: String) {
        guard monitorSwitch.isPending else { return }
        stopEngineSession()
        onSessionState("disconnected", message)
    }

    /// The legacy host's reliable monitor report does not order its video datagrams.
    /// Start capture on the selected display of a fresh connection with a new callback token.
    private func reconnectForDisplay(_ target: MonitorInfo, window: RunningWindowItem? = nil) {
        guard let device = activeDevice, !target.displayID.isEmpty else { return }
        if activeShortcut != nil && !ShortcutWorkspace.canReconnect(
            privacyReported: privacyReported, privacyActive: privacyScreen, pendingPrivacy: pendingPrivacy
        ) {
            let reason = tr("为保护隐私，快捷指令未重连切屏。请确认隐私屏已关闭后再试。",
                            "To preserve privacy, the shortcut did not reconnect. Confirm Privacy Screen is off before switching displays.")
            cancelShortcut(reason)
            if monitorSwitch.step == .waitingForFocus { recoverPreviewAfterFocusFailure(reason) }
            return
        }
        releaseAllInput()
        onPictureChange()
        connect(device, initialDisplay: target, window: window)
    }

    func setTouchMode(_ mode: TouchMode) {
        if mode == .native {
            guard touchCapable, canSendSessionInput else { return }
            setNativeMultiTouch(true)
        } else {
            if nativeMultiTouch { setNativeMultiTouch(false) }
            setDefaultTouchMode(mode)
        }
    }

    func setNativeMultiTouch(_ enabled: Bool) {
        savePref("native_multi_touch", enabled)
    }

    func setScrollSpeedPct(_ pct: Int) {
        savePref("scroll_speed_pct", pct)
    }

    func setTrackpadSensitivityPct(_ pct: Int) {
        savePref("trackpad_sensitivity_pct", pct)
    }

    func onTouchCapability(_ supported: Bool) {
        guard sessionIsAlive else { return }
        if touchCapable != supported { touchCapable = supported }
        touchMode = nativeMultiTouch && supported ? .native : preferredTouchMode
    }

    var gamepadSessionToken: UInt64? {
        guard gamepadEnabled, gamepadDriver == .installed, !hostMac, canSendSessionInput,
              !sessionSheetPresented else { return nil }
        return sessionGeneration
    }

    func installGamepadDriver(for token: UInt64) {
        guard matchesSessionToken(token), !hostMac, gamepadDriver.canInstall,
              phase == .connected, layer == .fullscreen, sessionSheetPresented else { return }
        onGamepadDriverStatus(GamepadDriver.installing.rawValue, error: "")
        bridge.installGamepadDriver(sessionToken: token)
    }

    func onGamepadDriverStatus(_ raw: Int, error: String) {
        guard sessionIsAlive else { return }
        driverInstallTimeout?.cancel()
        driverInstallTimeout = nil
        gamepadDriver = GamepadDriver(rawValue: raw) ?? .unknown
        gamepadDriverError = Self.forThisDevice(error)
        if gamepadDriver == .installing {
            let token = sessionGeneration
            let timeout = DispatchWorkItem { [weak self] in
                guard let self, self.matchesSessionToken(token), self.gamepadDriver == .installing else { return }
                self.onGamepadDriverStatus(GamepadDriver.failed.rawValue,
                    error: self.tr("未收到安装结果，请检查主机后重试。", "No install result. Check the host and retry."))
            }
            driverInstallTimeout = timeout
            DispatchQueue.main.asyncAfter(deadline: .now() + 120, execute: timeout)
        }
    }

    private func resetHostStreamState() {
        softwareEncoder = false
        driverInstallTimeout?.cancel()
        driverInstallTimeout = nil
        gamepadDriver = .unknown
        gamepadDriverError = ""
        touchCapable = false
        if touchMode == .native { touchMode = preferredTouchMode }
        retireDirectIme()
    }

    func setDirectIme(_ on: Bool) {
        guard on else { retireDirectIme(); return }
        guard canSendSessionInput, !sessionSheetPresented else { return }
        directEditor = ImeEditor(token: sessionGeneration, direct: true, transition: bridge.imeTransition)
    }

    func retireDirectIme() {
        guard let editor = directEditor else { return }
        directEditor = nil
        _ = bridge.imeTransition(sessionToken: editor.token, intent: "hide")
    }

    func acceptsDirectIme(token: UInt64, epoch: UInt64) -> Bool {
        directEditor?.token == token && directEditor?.generation == epoch && matchesSessionToken(token)
            && canSendSessionInput && !sessionSheetPresented
    }

    /// Default for new sessions, from Settings or the fullscreen toolbar.
    func setDefaultTouchMode(_ mode: TouchMode) {
        guard mode != .native else { return }
        savePref("touch_mode", mode == .direct ? "direct" : "trackpad")
    }

    func setRelayOnly(_ on: Bool) {
        guard !monitorSwitch.isPending, on != relayOnly else { return }
        let peer = activeDevice?.id, token = sessionGeneration
        io.async {
            guard self.bridge.saveStream(peer: peer, changes: ["relay_only": on]) else { return }
            if self.bridge.currentSessionToken() == token && peer != nil { self.bridge.setRelayOnly(on) }
        }
    }

    func setRelayTcp(_ on: Bool) {
        guard !monitorSwitch.isPending, on != relayTcp else { return }
        let peer = activeDevice?.id, token = sessionGeneration
        io.async {
            guard self.bridge.saveStream(peer: peer, changes: ["relay_tcp": on]) else { return }
            DispatchQueue.main.async {
                guard self.sessionGeneration == token, self.activeDevice?.id == peer else { return }
                self.relayTcp = on
                self.quality.relayTcp = on
            }
            if self.bridge.currentSessionToken() == token && peer != nil { self.bridge.setRelayTcp(on) }
        }
    }

    func setAudioEnabled(_ on: Bool) {
        guard on != audioEnabled else { return }
        audioEnabled = on
        defaults.set(on, forKey: "audio_enabled")
        syncAudioPlayback()
        io.async { self.bridge.setAudioEnabled(on) }
    }

    private var pendingRemoteClipboardFingerprint: UInt64 = 0

    private var awaitingClipboardOff = false

    func setClipboardSyncEnabled(_ on: Bool) {
        awaitingClipboardOff = !on
        if !on { applyClipboardPreference(false) }
        savePref("clipboard_sync_enabled", on)
    }

    private func applyClipboardPreference(_ on: Bool) {
        guard on != clipboardSyncEnabled else { return }
        clipboardSyncEnabled = on
        clipboardSync.enabled = on
        if on {
            clipboardSync.syncBaseline(changeCount: clipboardBridge.changeCount)
            flushPendingRemoteClipboard()
        } else {
            pendingRemoteClipboardFingerprint = 0
            clipboardSync.resetSession(currentChangeCount: clipboardBridge.changeCount)
        }
    }

    func setClipboardAutoPush(_ on: Bool) {
        guard on != clipboardAutoPush else { return }
        clipboardAutoPush = on
        clipboardSync.autoPushOnForeground = on
        defaults.set(on, forKey: "clipboard_auto_push")
        if on {
            clipboardSync.syncBaseline(changeCount: clipboardBridge.changeCount)
        }
    }

    func onRemoteClipboard(format: UInt8, data: Data, fingerprint: UInt64 = 0) {
        guard phase == .connected || phase == .paused else { return }
        let isForeground = backgroundSince == nil && UIApplication.shared.applicationState == .active
        switch clipboardSync.receiveRemote(format: format, data: data, isForeground: isForeground, changeCount: clipboardBridge.changeCount) {
        case .ignore:
            return
        case .deferUntilForeground:
            pendingRemoteClipboardFingerprint = fingerprint
            return
        case .applyNow(let payload):
            pendingRemoteClipboardFingerprint = 0
            applyRemoteClipboardPayload(payload, fingerprint: fingerprint)
        }
    }

    /// Sends a payload supplied by iOS 16+ `PasteButton` without triggering a system paste prompt.
    func sendClipboardFromPasteButton(_ payload: ClipboardPayload) {
        guard phase == .connected else { return }
        sendClipboardPayload(payload, changeCount: clipboardBridge.changeCount, manual: true)
    }

    private func flushPendingRemoteClipboard() {
        guard backgroundSince == nil,
              UIApplication.shared.applicationState == .active,
              let payload = clipboardSync.takePendingRemoteForForeground() else { return }
        let fingerprint = pendingRemoteClipboardFingerprint
        pendingRemoteClipboardFingerprint = 0
        applyRemoteClipboardPayload(payload, fingerprint: fingerprint)
    }

    private func applyRemoteClipboardPayload(_ payload: ClipboardPayload, fingerprint: UInt64) {
        let newCount = clipboardBridge.writePayload(payload)
        clipboardSync.recordRemoteApplied(payload, newChangeCount: newCount)
        if fingerprint != 0 {
            let token = sessionGeneration
            io.async { self.bridge.clipboardApplied(sessionToken: token, fingerprint: fingerprint) }
        }
        lastClipboardStatus = ClipboardSyncStatus(
            direction: .fromHost,
            summary: payload.summary(isEnglish: isEnglish),
            timestamp: Date()
        )
        showToast(payload.toastText(direction: .fromHost, isEnglish: isEnglish, host: hostShortName))
    }

    private func autoPushLocalClipboardIfNeeded() {
        let isForeground = backgroundSince == nil && UIApplication.shared.applicationState == .active
        let count = clipboardBridge.changeCount
        guard clipboardSync.shouldAutoReadLocal(
            changeCount: count,
            hasStrings: clipboardBridge.hasStrings,
            hasImages: clipboardBridge.hasImages,
            isConnected: phase == .connected,
            isForeground: isForeground
        ) else { return }
        guard let payload = clipboardBridge.readPayload() else {
            clipboardSync.syncBaseline(changeCount: count)
            return
        }
        sendClipboardPayload(payload, changeCount: count, manual: false)
    }

    private func sendClipboardPayload(_ payload: ClipboardPayload, changeCount: Int, manual: Bool) {
        guard let validated = clipboardSync.prepareOutgoing(payload, changeCount: changeCount, manual: manual) else {
            return
        }
        let token = sessionGeneration
        let format = validated.format.rawValue
        let wireData = validated.wireData
        io.async {
            self.bridge.sendClipboard(sessionToken: token, format: format, data: wireData, manual: manual)
        }
        lastClipboardStatus = ClipboardSyncStatus(
            direction: .toHost,
            summary: validated.summary(isEnglish: isEnglish),
            timestamp: Date()
        )
        if manual {
            showToast(validated.toastText(direction: .toHost, isEnglish: isEnglish, host: hostShortName))
        }
    }

    func toggleStreamAudio() {
        guard phase == .connected, audioEnabled else { return }
        commitVolume("volume", audio.isAudible ? 0 : audio.lastNonzeroVol)
    }

    func editVolume(_ control: String, stage: String, value: Int? = nil, page: String, token: UInt64) {
        guard token == sessionGeneration, controlPage == page else { return }
        var event: [String: Any] = ["action": "edit", "control": control, "stage": stage]
        if let value { event["value"] = value }
        if let value = bridge.ui(token, event)?["commit"] as? Int { commitVolume(control, value) }
    }

    private func finishVolumeEdits() {
        guard let page = controlPage else { return }
        for control in ["volume", "host_volume"] { editVolume(control, stage: "finish", page: page, token: sessionGeneration) }
    }

    private func commitVolume(_ control: String, _ value: Int) {
        guard phase == .connected else { return }
        let host = control == "host_volume", token = sessionGeneration
        if host {
            var next = audio
            next.applyHostVolume(value)
            updateAudio(next)
        } else {
            if !audioEnabled && value > 0 { setAudioEnabled(true) }
            guard audioEnabled else { return }
            updateAudio(localAudioVolume.set(value, commit: true, in: audio).state)
        }
        io.async {
            guard self.bridge.currentSessionToken() == token else { return }
            if host { self.bridge.setHostAudioVolume(value, commit: true) }
            else { self.bridge.setAudioVolume(value, commit: true) }
        }
    }

    func toggleHostAudioMute() {
        guard phase == .connected else { return }
        var next = audio
        next.applyHostVolume(next.hostVolume > 0 ? 0 : next.hostLastNonzeroVol)
        updateAudio(next)
        io.async { self.bridge.toggleHostAudioMute() }
    }

    func setAudioOptions(lossless: Bool, channels: Int) {
        guard phase == .connected, audioEnabled else { return }
        var next = audio
        next.lossless = lossless
        next.channels = channels == 1 ? 1 : 2
        guard next != audio else { return }
        let channelCount = next.channels
        updateAudio(next)
        io.async { self.bridge.setAudioOptions(lossless: lossless, channels: channelCount) }
    }

    private func updateAudio(_ next: SessionAudioState) {
        if next != audio { audio = next }
        syncAudioPlayback()
    }

    private func syncAudioPlayback() {
        let shouldPlay = phase == .connected && pictureInPictureBackgroundPolicy.pausedAt == nil && audioEnabled && audio.isAudible
        guard shouldPlay != playingAudio else { return }
        playingAudio = shouldPlay
        if shouldPlay { audioPlayer.start() } else { audioPlayer.stop() }
    }

    func setShowStatsHud(_ on: Bool) {
        savePref("show_stats_hud", on)
    }

    private static let feedbackPrefsKey = "feedback_prefs"

    func updateFeedbackPrefs(_ next: FeedbackPrefs) {
        guard next != feedbackPrefs else { return }
        feedbackPrefs = next
        if let data = try? JSONEncoder().encode(next) {
            defaults.set(data, forKey: Self.feedbackPrefsKey)
        }
    }

    func resetFeedbackPrefs() {
        updateFeedbackPrefs(.defaults)
    }

    private func savePref(_ key: String, _ value: Any) {
        io.async {
            let r = self.bridge.dispatchResponse(["op": "set_mobile_pref", "setting": [key: value]])
            if let error = r?["error"] as? String { DispatchQueue.main.async { self.showToast(error) } }
        }
    }

    func refreshPrefs() {
        guard let r = bridge.dispatchResponse(["op": "get_mobile_prefs"]), r["migrated"] as? Bool == true,
              let p = r["prefs"] as? [String: Any], let mode = p["touch_mode"] as? String,
              let orientation = (p["fullscreen_orientation"] as? String).flatMap(FullscreenOrientation.init(rawValue:)),
              let multi = p["native_multi_touch"] as? Bool, let clip = p["clipboard_sync_enabled"] as? Bool,
              let hud = p["show_stats_hud"] as? Bool, let scroll = p["scroll_speed_pct"] as? Int,
              let sensitivity = p["trackpad_sensitivity_pct"] as? Int else { return }
        preferredTouchMode = mode == "direct" ? .direct : .trackpad
        nativeMultiTouch = multi
        if let ipv6 = p["easytier_ipv6"] as? Bool, easyTierIPv6 != ipv6 { easyTierIPv6 = ipv6 }
        scrollSpeedPct = scroll
        trackpadSensitivityPct = sensitivity
        touchMode = multi && touchCapable ? .native : preferredTouchMode
        showStatsHud = hud
        if fullscreenOrientation != orientation {
            fullscreenOrientation = orientation
            if layer == .fullscreen { applyFullscreenOrientation() }
        }
        if !clip { awaitingClipboardOff = false }
        applyClipboardPreference(clip && !awaitingClipboardOff)
        loadStreamPreferences(for: activeDevice?.id)
    }

    private func loadStreamPreferences(for peer: String?) {
        guard let stream = bridge.effectiveStream(peer) else { return }
        if quality != stream.quality { quality = stream.quality }
        if relayOnly != stream.relayOnly { relayOnly = stream.relayOnly }
        if relayTcp != stream.quality.relayTcp { relayTcp = stream.quality.relayTcp }
    }

    func setQuality(_ key: String, _ value: Any) {
        let peer = activeDevice?.id, token = sessionGeneration, fullscreen = layer == .fullscreen
        io.async {
            guard self.bridge.saveStream(peer: peer, changes: [key: value]), peer != nil,
                  self.bridge.currentSessionToken() == token, let s = self.bridge.effectiveStream(peer) else { return }
            self.sendHostQuality(fullscreen ? s.quality.hostRequest : QualityPrefs.hubPreview)
        }
    }

    /// The hub's small preview gets a fixed low preset, fullscreen the user's choice. Read on
    /// the main queue and sent in order on `io`, so quick hub / fullscreen toggles end on the latest.
    private func syncHostQuality() {
        guard let peer = activeDevice?.id else { return }
        let token = sessionGeneration, fullscreen = layer == .fullscreen
        io.async {
            guard self.bridge.currentSessionToken() == token, let s = self.bridge.effectiveStream(peer) else { return }
            self.sendHostQuality(fullscreen ? s.quality.hostRequest : QualityPrefs.hubPreview)
        }
    }

    private func sendHostQuality(_ req: QualityPrefs.HostRequest) {
        bridge.setQuality(
            fitW: req.fitW, fitH: req.fitH, shortSide: req.shortSide,
            fps: req.fps, kbps: req.kbps, autoFps: req.autoFps
        )
    }

    // MARK: - Virtual displays

    var followingControllerSpec: VirtualDisplaySpec { controllerSpec }

    func openCreateVirtualDisplay() {
        guard canOpenVirtualDisplay else { return }
        vdisplayError = nil
        creatingDisplayForNoDisplay = hasNoDisplay
        createVirtualDisplayOpen = true
    }

    func dismissCreateVirtualDisplay() {
        if creatingDisplayForNoDisplay { autoDisplayPromptHandled = true }
        createVirtualDisplayOpen = false
        creatingDisplayForNoDisplay = false
    }

    func createVirtualDisplay(followController: Bool, custom: VirtualDisplaySpec?) {
        guard !monitorSwitch.isPending, canOpenVirtualDisplay, createVirtualDisplayOpen, vdriverStatus == .installed,
              let spec = followController ? controllerSpec : custom, spec.isValid,
              let id = activeDevice?.id else { return }
        let specToSend = spec.evenDimensions
        let forNoDisplay = creatingDisplayForNoDisplay
        dismissCreateVirtualDisplay()
        vdisplayError = nil
        io.async {
            self.bridge.createVirtualDisplay(
                id: id, followController: followController,
                width: specToSend.width, height: specToSend.height, hz: specToSend.hz,
                markHasAuto: forNoDisplay, isAutoKind: forNoDisplay
            )
        }
    }

    func closeVirtualDisplay(_ monitor: MonitorInfo) {
        guard !monitorSwitch.isPending, phase == .connected, monitor.isVirtual, !monitor.displayID.isEmpty else { return }
        vdisplayError = nil
        io.async { self.bridge.closeVirtualDisplay(monitor.displayID) }
    }

    var canPhysicalOff: Bool { monitors.contains { $0.canPhysicalOff } }
    var physicalOff: Bool { monitors.contains { $0.physicalOff } }

    /// The virtual displays as the whole desktop, or next to the physical ones.
    func setVirtualMain(_ on: Bool) {
        guard !monitorSwitch.isPending, phase == .connected, canPhysicalOff, on != physicalOff else { return }
        vdisplayError = nil
        let spec = controllerSpec.evenDimensions
        io.async { self.bridge.setVirtualMain(on, width: spec.width, height: spec.height, hz: spec.hz) }
        showToast(MobileUiStrings.displayVdRoleSwitching(isChinese: !isEnglish))
    }

    func installVirtualDisplayDriver() {
        guard !hostMac, canOpenVirtualDisplay, vdriverStatus == .notInstalled || vdriverStatus == .failed else { return }
        vdisplayError = nil
        vdriverError = ""
        vdriverStatus = .installing
        io.async { self.bridge.installVirtualDisplayDriver() }
    }

    func togglePrivacyScreen() {
        guard canTogglePrivacy, pendingPrivacy == nil else { return }
        if !hostMac && !hostLinux && !privacyScreen && !vdisplayPreferences.privacyOverlay && vdriverStatus != .installed {
            if canOpenVirtualDisplay {
                openCreateVirtualDisplay()
            }
            showToast(tr("物理熄屏需要先在电脑上安装虚拟显示驱动", "Physical screen-off requires the virtual display driver on the host computer"))
            return
        }
        let want = !privacyScreen
        privacyNotice = ""
        pendingPrivacy = want
        privacyReported = false
        vdisplayError = nil
        privacyTimeoutWork?.cancel()
        let generation = sessionGeneration
        let timeout = DispatchWorkItem { [weak self] in
            guard let self, self.sessionGeneration == generation, self.pendingPrivacy != nil else { return }
            self.pendingPrivacy = nil
            self.privacyNotice = self.tr("隐私屏操作超时，请重试", "Privacy screen request timed out. Try again.")
            self.showToast(self.privacyNotice)
        }
        privacyTimeoutWork = timeout
        DispatchQueue.main.asyncAfter(deadline: .now() + 15, execute: timeout)
        io.async { self.bridge.setPrivacyScreen(want) }
    }

    func setAutoPrivacy(_ on: Bool) {
        guard !on || vdisplayPreferences.canEnableAutoPrivacy(hostMac: hostMac, driver: vdriverStatus) else { return }
        guard privacyAllowed, let id = activeDevice?.id, !id.isEmpty, vdisplayPreferences.autoPrivacy != on else { return }
        vdisplayPreferences.autoPrivacy = on
        bridge.setAutoPrivacy(id: id, on: on)
    }

    func setPrivacyOverlay(_ overlay: Bool) {
        guard overlay || (!hostLinux && vdisplayPreferences.canSelectPhysicalPrivacy(driver: vdriverStatus)) else { return }
        guard !hostMac, privacyAllowed, !privacyScreen, pendingPrivacy == nil, let id = activeDevice?.id, !id.isEmpty, vdisplayPreferences.privacyOverlay != overlay else { return }
        vdisplayPreferences.privacyOverlay = overlay
        io.async { self.bridge.setPrivacyOverlay(id: id, overlay: overlay) }
    }

    func setLockOnDisconnect(_ on: Bool) {
        guard privacyAllowed, !privacyScreen, let id = activeDevice?.id, !id.isEmpty, vdisplayPreferences.lockOnDisconnect != on else { return }
        vdisplayPreferences.lockOnDisconnect = on
        let token = sessionGeneration
        lockOnDisconnectSynced = true
        io.async { self.bridge.setLockOnDisconnect(id: id, sessionToken: token, on: on) }
    }

    func setMonitorDpi(monitorId: String, dpiPercent: Int) {
        guard phase == .connected, !monitorId.isEmpty, UInt16(exactly: dpiPercent) != nil else { return }
        sessionMonitorDpi[monitorId] = dpiPercent == 0 ? nil : dpiPercent
        if vdisplayPreferences.rememberMonitorDpi { vdisplayPreferences.monitorDpi[monitorId] = sessionMonitorDpi[monitorId] }
        io.async { self.bridge.setMonitorDpi(monitorId: monitorId, dpiPercent: dpiPercent) }
    }

    func setRememberMonitorDpi(_ enabled: Bool) {
        guard let id = activeDevice?.id, !id.isEmpty, vdisplayPreferences.rememberMonitorDpi != enabled else { return }
        if enabled {
            vdisplayPreferences.monitorDpi.merge(sessionMonitorDpi) { _, session in session }
        } else {
            sessionMonitorDpi = vdisplayPreferences.monitorDpi.filter { $0.value != 0 }.merging(sessionMonitorDpi) { _, session in session }
            vdisplayPreferences.monitorDpi.removeAll()
        }
        vdisplayPreferences.rememberMonitorDpi = enabled
        let token = sessionGeneration
        io.async { self.bridge.setRememberMonitorDpi(id: id, sessionToken: token, enabled: enabled) }
    }

    // MARK: - Auto-Unlock Vault

    @discardableResult
    func saveUnlockCredential(hostId: String, secret: String, isPin: Bool, auto: Bool) -> Bool {
        let ok = unlockVault.save(hostId: hostId, secret: secret, isPin: isPin, auto: auto)
        if ok { unlockCredentials = unlockVault.listMeta() }
        return ok
    }

    func setUnlockCredentialAuto(hostId: String, auto: Bool) {
        if unlockVault.setAuto(hostId: hostId, auto: auto) {
            unlockCredentials = unlockVault.listMeta()
        }
    }

    func removeUnlockCredential(hostId: String) {
        if unlockVault.remove(hostId: hostId) {
            unlockCredentials = unlockVault.listMeta()
            showToast(tr("已清除保存的解锁凭据", "Saved unlock credential cleared"))
        } else {
            showToast(tr("无法清除解锁凭据，请重试", "Could not clear the unlock credential. Try again."))
        }
    }

    private func refreshCredentialRow() {
        guard remoteLocked, remoteCanUnlock, let id = activeDevice?.id else {
            hasActiveUnlockCredential = false
            return
        }
        let saved = unlockCredentials[id].map { ["kind": $0.isPin ? "pin" : "password", "automatic": $0.auto] as [String: Any] }
        let reply = bridge.ui(sessionGeneration, ["action": "unlock_view", "saved": (saved as Any?) ?? NSNull()])
        hasActiveUnlockCredential = reply?["saved"] is [String: Any]
    }

    func triggerManualUnlock() {
        guard sessionIsAlive, remoteLocked, remoteCanUnlock,
              let hostId = activeDevice?.id, !hostId.isEmpty else { return }
        guard let cred = unlockVault.read(hostId: hostId) else {
            showToast(tr("请先在「设置 › 自动解锁」中为这台电脑保存 PIN 或密码", "Save a PIN or password for this computer in Settings › Auto-Unlock first."))
            return
        }
        let secret = cred.secret
        let isPin = cred.meta.isPin
        io.async {
            self.bridge.sendUnlock(secret: secret, isPin: isPin, auto: false)
        }
    }

    private func syncLockOnDisconnectIfNeeded() {
        guard sessionIsAlive, privacyAllowed, hasVdisplayPreferences, !lockOnDisconnectSynced,
              let id = activeDevice?.id, !id.isEmpty else { return }
        lockOnDisconnectSynced = true
        let on = vdisplayPreferences.lockOnDisconnect
        let token = sessionGeneration
        if on {
            io.async { self.bridge.sendLockOnDisconnect(id: id, sessionToken: token, on: true) }
        }
    }

    private func clearCaptureViews() {
        monitors = []; currentMonitor = -1
        streamWindowList = []; hubWindows = []
        appIcons = [:]; dockIcons = [:]; windowThumbs = [:]
    }

    private func stopEngineSession() {
        let token = sessionGeneration
        io.async { self.bridge.disconnect(token) }
    }

    private func applyPresentation(_ view: [String: Any]) {
        guard let s = view["session"] as? [String: Any], let token = s["token"] as? NSNumber,
              matchesSessionToken(token.uint64Value), s["peer_id"] as? String == activeDevice?.id,
              let name = view["layer"] as? String, let shell = AppLayer(rawValue: name) else { return }
        if layer != shell { layer = shell }
        let page = s["page"] as? String
        if page != controlPage { controlPage = page }
        let privacy = (s["privacy"] as? [String: Any])?["mode"] as? String
        if privacyMode != privacy { privacyMode = privacy }
    }

    func refreshPresentation() {
        // Queued native callbacks may follow a synchronous navigation. Read the current owner, not the old page.
        if let view = bridge.dispatchResponse(["op": "ui_snapshot"])?["view"] as? [String: Any] { applyPresentation(view) }
    }

    @discardableResult func navigate(_ event: [String: Any]) -> Bool {
        guard let reply = bridge.ui(sessionGeneration, event), let view = reply["view"] as? [String: Any] else { return false }
        if let commits = reply["commits"] as? [String: Int] { for (c, v) in commits { commitVolume(c, v) } }
        applyPresentation(view)
        return true
    }

    func setSessionSheetPresented(_ presented: Bool) {
        if layer == .fullscreen {
            if presented {
                guard navigate(["action": "open_page", "page": "root"]) else { return }
            } else if controlPage != nil {
                if controlPage != "root" { navigate(["action": "back"]) }
                navigate(["action": "back"])
            }
        } else { hubSheetPresented = presented }
        if presented { cancelShortcut(); retireDirectIme() } else { maybeOpenNoDisplayPrompt() }
    }

    private func resetVirtualDisplayControls() {
        resetHostStreamState()
        hubSheetPresented = false
        createVirtualDisplayOpen = false
        creatingDisplayForNoDisplay = false
        vdriverStatus = .notInstalled
        vdriverError = ""
        vdisplayError = nil
        vdisplayPreferences = VirtualDisplayPreferences()
        hasVdisplayPreferences = false
        autoDisplayPromptHandled = false
        privacyTimeoutWork?.cancel()
        privacyTimeoutWork = nil
        privacyReported = false
        privacyMode = nil
        controlPage = nil
        privacyScreen = false
        privacyAllowed = false
        privacyPhysical = false
        privacyNotice = ""
        sessionMonitorDpi.removeAll()
        pendingPrivacy = nil
        lockOnDisconnectSynced = false
        unlockPolicy.reset()
        remoteLocked = false
        remoteCanUnlock = false
        hasActiveUnlockCredential = false
        remoteRelativeMouse = false
        autoImeActiveField = 0
    }

    private func maybeOpenNoDisplayPrompt() {
        guard hasNoDisplay, vdriverStatus == .installed, hasVdisplayPreferences,
              !vdisplayPreferences.hasAuto, !autoDisplayPromptHandled, !createVirtualDisplayOpen,
              !sessionSheetPresented else { return }
        openCreateVirtualDisplay()
    }

    private func applyFullscreenOrientation() {
        guard fullscreenOrientation != .auto else { unlockOrientation(); return }
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
            .first(where: { $0.activationState == .foregroundActive }), !Self.isWindowed(scene) else { return }
        requestOrientation(fullscreenOrientation, in: scene)
    }

    /// ⟳: lock the other orientation; the system rotates right away.
    func toggleOrientation(in scene: UIWindowScene?) {
        guard let scene else { return }
        // A resizable window (iPadOS 26 windowing, Stage Manager) follows the device and
        // ignores orientation requests: say so instead of locking nothing.
        if Self.isWindowed(scene) {
            showToast("窗口化显示时无法切换方向，请先将 App 全屏")
            return
        }
        let target: FullscreenOrientation = scene.interfaceOrientation.isLandscape ? .portrait : .landscape
        if layer == .fullscreen {
            fullscreenOrientation = target
            savePref("fullscreen_orientation", target.rawValue)
        }
        requestOrientation(target, in: scene)
    }

    private func requestOrientation(_ target: FullscreenOrientation, in scene: UIWindowScene) {
        let previous = OrientationLock.mask
        // Both portrait orientations on iPad, as Android's SENSOR_PORTRAIT; the iPhone build
        // does not support upside-down portrait.
        let portrait: UIInterfaceOrientationMask =
            UIDevice.current.userInterfaceIdiom == .pad ? [.portrait, .portraitUpsideDown] : .portrait
        let requested: UIInterfaceOrientationMask = target == .portrait ? portrait : .landscape
        let controller = scene.keyWindow?.rootViewController
        orientationLock = requested
        OrientationLock.mask = requested
        controller?.setNeedsUpdateOfSupportedInterfaceOrientations()
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: requested)) { [weak self, weak controller] _ in
            guard let self, self.orientationLock == requested else { return }
            self.orientationLock = previous
            OrientationLock.mask = previous
            controller?.setNeedsUpdateOfSupportedInterfaceOrientations()
            self.showToast("当前窗口无法切换方向")
        }
    }

    /// Back to any orientation (leaving the session).
    func unlockOrientation() {
        guard orientationLock != .all else { return }
        orientationLock = .all
        OrientationLock.mask = .all
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        scene?.keyWindow?.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
    }

    /// True when the scene does not fill its screen, so the window can be resized.
    static func isWindowed(_ scene: UIWindowScene) -> Bool {
        let window = scene.coordinateSpace.bounds.size
        let screen = scene.screen.bounds.size
        let fills = (abs(window.width - screen.width) < 1 && abs(window.height - screen.height) < 1)
            || (abs(window.width - screen.height) < 1 && abs(window.height - screen.width) < 1)
        return !fills
    }

    // MARK: - Input helpers
    //
    // Input goes to the engine right here on the main queue (each call only queues a message),
    // the same as the screen view's mouse and touch input. Keys and clicks therefore reach the
    // computer in the order they were made: a modifier release cannot land after the next click.

    var hasLivePicture: Bool { backgroundSince == nil && layer == .fullscreen && phase == .connected && !previewNeedsFreshCapture && !monitorSwitch.isPending && hasFirstFrame && !hasBlockingHint && !(hasReportedMonitors && monitors.isEmpty) }

    var canSendSessionInput: Bool {
        hasLivePicture && sessionGeneration != 0 && UIApplication.shared.applicationState == .active
            && !createVirtualDisplayOpen && !unlockOverlayPresented
    }

    func setUnlockOverlayPresented(_ presented: Bool) {
        guard unlockOverlayPresented != presented else { return }
        unlockOverlayPresented = presented
        if presented { retireDirectIme() }
    }

    func tapKey(_ scan: Int) {
        guard canSendSessionInput else { return }
        bridge.key(scan, down: true)
        bridge.key(scan, down: false)
    }

    func sendKey(_ scan: Int, down: Bool) {
        guard !down || canSendSessionInput else { return }
        bridge.key(scan, down: down)
    }

    /// Presses `mods`, taps `scan`, then releases the mods in reverse order.
    func chord(_ mods: [Int], _ scan: Int) {
        guard canSendSessionInput else { return }
        for m in mods { bridge.key(m, down: true) }
        bridge.key(scan, down: true)
        bridge.key(scan, down: false)
        for m in mods.reversed() { bridge.key(m, down: false) }
    }

    func sendCtrlAltDel() {
        guard !hostMac, !hostLinux else { return }
        chord([Scan.ctrl, Scan.alt], Scan.delete)
    }

    func sendMacForceQuit() {
        guard hostMac else { return }
        chord([MacKeys.option, MacKeys.command], Scan.esc)
    }

    func sendText(_ s: String) {
        guard canSendSessionInput, !s.isEmpty else { return }
        bridge.text(s)
    }

    func syncAutoIme(barOpen: Bool) {
        guard sessionIsAlive else { return }
        bridge.autoImeSetup(sessionToken: sessionGeneration, enabled: feedbackPrefs.tapTextAutoIme, barOpen: barOpen)
    }

    func dismissAutoIme() {
        autoImeActiveField = 0
        bridge.autoImeDismiss(sessionToken: sessionGeneration)
    }

    private func nextAutoImeSeq() -> UInt32 {
        autoImeSeq = autoImeSeq == UInt32.max ? 1 : autoImeSeq + 1
        return autoImeSeq
    }

    func sendImeProbe(nx: CGFloat, ny: CGFloat) {
        guard canSendSessionInput, feedbackPrefs.tapTextAutoIme else { return }
        bridge.imeProbe(sessionToken: sessionGeneration, seq: nextAutoImeSeq(), nx: Float(nx), ny: Float(ny))
    }

    func releaseAllInput() {
        bridge.releaseAll()
        onReleasedAll()
    }

    func openFileTransferDir() {
        bridge.openFileTransferDir()
    }

    /// Main queue: everything was released on the computer (background, leaving fullscreen);
    /// the key bar forgets its held modifiers so it shows what the computer has.
    var onReleasedAll: () -> Void = {}

    /// Main queue: the stream is switching to another monitor; gestures in progress end.
    var onPictureChange: () -> Void = {}

    /// Main queue: host Auto-IME probe requested opening or closing the system keyboard.
    var onAutoImeDirective: (AutoImeDirective) -> Void = { _ in }

    /// Main queue: Rust input_surface confirmed a tap at normalized stream coordinates.
    var onConfirmedTapHook: (CGFloat, CGFloat) -> Void = { _, _ in }

    /// Main queue: Rust input_surface requested toggling the keyboard bar (3-finger tap).
    var onToggleKeyboardHook: () -> Void = {}

    /// Main queue: Rust IME reducer emitted chord text while modifiers are active.
    var onImeChordTextHook: (UInt64, String) -> Void = { _, _ in }

    /// The session view that installed `onReleasedAll` / `onPictureChange`. A view fading out
    /// after a quick fullscreen → hub → fullscreen must not clear the new view's hooks.
    private var inputHooksOwner: UUID?

    func installInputHooks(
        owner: UUID,
        releasedAll: @escaping () -> Void,
        pictureChange: @escaping () -> Void,
        gamepadRumble: @escaping (UInt64, Int, UInt8, UInt8) -> Void,
        autoImeDirective: @escaping (AutoImeDirective) -> Void = { _ in },
        confirmedTap: @escaping (CGFloat, CGFloat) -> Void = { _, _ in },
        toggleKeyboard: @escaping () -> Void = {},
        imeChordText: @escaping (UInt64, String) -> Void = { _, _ in }
    ) {
        inputHooksOwner = owner
        onReleasedAll = releasedAll
        onPictureChange = pictureChange
        onGamepadRumble = gamepadRumble
        onAutoImeDirective = autoImeDirective
        onConfirmedTapHook = confirmedTap
        onToggleKeyboardHook = toggleKeyboard
        onImeChordTextHook = imeChordText
    }

    func removeInputHooks(owner: UUID) {
        guard inputHooksOwner == owner else { return }
        inputHooksOwner = nil
        onReleasedAll = {}
        onPictureChange = {}
        onGamepadRumble = { _, _, _, _ in }
        onAutoImeDirective = { _ in }
        onConfirmedTapHook = { _, _ in }
        onToggleKeyboardHook = {}
        onImeChordTextHook = { _, _ in }
    }

    /// Until the new monitor's first frame shows, the old picture is not what input lands on:
    /// clear it and wait (the connecting overlay covers the screen meanwhile).
    private func awaitNewPicture(redialing: Bool = false) {
        pictureInPicture.cancel()
        retireDirectIme()
        if phase == .connected && hasFirstFrame { bridge.releaseAll() }
        onReleasedAll()
        onPictureChange()
        hostCursor.update(nil)
        hasFirstFrame = false
        bridge.video.recover(
            redialToken: redialing ? sessionGeneration : nil,
            requestImmediately: !redialing && phase == .connected
        )
    }

    func showToast(_ message: String) {
        guard !message.isEmpty else { return }
        toast = Self.forThisDevice(message)
        toastWork?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.toast = nil }
        toastWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.4, execute: work)
    }

    // MARK: - Engine callbacks (main queue)

    func onDevicesUpdated(_ json: String) {
        guard let payload = try? JSONDecoder().decode(DevicesPayload.self, from: Data(json.utf8)) else { return }
        if localDeviceId != payload.deviceId { localDeviceId = payload.deviceId }
        if publicRelays != payload.publicRelays { publicRelays = payload.publicRelays }
        if relayProbeRunning != payload.relayProbeRunning { relayProbeRunning = payload.relayProbeRunning }
        if ownRelayCount != payload.ownRelayCount { ownRelayCount = payload.ownRelayCount }
        if ownRelays != payload.ownRelays { ownRelays = payload.ownRelays }
        // A route can be supplied by the host even if this controller has no own relay.
        let updatedDevices = payload.devices.map { d in
            var d = d
            if !d.error.isEmpty { d.error = Self.forThisDevice(d.error) }
            return d
        }
        if devices != updatedDevices { devices = updatedDevices }
        reconcileShortcutCatalog()
        if let cur = activeDevice, let fresh = devices.first(where: { $0.id == cur.id }), fresh != cur {
            activeDevice = fresh
        }
    }

    func onSessionState(_ state: String, _ message: String) {
        guard inSession else { return }
        guard let p = SessionPhase(rawValue: state), p != .idle else { return }
        let previous = phase
        if p != .connected { pictureInPicture.cancel() }
        let redialing = p == .connecting && (previous == .connected || previous == .paused || hasNoDisplay)
        if redialing && monitorSwitch.isPending {
            if monitorSwitch.step == .waitingForFocus {
                recoverPreviewAfterFocusFailure("The connection changed before the window could be focused.", redialing: true)
            } else {
                failMonitorSwitch("The connection changed before the selected display was ready. Reconnect to try again.")
                return
            }
        }
        if previous == .connected && p != .connected {
            retireDirectIme()
            if !redialing { releaseAllInput() }
            if p == .paused || redialing { finishVolumeEdits() }
            hostCursor.update(nil)
        }
        if redialing {
            resetHostStreamState()
            privacyReported = false
            shortcutLiveDisplayID = nil
            shortcutHasWindows = false
            cancelShortcut()
            // A redial opens a new control stream. Wait for its picture (or a fresh headless hint).
            awaitNewPicture(redialing: true)
            hintCode = 0
            hintMessage = ""
            if createVirtualDisplayOpen { dismissCreateVirtualDisplay() }
            autoDisplayPromptHandled = false
        }
        phase = p
        if p == .connected && previous == .paused && (!monitorSwitch.isPending || monitorSwitch.awaitsFreshPicture) {
            awaitNewPicture()
        } else if p == .connected && previous == .connecting && !hasFirstFrame && (!hasBlockingHint || hintCode == Self.lockedHintCode) && (!monitorSwitch.isPending || monitorSwitch.awaitsFreshPicture) {
            bridge.video.noteStreamInfo()
        }
        if monitorSwitch.isPending && monitorSwitch.step != .waitingForFocus && p != previous {
            if p == .waitingConsent {
                // v0.5.7 allows 30 seconds to accept, plus a short cleanup interval.
                armMonitorSwitchTimeout(seconds: 36)
            } else if p == .connected && !monitorSwitch.awaitsFreshPicture {
                armMonitorSwitchTimeout(seconds: 15)
            }
        }
        if !(previous == .disconnected && p == .disconnected && message.isEmpty) {
            sessionMessage = Self.forThisDevice(message)
        }
        if p == .disconnected || p == .error {
            if hasVdisplayPreferences {
                canRetryPrivacyWithOverlay = !hostMac && vdisplayPreferences.requiresPhysicalPrivacyOnConnect
            }
            cancelShortcut()
            resetMonitorSwitch()
            bridge.setActiveSessionToken(0)
            audioPlayer.reset(sessionToken: 0)
            bridge.video.reset(sessionToken: 0)
            if layer == .fullscreen {
                hubWindows = WindowCardOrder.reconcile(shown: [], incoming: streamWindowList)
                layer = .hub
            }
            activeWindow = nil
            hasFirstFrame = false
            resetVirtualDisplayControls()
            clipboardSync.resetSession(currentChangeCount: clipboardBridge.changeCount)
            pendingRemoteClipboardFingerprint = 0
            lastClipboardStatus = nil
            telemetry.stats = LiveStats()
            UIApplication.shared.isIdleTimerDisabled = false
        } else if p == .connected {
            if previous != .connected {
                clipboardSync.syncBaseline(changeCount: clipboardBridge.changeCount)
                flushPendingRemoteClipboard()
            }
            syncHostQuality()
            maybeOpenNoDisplayPrompt()
        }
        syncAudioPlayback()
        if p != previous { announceSessionPhase() }
        advanceShortcut()
    }

    /// VoiceOver: the layers switch without navigation, so say what happened to the session.
    private func announceSessionPhase() {
        let text: String
        switch phase {
        case .connected: text = "已连接"
        case .paused: text = sessionMessage.isEmpty ? "画面已暂停" : sessionMessage
        case .waitingConsent: text = sessionMessage.isEmpty ? "等待对方同意" : sessionMessage
        case .disconnected: text = sessionMessage.isEmpty ? "连接已断开" : sessionMessage
        case .error: text = sessionMessage.isEmpty ? "连接失败" : sessionMessage
        case .idle, .connecting: return
        }
        UIAccessibility.post(notification: .announcement, argument: text)
    }

    func onStreamInfo(width: Int, height: Int, softwareEncoder: Bool) {
        guard sessionIsAlive else { return }
        if !hasFirstFrame && (!hasBlockingHint || hintCode == Self.lockedHintCode) && (!monitorSwitch.isPending || monitorSwitch.awaitsFreshPicture) {
            bridge.video.noteStreamInfo()
        }
        if self.softwareEncoder != softwareEncoder { self.softwareEncoder = softwareEncoder }
        // Once video is live the decoder reports the real picture size; before that, use this.
        if !hasFirstFrame, width > 0, height > 0 {
            streamSize = CGSize(width: width, height: height)
        }
    }

    func onMonitors(_ json: String, current: Int?) {
        guard sessionIsAlive, let list = try? JSONDecoder().decode([MonitorInfo].self, from: Data(json.utf8)) else { return }
        defer {
            rememberWorkspace()
            advanceShortcut()
        }
        let previous = monitors.first { $0.index == currentMonitor }
        let selected = list.first { $0.index == current }
        shortcutLiveDisplayID = selected.flatMap { ShortcutWorkspace.monitor($0.displayID, in: list)?.displayID }
        let captureChanged = hasReportedMonitors && (selected?.id != previous?.id || selected?.width != previous?.width || selected?.height != previous?.height || selected?.rotation != previous?.rotation || selected?.x != previous?.x || selected?.y != previous?.y)
        let hadMonitors = !monitors.isEmpty
        hasReportedMonitors = true
        if monitors != list { monitors = list }
        let nextIndex = selected?.index ?? -1
        if currentMonitor != nextIndex { currentMonitor = nextIndex }

        switch monitorSwitch.step {
        case .waitingForFocus:
            let wasLive = monitorSwitch.keepsLivePreview
            switch monitorSwitch.focusReport(selected, captureChanged: captureChanged || !hasFirstFrame || hasBlockingHint) {
            case .keepStream:
                let token = sessionGeneration
                io.async { self.bridge.finishLivePreviewFocus(sessionToken: token) }
                resetMonitorSwitch()
            case .reconnect:
                // Shortcuts only focus a window on the verified live display. A changed
                // capture invalidates that match, even if the shortcut has since ended.
                if monitorSwitch.shortcutFocus {
                    cancelShortcut()
                    recoverPreviewAfterFocusFailure(tr("画面已改变，请重新选择窗口。", "Capture changed. Select the window again."))
                } else if let selected {
                    reconnectForDisplay(selected, window: activeWindow)
                }
            case .wait:
                if wasLive && !monitorSwitch.keepsLivePreview {
                    hasFirstFrame = false
                    bridge.video.reset(sessionToken: 0)
                }
            }
        case .waitingForDisplay, .waitingForPicture:
            guard monitorSwitch.matches(selected) else {
                failMonitorSwitch("The host did not select the requested display.")
                return
            }
            if monitorSwitch.confirmFreshDisplay(selected) {
                armMonitorSwitchTimeout(seconds: 15)
                // Video may arrive before Monitors. Begin accepting it now and ask for a
                // keyframe even if Info already arrived or the first keyframe was dropped.
                bridge.video.reset(sessionToken: sessionGeneration)
                bridge.video.noteStreamInfo()
            } else if captureChanged {
                awaitNewPicture()
            }
        case nil:
            if captureChanged || (selected == nil && (hadMonitors || hasFirstFrame)) {
                awaitNewPicture()
            }
        }
    }

    func onWindows(_ json: String) {
        guard sessionIsAlive, let list = try? JSONDecoder().decode([RunningWindowItem].self, from: Data(json.utf8)) else { return }
        if monitorSwitch.step == .waitingForFocus, let hwnd = activeWindow?.hwnd,
           let window = list.first(where: { $0.hwnd == hwnd }),
           let target = monitors.first(where: { $0.index == window.monitor }), !target.displayID.isEmpty {
            // A window-list update does not acknowledge the raise. Recover the preview
            // and let the user select the window again at its new location.
            if !monitorSwitch.matches(target) {
                recoverPreviewAfterFocusFailure("The selected window moved to another display. Select it again to preview it there.")
            }
        }
        shortcutHasWindows = backgroundSince == nil
        shortcutSnapshotTimeout?.cancel()
        shortcutSnapshotTimeout = nil
        defer {
            if activeWindow != nil && shortcutHasWindows { rememberWorkspace() }
            advanceShortcut()
        }
        streamWindowList = list
        if layer == .hub {
            let ordered = WindowCardOrder.reconcile(shown: hubWindows, incoming: list)
            if ordered != hubWindows { hubWindows = ordered }
        }
        let live = Set(list.map(\.hwnd))
        if windowThumbs.keys.contains(where: { !live.contains($0) }) {
            windowThumbs = windowThumbs.filter { live.contains($0.key) }
        }
        let liveAppKeys = Set(list.map(\.appKey).filter { !$0.isEmpty })
        if appIcons.keys.contains(where: { !liveAppKeys.contains($0) }) {
            appIcons = appIcons.filter { liveAppKeys.contains($0.key) }
            dockIcons = dockIcons.filter { liveAppKeys.contains($0.key) }
        }
        if let cur = activeWindow {
            if let current = list.first(where: { $0.hwnd == cur.hwnd }) {
                if current != cur { activeWindow = current }
            } else {
                activeWindow = nil
                if monitorSwitch.step == .waitingForFocus {
                    recoverPreviewAfterFocusFailure("The selected window was closed.")
                } else if layer == .fullscreen {
                    io.async { self.bridge.focusWindow(0); self.bridge.setWatchWindows(WindowWatchMode.off.rawValue) }
                }
            }
        }
    }

    func onAppIcon(_ appKey: String, image: UIImage, dockImage: UIImage? = nil) {
        guard sessionIsAlive else { return }
        appIcons[appKey] = image
        dockIcons[appKey] = dockImage ?? image
    }

    func onWindowThumb(_ hwnd: UInt64, image: UIImage) {
        guard sessionIsAlive else { return }
        windowThumbs[hwnd] = image
    }

    func onVdriverStatus(_ status: Int, error: String) {
        guard sessionIsAlive else { return }
        vdriverStatus = VirtualDisplayDriverStatus(rawValue: status) ?? .notInstalled
        vdriverError = Self.forThisDevice(error)
        maybeOpenNoDisplayPrompt()
    }

    func onVdisplayError(_ message: String) {
        guard sessionIsAlive, !message.isEmpty else { return }
        let error = Self.forThisDevice(message)
        vdisplayError = error
        if vdriverStatus == .installing {
            vdriverStatus = .failed
            vdriverError = error
        }
        showToast(message)
    }

    func onPrivacyScreenState(on: Bool, error: String, allowed: Bool, physical: Bool) {
        guard sessionIsAlive else { return }
        privacyTimeoutWork?.cancel()
        privacyTimeoutWork = nil
        pendingPrivacy = nil
        if privacyScreen != on { privacyScreen = on }
        if privacyAllowed != allowed { privacyAllowed = allowed }
        privacyPhysical = on && physical
        privacyNotice = Self.forThisDevice(error)
        privacyReported = true
        syncLockOnDisconnectIfNeeded()
        if !error.isEmpty {
            cancelShortcut()
            vdisplayError = privacyNotice
            showToast(privacyNotice)
        } else {
            advanceShortcut()
        }
    }

    func onHostMac(_ mac: Bool) {
        guard sessionIsAlive else { return }
        if hostMac != mac { hostMac = mac }
        // Opened while the host was taken for Windows; a Mac has no virtual displays.
        if mac && createVirtualDisplayOpen { dismissCreateVirtualDisplay() }
        if let id = activeDevice?.id, !id.isEmpty { rememberHostMac(mac, for: id) }
    }

    func onHostLinux(_ linux: Bool) {
        guard sessionIsAlive else { return }
        if hostLinux != linux { hostLinux = linux }
    }

    /// Ids of the computers that last said they are a Mac.
    private static let macHostsKey = "mac_host_ids"

    private func rememberedHostMac(_ id: String) -> Bool {
        (defaults.stringArray(forKey: Self.macHostsKey) ?? []).contains(id)
    }

    private func rememberHostMac(_ mac: Bool, for id: String) {
        var ids = defaults.stringArray(forKey: Self.macHostsKey) ?? []
        guard ids.contains(id) != mac else { return }
        if mac { ids.append(id) } else { ids.removeAll { $0 == id } }
        defaults.set(ids, forKey: Self.macHostsKey)
    }

    func onVdisplayPref(_ json: String) {
        guard sessionIsAlive,
              let pref = try? JSONDecoder().decode(VirtualDisplayPreferences.self, from: Data(json.utf8)) else { return }
        vdisplayPreferences = pref
        hasVdisplayPreferences = true
        syncLockOnDisconnectIfNeeded()
        maybeOpenNoDisplayPrompt()
    }

    func onAudioState(_ json: String) {
        guard sessionIsAlive,
              let next = try? JSONDecoder().decode(SessionAudioState.self, from: Data(json.utf8)) else { return }
        updateAudio(localAudioVolume.merge(next, with: audio))
    }

    func onStats(fps: Int, kbps: Int, rttMs: Int, pathKind: String) {
        telemetry.stats = LiveStats(fps: fps, kbps: kbps, rttMs: rttMs, pathKind: pathKind)
    }

    func onHint(code: Int, message: String) {
        guard sessionIsAlive else { return }
        let wasBlocking = hasBlockingHint
        let isBlocking = CaptureHint.isBlocking(code, hasFirstFrame: hasFirstFrame)
        if isBlocking { pictureInPicture.cancel() }
        let lostDisplay = hintCode != code && (code == Self.noDisplayHintCode || hintCode == Self.noDisplayHintCode)
        let recoveredFromHint = wasBlocking && !isBlocking
        if !wasBlocking && isBlocking && canSendSessionInput && !lostDisplay {
            releaseAllInput()
            onPictureChange()
        }
        if code == Self.noDisplayHintCode && monitorSwitch.isPending {
            if monitorSwitch.step == .waitingForFocus {
                recoverPreviewAfterFocusFailure("The selected display is no longer available.")
            } else {
                failMonitorSwitch("The selected display is no longer available.")
                return
            }
        }
        if lostDisplay || recoveredFromHint { awaitNewPicture() }
        hintCode = code
        hintMessage = Self.forThisDevice(message)
        if code != Self.noDisplayHintCode {
            if creatingDisplayForNoDisplay { dismissCreateVirtualDisplay() }
            autoDisplayPromptHandled = false
        }
        maybeOpenNoDisplayPrompt()
    }

    /// The shared engine says 手机 (it was written for Android phones); on an iPad say 设备.
    static func forThisDevice(_ text: String) -> String {
        guard UIDevice.current.userInterfaceIdiom == .pad else { return text }
        return text.replacingOccurrences(of: "这台手机", with: "这台设备").replacingOccurrences(of: "手机", with: "设备")
    }

    func onCursorShape(id: Int, glyph: CursorGlyph) {
        if cursorGlyphs[id] == nil, cursorOrder.count >= Self.cursorCacheSize {
            cursorGlyphs.removeValue(forKey: cursorOrder.removeFirst())
        }
        touchCursor(id)
        cursorGlyphs[id] = glyph
        currentCursorId = id
        cursor = glyph
        cursorVisible = true
    }

    func onCursorUse(_ id: Int) {
        let changed = id != currentCursorId
        currentCursorId = id
        if let g = cursorGlyphs[id] {
            touchCursor(id)
            // Skip no-op writes: every @Published write redraws the session views.
            if changed || cursor == nil { cursor = g }
        } else if cursor != nil {
            // Unknown shape: show the fallback arrow rather than a stale shape.
            cursor = nil
        }
        if !cursorVisible { cursorVisible = true }
    }

    /// Marks `id` most recently used.
    private func touchCursor(_ id: Int) {
        if let i = cursorOrder.firstIndex(of: id) { cursorOrder.remove(at: i) }
        cursorOrder.append(id)
    }

    func onCursorPos(visible: Bool, xNorm: CGFloat, yNorm: CGFloat) {
        guard phase == .connected, backgroundSince == nil else { return }
        guard visible else { hostCursor.update(nil); return }
        func clamped(_ value: CGFloat) -> CGFloat { value.isFinite ? min(max(value, 0), 1) : 0 }
        hostCursor.update(CGPoint(x: clamped(xNorm), y: clamped(yNorm)))
    }

    func onCursorHidden() {
        cursorVisible = false
        cursorMetaKind = 0
        hostCursor.update(nil)
    }

    func onRouteChanged(_ relayOnly: Bool) {
        if self.relayOnly != relayOnly {
            self.relayOnly = relayOnly
            let peer = activeDevice?.id
            io.async { _ = self.bridge.saveStream(peer: peer, changes: ["relay_only": relayOnly]) }
        }
    }

    func onRelativeMouse(_ active: Bool) {
        guard sessionIsAlive else { return }
        if remoteRelativeMouse != active {
            remoteRelativeMouse = active
        }
    }

    func onImeTarget(seq: UInt32, field: UInt32, autoIme: AutoImeDirective? = nil) {
        guard sessionIsAlive else { return }
        let previous = autoImeActiveField
        if seq == 0 && field == 0 {
            // A manual route takeover keeps the same session token and may skip connecting.
            // The new stream must report its encoder and input capabilities again.
            resetHostStreamState()
            return
        }
        if let directive = autoIme {
            switch directive {
            case .open(let nextField, _, _, _):
                if previous != 0 && previous != nextField { retireDirectIme() }
                autoImeActiveField = nextField
            case .close:
                if previous != 0 { retireDirectIme() }
                autoImeActiveField = 0
            }
            onAutoImeDirective(directive)
        } else if previous != 0 && previous != field {
            retireDirectIme()
            autoImeActiveField = field
        }
    }

    func onConfirmedTap(nx: CGFloat, ny: CGFloat) {
        guard sessionIsAlive else { return }
        onConfirmedTapHook(nx, ny)
    }

    func onToggleKeyboard() {
        guard sessionIsAlive else { return }
        onToggleKeyboardHook()
    }

    func onImeChordText(generation: UInt64, text: String) {
        guard acceptsDirectIme(token: sessionGeneration, epoch: generation), !text.isEmpty else { return }
        onImeChordTextHook(generation, text)
    }

    func onLockState(locked: Bool, canUnlock: Bool) {
        guard sessionIsAlive else { return }
        let hostId = activeDevice?.id ?? ""
        let hasAuto = !hostId.isEmpty && unlockCredentials[hostId]?.auto == true
        let shouldAuto = unlockPolicy.onLockState(locked: locked, canUnlock: canUnlock, hasAutoCredential: hasAuto)
        if remoteLocked != unlockPolicy.remoteLocked { remoteLocked = unlockPolicy.remoteLocked }
        if remoteCanUnlock != unlockPolicy.remoteCanUnlock { remoteCanUnlock = unlockPolicy.remoteCanUnlock }
        refreshCredentialRow()
        if shouldAuto, let cred = unlockVault.read(hostId: hostId) {
            let secret = cred.secret
            let isPin = cred.meta.isPin
            io.async {
                self.bridge.sendUnlock(secret: secret, isPin: isPin, auto: true)
            }
        }
    }

    func onUnlockResult(ok: Bool, reason: UInt8) {
        guard sessionIsAlive else { return }
        if !ok {
            showToast(AutoUnlockPolicy.failureMessage(reason: reason, isEnglish: isEnglish))
        }
    }
}

/// Orientations the app delegate reports; changed by the ⟳ button.
enum OrientationLock {
    static var mask: UIInterfaceOrientationMask = .all
}

/// Lets the ⟳ button lock an orientation.
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        OrientationLock.mask
    }
}
