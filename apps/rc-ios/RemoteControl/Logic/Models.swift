import CoreGraphics
import Foundation

enum GamepadDriver: Int {
    case unknown = -1, missing, installing, installed, failed
    var canInstall: Bool { self == .missing || self == .failed }
}

enum AutoImeDirective: Equatable {
    case open(field: UInt32, x: CGFloat, y: CGFloat, openedBar: Bool)
    case close(closeBar: Bool)
}

/// Rust generations are local to the session that created the editor.
struct ImeEditor: Hashable {
    let token: UInt64
    let generation: UInt64

    init?(token: UInt64, direct: Bool, transition: (UInt64, String) -> UInt64?) {
        guard token != 0, let generation = transition(token, direct ? "open_direct" : "focus_draft") else { return nil }
        self.token = token
        self.generation = generation
    }
}

/// Computer entry from the engine's `on_devices_updated` JSON.
struct DeviceItem: Identifiable, Equatable, Decodable {
    var id: String
    var shortId: String
    var name: String
    /// "desktop", "laptop", "phone", "tablet", or "" (unknown/desktop default)
    var form: String
    /// "online", "checking", "offline", "refused", "unreachable"
    var status: String
    var rttMs: Int
    /// "direct", "relay", "public", "none"
    var path: String
    var onLan: Bool
    var remembered: Bool
    var unlockSettings: Bool
    var hasSelfHostedRelay: Bool
    /// "none", "in" (the computer asks to remember this device), "out" (we asked)
    var ask: String
    var error: String

    var isOnline: Bool { status == "online" }

    var symbolName: String {
        switch form {
        case "laptop": return "laptopcomputer"
        case "phone": return "iphone"
        case "tablet": return "ipad"
        default: return "desktopcomputer"
        }
    }

    var pathLabel: String {
        switch path {
        case "direct": return onLan ? "局域网直连" : "直连"
        case "relay": return "自建中转"
        case "public": return "正在尝试直连"
        default: return onLan ? "局域网" : ""
        }
    }

    var displayName: String { name.isEmpty ? shortId : name }

    enum CodingKeys: String, CodingKey {
        case id, shortId = "short_id", name, form, status, rttMs = "rtt_ms", path, onLan = "on_lan"
        case remembered, unlockSettings = "unlock_settings", hasSelfHostedRelay = "has_self_hosted_relay", ask, error
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        shortId = try c.decodeIfPresent(String.self, forKey: .shortId) ?? ""
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        form = try c.decodeIfPresent(String.self, forKey: .form) ?? ""
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? "offline"
        rttMs = try c.decodeIfPresent(Int.self, forKey: .rttMs) ?? 0
        path = try c.decodeIfPresent(String.self, forKey: .path) ?? "none"
        onLan = try c.decodeIfPresent(Bool.self, forKey: .onLan) ?? false
        remembered = try c.decodeIfPresent(Bool.self, forKey: .remembered) ?? false
        unlockSettings = try c.decodeIfPresent(Bool.self, forKey: .unlockSettings) ?? false
        hasSelfHostedRelay = try c.decodeIfPresent(Bool.self, forKey: .hasSelfHostedRelay) ?? false
        ask = try c.decodeIfPresent(String.self, forKey: .ask) ?? "none"
        error = try c.decodeIfPresent(String.self, forKey: .error) ?? ""
    }
}

/// Snapshot rows are identified by their first URL, including during the undo window.
struct OwnRelay: Identifiable, Equatable, Decodable {
    enum State: String, Decodable { case home, on, pdown, down, fail, wait, off }

    let url: String
    let host: String
    let enabled: Bool
    let primary: Bool
    let state: State
    let rttMs: Int?
    let via: String?
    let pendingRemove: Bool
    var id: String { url }

    enum CodingKeys: String, CodingKey {
        case url, host, enabled, primary, state, via, rttMs = "rtt_ms", pendingRemove = "pending_remove"
    }

    static func shortHost(_ host: String) -> String {
        let h = host.trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        if h.contains(where: { $0.isASCII && $0.isLetter }) && !h.contains(":") {
            return String(h.split(separator: ".", maxSplits: 1, omittingEmptySubsequences: false).first ?? Substring(h))
        }
        return h
    }

    var shortHost: String { Self.shortHost(host) }

    func statusText(isChinese: Bool) -> String {
        let label: String
        switch state {
        case .home: label = MobileUiStrings.settingsRelayStateHome(isChinese: isChinese)
        case .on: label = MobileUiStrings.settingsRelayStateOn(isChinese: isChinese)
        case .pdown:
            if let via {
                label = MobileUiStrings.settingsRelayStatePdownVia(isChinese: isChinese) + Self.shortHost(via)
            } else {
                label = MobileUiStrings.settingsRelayStatePdown(isChinese: isChinese)
            }
        case .down: label = MobileUiStrings.settingsRelayStateDown(isChinese: isChinese)
        case .fail: label = MobileUiStrings.settingsRelayStateFail(isChinese: isChinese)
        case .wait: label = MobileUiStrings.settingsRelayStateWait(isChinese: isChinese)
        case .off: return MobileUiStrings.settingsRelayStateOff(isChinese: isChinese)
        }
        if let rttMs { return label + " · \(max(1, rttMs)) ms" }
        switch state {
        case .wait: return label + MobileUiStrings.settingsRelayTestingSuffix(isChinese: isChinese)
        case .down, .pdown: return label + MobileUiStrings.settingsRelayTimeoutSuffix(isChinese: isChinese)
        default: return label
        }
    }
}

struct DevicesPayload: Decodable {
    let deviceId: String
    let publicRelays: Bool
    let relayProbeRunning: Bool
    let ownRelayCount: Int
    let ownRelays: [OwnRelay]
    let devices: [DeviceItem]

    enum CodingKeys: String, CodingKey {
        case deviceId = "device_id", publicRelays = "public_relays", relayProbeRunning = "relay_probe_running"
        case ownRelayCount = "own_relay_count", ownRelays = "own_relays", devices
    }
}

/// A window running on the computer, from `on_windows`. `rx`…`rh` are its bounds on its
/// monitor as fractions (0…1).
struct RunningWindowItem: Identifiable, Equatable, Decodable {
    var hwnd: UInt64
    var appKey: String
    var appName: String
    var title: String
    var monitor: Int
    var minimized: Bool
    var rx: Double
    var ry: Double
    var rw: Double
    var rh: Double

    var id: UInt64 { hwnd }
    var hasBounds: Bool { rw > 0.02 && rh > 0.02 }
    /// The app name, else the title, else 窗口.
    var displayApp: String {
        if !appName.isEmpty { return appName }
        return title.isEmpty ? "窗口" : title
    }

    enum CodingKeys: String, CodingKey {
        case hwnd, appKey = "app_key", appName = "app_name", title, monitor, minimized, rx, ry, rw, rh
    }

    init(hwnd: UInt64, appKey: String, appName: String, title: String, monitor: Int = 0, minimized: Bool = false) {
        self.hwnd = hwnd
        self.appKey = appKey
        self.appName = appName
        self.title = title
        self.monitor = monitor
        self.minimized = minimized
        rx = 0
        ry = 0
        rw = 0
        rh = 0
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        hwnd = try c.decodeIfPresent(UInt64.self, forKey: .hwnd) ?? 0
        appKey = try c.decodeIfPresent(String.self, forKey: .appKey) ?? ""
        appName = try c.decodeIfPresent(String.self, forKey: .appName) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        monitor = try c.decodeIfPresent(Int.self, forKey: .monitor) ?? 0
        minimized = try c.decodeIfPresent(Bool.self, forKey: .minimized) ?? false
        rx = Self.unit(try c.decodeIfPresent(Double.self, forKey: .rx))
        ry = Self.unit(try c.decodeIfPresent(Double.self, forKey: .ry))
        rw = Self.unit(try c.decodeIfPresent(Double.self, forKey: .rw))
        rh = Self.unit(try c.decodeIfPresent(Double.self, forKey: .rh))
    }

    private static func unit(_ v: Double?) -> Double { min(max(v ?? 0, 0), 1) }

    /// Window title without the app name the title usually ends with ("Doc - Word" -> "Doc");
    /// empty when nothing but the app name is left. Same rule as Android's HubScreen.kt.
    static func cleanSubtitle(title rawTitle: String, appName: String) -> String {
        let t = rawTitle.trimmingCharacters(in: .whitespaces)
        let app = appName.trimmingCharacters(in: .whitespaces)
        if t.isEmpty || t.caseInsensitiveCompare(app) == .orderedSame { return "" }
        var suffixes: [String] = []
        suffixes.append(" - " + app)
        suffixes.append(" — " + app)
        suffixes.append(" – " + app)
        suffixes.append(" | " + app)
        suffixes.append(" - Visual Studio Code")
        suffixes.append(" - Google Chrome")
        suffixes.append(" - Microsoft Edge")
        suffixes.append(" — Mozilla Firefox")
        var cleaned = t
        for suffix in suffixes {
            if cleaned.count > suffix.count, cleaned.lowercased().hasSuffix(suffix.lowercased()) {
                cleaned = String(cleaned.dropLast(suffix.count)).trimmingCharacters(in: .whitespaces)
                break
            }
        }
        return cleaned.caseInsensitiveCompare(app) == .orderedSame ? "" : cleaned
    }
}

/// `WatchWindows` controls the host's polling and thumbnail capture work.
enum WindowWatchMode: Int {
    case off = 0
    case list = 1
    case full = 2
}

enum VirtualDisplayDriverStatus: Int {
    case notInstalled = 0
    case installing = 1
    case installed = 2
    case failed = 3
}

enum VirtualDisplayKind: Int {
    case none = 0
    case persistent = 1
    case temporary = 2
    case automatic = 3

    var title: String? {
        switch self {
        case .none: return nil
        case .persistent: return "常驻"
        case .temporary: return "临时"
        case .automatic: return "自动"
        }
    }
}

/// Picture presets chosen in the fullscreen 更多 menu; 0 means 自动 everywhere.
struct QualityPrefs: Equatable {
    /// 0 自动, 1 原生, else the short side (1440 / 1080 / 720).
    var resPreset = 0
    /// 0 自动, else 15 / 30 / 60 / 90 / 120 / 144.
    var fpsPreset = 0
    /// 0 自动, else the cap in Mbps (2 / 5 / 10 / 20 / 40 / 80).
    var mbpsPreset = 0
    /// Only controls the transport used by relay paths; direct connections are unchanged.
    var relayTcp = false

    struct Option: Identifiable {
        let value: Int
        let label: String
        var id: Int { value }
    }

    static let resOptions: [Option] = [
        Option(value: 0, label: "自动"),
        Option(value: 1, label: "原生"),
        Option(value: 1440, label: "1440p"),
        Option(value: 1080, label: "1080p"),
        Option(value: 720, label: "720p"),
    ]
    static let fpsOptions: [Option] = [
        Option(value: 0, label: "自动"),
        Option(value: 15, label: "15"),
        Option(value: 30, label: "30"),
        Option(value: 60, label: "60"),
        Option(value: 90, label: "90"),
        Option(value: 120, label: "120"),
        Option(value: 144, label: "144"),
    ]
    static let mbpsOptions: [Option] = [
        Option(value: 0, label: "自动"),
        Option(value: 2, label: "2M"),
        Option(value: 5, label: "5M"),
        Option(value: 10, label: "10M"),
        Option(value: 20, label: "20M"),
        Option(value: 40, label: "40M"),
        Option(value: 80, label: "80M"),
    ]

    /// Drops values that are not one of the presets (old or edited preferences).
    func sanitized() -> QualityPrefs {
        var q = self
        if !Self.resOptions.contains(where: { $0.value == q.resPreset }) { q.resPreset = 0 }
        if !Self.fpsOptions.contains(where: { $0.value == q.fpsPreset }) { q.fpsPreset = 0 }
        if !Self.mbpsOptions.contains(where: { $0.value == q.mbpsPreset }) { q.mbpsPreset = 0 }
        return q
    }

    /// What `rc_set_quality` gets, as on Android (RcViewModel.sendHostQualityNow).
    struct HostRequest: Equatable {
        var fitW: Int
        var fitH: Int
        var shortSide: Int
        var fps: Int
        var kbps: Int
        var autoFps: Bool
    }

    /// The small live preview on the hub.
    static let hubPreview = HostRequest(fitW: 0, fitH: 0, shortSide: 720, fps: 15, kbps: 1500, autoFps: false)

    var hostRequest: HostRequest {
        var fitW = 0
        var fitH = 0
        var shortSide = 0
        switch resPreset {
        case 0:
            // Native up to 4K; the host steps down on weak links.
            fitW = 3840
            fitH = 2160
        case 1:
            break // native, never stepped down
        default:
            shortSide = min(max(resPreset, 480), 2160)
        }
        let autoFps = fpsPreset == 0
        let fps = autoFps ? 60 : min(max(fpsPreset, 15), 240)
        let kbps = mbpsPreset <= 0 ? 0 : mbpsPreset * 1000
        return HostRequest(fitW: fitW, fitH: fitH, shortSide: shortSide, fps: fps, kbps: kbps, autoFps: autoFps)
    }
}

/// Only migrated scalar keys may cross the bridge. Keychain and unrelated defaults stay native.
enum LegacyMobilePrefs {
    static func request(_ defaults: UserDefaults) -> [String: Any] {
        let streamKeys = ["quality_res", "quality_fps", "quality_mbps", "relay_only", "relay_tcp"]
        let globals = Set(streamKeys + ["touch_mode", "native_multi_touch", "fullscreen_orientation", "show_stats_hud", "clipboard_sync_enabled"])
        var peers = Set<String>(), values: [String: Any] = [:]
        for key in defaults.dictionaryRepresentation().keys {
            if !globals.contains(key) {
                let parts = key.components(separatedBy: ".")
                guard parts.count == 3, parts[0] == "device", streamKeys.contains(parts[2]),
                      parts[1].utf8.count == 64, parts[1].allSatisfy({ $0.isHexDigit }) else { continue }
                peers.insert(parts[1])
            }
            if let value = defaults.object(forKey: key), value is NSNumber || value is String { values[key] = value }
        }
        return ["op": "migrate_mobile_prefs", "source": "ios", "peers": peers.sorted(), "values": ["UserDefaults": values]]
    }
}

enum FullscreenOrientation: String, CaseIterable {
    case auto, landscape, portrait
}

enum NetworkCheckLevel: String, Decodable {
    case ok, info, warn, error
}

struct NetworkCheckItem: Identifiable, Equatable, Decodable {
    var id: String
    var level: NetworkCheckLevel
    var title: String
    var value: String
    var detail: String

    enum CodingKeys: String, CodingKey { case id, level, title, value, detail }

    init(id: String, level: NetworkCheckLevel, title: String, value: String, detail: String = "") {
        self.id = id
        self.level = level
        self.title = title
        self.value = value
        self.detail = detail
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id) ?? UUID().uuidString
        level = (try? c.decodeIfPresent(NetworkCheckLevel.self, forKey: .level)) ?? .info
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        value = try c.decodeIfPresent(String.self, forKey: .value) ?? ""
        detail = try c.decodeIfPresent(String.self, forKey: .detail) ?? ""
    }
}

/// Result of `rc_diagnose_network`.
struct NetworkCheckReport: Equatable, Decodable {
    var ok: Bool
    var level: NetworkCheckLevel
    var summary: String
    var elapsedMs: Int
    var checks: [NetworkCheckItem]
    var plainText: String
    var aiContext: String

    enum CodingKeys: String, CodingKey {
        case ok, level, summary, elapsedMs = "elapsed_ms", checks, plainText = "plain_text"
        case aiContext = "ai_context"
    }

    init(
        ok: Bool,
        level: NetworkCheckLevel,
        summary: String,
        elapsedMs: Int,
        checks: [NetworkCheckItem],
        plainText: String,
        aiContext: String = ""
    ) {
        self.ok = ok
        self.level = level
        self.summary = summary
        self.elapsedMs = elapsedMs
        self.checks = checks
        self.plainText = plainText
        self.aiContext = aiContext
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ok = try c.decodeIfPresent(Bool.self, forKey: .ok) ?? false
        level = (try? c.decodeIfPresent(NetworkCheckLevel.self, forKey: .level)) ?? .error
        summary = try c.decodeIfPresent(String.self, forKey: .summary) ?? ""
        elapsedMs = try c.decodeIfPresent(Int.self, forKey: .elapsedMs) ?? 0
        checks = try c.decodeIfPresent([NetworkCheckItem].self, forKey: .checks) ?? []
        plainText = try c.decodeIfPresent(String.self, forKey: .plainText) ?? ""
        aiContext = try c.decodeIfPresent(String.self, forKey: .aiContext) ?? ""
    }

    /// True when the report includes an AI Diagnostic Context block (either embedded in
    /// `plainText` as emitted by `doctor.rs`, or provided separately in `aiContext`).
    var hasAiContext: Bool {
        if !aiContext.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return true
        }
        return plainText.contains("--- AI 诊断上下文") || plainText.contains("--- AI Diagnostic Context")
    }

    /// Full diagnostic report text ready for clipboard export, ensuring the AI Diagnostic
    /// Context block is always included without duplicating it when already embedded.
    var copyableReportText: String {
        let trimmedPlain = plainText.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedAi = aiContext.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmedAi.isEmpty {
            return plainText
        }
        if trimmedPlain.isEmpty {
            return aiContext
        }
        if plainText.contains(trimmedAi) {
            return plainText
        }
        let separator = plainText.hasSuffix("\n") ? "\n" : "\n\n"
        return plainText + separator + aiContext
    }
}

enum NetworkCheckPhase: Equatable {
    case idle
    case running
    case done(NetworkCheckReport)
    case failed(String)
}

/// What the network check needs from the device; field names follow the engine's
/// `AndroidNetInfo` (`android_version` carries the iOS version).
struct NetEnvInfo: Encodable, Equatable {
    var transport: String
    var hasVpn: Bool
    var vpnDefaultRoute: Bool? = nil
    var hasInternet: Bool
    var localV4: [String]
    var localV6: [String]
    var deviceModel: String
    var osVersion: String
    var appVersion: String
    var lang: String = "zh"

    enum CodingKeys: String, CodingKey {
        case transport, hasVpn = "has_vpn", vpnDefaultRoute = "vpn_default_route"
        case hasInternet = "has_internet", localV4 = "local_v4"
        case localV6 = "local_v6", deviceModel = "device_model", osVersion = "android_version"
        case appVersion = "app_version", lang
    }
}

struct MonitorInfo: Identifiable, Equatable, Decodable {
    var index: Int
    var name: String
    var x: Int
    var y: Int
    var width: Int
    var height: Int
    var primary: Bool
    var rotation: Int
    var displayID: String
    var hz: Int
    var isVirtual: Bool
    var kind: VirtualDisplayKind
    var slot: Int
    var dpiPercent: Int
    var dpiMinPercent: Int
    var dpiMaxPercent: Int
    var dpiSteps: [Int]
    /// The host's physical displays are off: its virtual ones are the whole desktop.
    var physicalOff: Bool
    /// The host can switch them off for this session.
    var canPhysicalOff: Bool

    var id: String { displayID.isEmpty ? "index:\(index)" : "display:\(displayID)" }

    var supportsDpiScaling: Bool {
        !displayID.isEmpty && dpiPercent > 0 && !dpiSteps.isEmpty
    }

    var scaleLabel: String? {
        dpiPercent > 0 ? "\(dpiPercent)%" : nil
    }

    var title: String {
        if isVirtual { return "虚拟屏 \(slot > 0 ? slot : index + 1)" }
        return primary ? "主屏 \(index + 1)" : "屏幕 \(index + 1)"
    }

    var detail: String {
        var parts = ["\(width)×\(height)", "\(hz) Hz"]
        if let scale = scaleLabel { parts.append(scale) }
        if let kind = kind.title { parts.append(kind) }
        return parts.joined(separator: " · ")
    }

    var shortRes: String {
        let s = min(width, height)
        if s >= 2160 { return "4K" }
        return s > 0 ? "\(s)p" : ""
    }

    enum CodingKeys: String, CodingKey {
        case index, name, x, y, width, height, primary, rotation, hz, kind, slot
        case displayID = "id", isVirtual = "is_virtual"
        case dpiPercent = "dpi_percent"
        case dpiMinPercent = "dpi_min_percent"
        case dpiMaxPercent = "dpi_max_percent"
        case dpiSteps = "dpi_steps"
        case physicalOff = "physical_off", canPhysicalOff = "can_physical_off"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        index = try c.decodeIfPresent(Int.self, forKey: .index) ?? 0
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        x = try c.decodeIfPresent(Int.self, forKey: .x) ?? 0
        y = try c.decodeIfPresent(Int.self, forKey: .y) ?? 0
        width = try c.decodeIfPresent(Int.self, forKey: .width) ?? 0
        height = try c.decodeIfPresent(Int.self, forKey: .height) ?? 0
        primary = try c.decodeIfPresent(Bool.self, forKey: .primary) ?? false
        rotation = try c.decodeIfPresent(Int.self, forKey: .rotation) ?? 0
        displayID = try c.decodeIfPresent(String.self, forKey: .displayID) ?? ""
        hz = try c.decodeIfPresent(Int.self, forKey: .hz) ?? 60
        isVirtual = try c.decodeIfPresent(Bool.self, forKey: .isVirtual) ?? false
        kind = VirtualDisplayKind(rawValue: try c.decodeIfPresent(Int.self, forKey: .kind) ?? 0) ?? .none
        slot = try c.decodeIfPresent(Int.self, forKey: .slot) ?? 0
        dpiPercent = try c.decodeIfPresent(Int.self, forKey: .dpiPercent) ?? 0
        dpiMinPercent = try c.decodeIfPresent(Int.self, forKey: .dpiMinPercent) ?? 0
        dpiMaxPercent = try c.decodeIfPresent(Int.self, forKey: .dpiMaxPercent) ?? 0
        dpiSteps = try c.decodeIfPresent([Int].self, forKey: .dpiSteps) ?? []
        physicalOff = try c.decodeIfPresent(Bool.self, forKey: .physicalOff) ?? false
        canPhysicalOff = try c.decodeIfPresent(Bool.self, forKey: .canPhysicalOff) ?? false
    }
}

struct PasteResponse: Decodable {
    var ok: Bool
    var message: String

    enum CodingKeys: String, CodingKey { case ok, message }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ok = try c.decodeIfPresent(Bool.self, forKey: .ok) ?? false
        message = try c.decodeIfPresent(String.self, forKey: .message) ?? "解析失败"
    }
}

/// LAN discovery targets for one IPv4 interface. iOS drops broadcasts unless the app has the
/// multicast entitlement (which needs Apple's approval), so besides the broadcast address the
/// app asks every host of the subnet directly; unicast only needs the local network permission.
enum Subnet {
    /// Largest sweep, in hosts. Bigger subnets fall back to the /24 around this device.
    static let maxHosts = 510

    static func targets(address: UInt32, netmask: UInt32) -> [UInt32] {
        var mask = netmask
        var hostCount = Int(~mask)
        if mask == 0 || hostCount > maxHosts + 1 {
            mask = 0xFFFF_FF00
            hostCount = 255
        }
        guard hostCount >= 2 else { return [] }
        let network = address & mask
        let broadcast = network | ~mask
        var out: [UInt32] = [broadcast]
        out.reserveCapacity(hostCount)
        var h = network &+ 1
        while h < broadcast {
            if h != address { out.append(h) }
            h &+= 1
        }
        return out
    }

    static func dotted(_ a: UInt32) -> String {
        "\((a >> 24) & 0xFF).\((a >> 16) & 0xFF).\((a >> 8) & 0xFF).\(a & 0xFF)"
    }
}

/// Intensity tier for tactile feedback across touch gestures, keys/wheels, and UI controls.
enum HapticLevel: String, CaseIterable, Codable, Equatable {
    case off, light, medium, strong

    func next() -> HapticLevel {
        switch self {
        case .off: return .light
        case .light: return .medium
        case .medium: return .strong
        case .strong: return .off
        }
    }

    func label(isEnglish: Bool) -> String {
        switch self {
        case .off: return isEnglish ? "Off" : "无"
        case .light: return isEnglish ? "Light" : "轻"
        case .medium: return isEnglish ? "Medium" : "中"
        case .strong: return isEnglish ? "Strong" : "强"
        }
    }
}

/// Floating fullscreen capsule size preset.
enum CapsuleSize: String, Codable, CaseIterable, Equatable, Hashable {
    case small
    case medium
    case large

    var scale: CGFloat {
        switch self {
        case .small: return 1.0
        case .medium: return 1.18
        case .large: return 1.36
        }
    }

    func label(isEnglish: Bool) -> String {
        switch self {
        case .small: return isEnglish ? "Small" : "小"
        case .medium: return isEnglish ? "Medium" : "中"
        case .large: return isEnglish ? "Large" : "大"
        }
    }
}

/// User preferences for touch ripples, haptics, floating wheel controls, and Auto-IME triggers.
struct FeedbackPrefs: Equatable, Codable {
    var trackpadRipple: Bool = true
    var trackpadHoldRing: Bool = true
    var trackpadHaptic: HapticLevel = .light
    var directRipple: Bool = true
    var directHoldRing: Bool = true
    var directHaptic: HapticLevel = .light
    var nativeTouchHaptic: HapticLevel = .light
    var keyboardWheelHaptic: HapticLevel = .light
    var uiHaptic: HapticLevel = .light
    var showScrollWheel: Bool = true
    var showPanWheel: Bool = true
    var threeFingerAutoIme: Bool = true
    var tapTextAutoIme: Bool = true
    var capsuleSize: CapsuleSize = .medium

    static let defaults = FeedbackPrefs()

    var isDefault: Bool { self == Self.defaults }

    func hasHoldCueWarning() -> Bool {
        (!trackpadHoldRing && trackpadHaptic == .off) || (!directHoldRing && directHaptic == .off)
    }
}

extension FeedbackPrefs {

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        trackpadRipple = try c.decodeIfPresent(Bool.self, forKey: .trackpadRipple) ?? true
        trackpadHoldRing = try c.decodeIfPresent(Bool.self, forKey: .trackpadHoldRing) ?? true
        trackpadHaptic = try c.decodeIfPresent(HapticLevel.self, forKey: .trackpadHaptic) ?? .light
        directRipple = try c.decodeIfPresent(Bool.self, forKey: .directRipple) ?? true
        directHoldRing = try c.decodeIfPresent(Bool.self, forKey: .directHoldRing) ?? true
        directHaptic = try c.decodeIfPresent(HapticLevel.self, forKey: .directHaptic) ?? .light
        nativeTouchHaptic = try c.decodeIfPresent(HapticLevel.self, forKey: .nativeTouchHaptic) ?? .light
        keyboardWheelHaptic = try c.decodeIfPresent(HapticLevel.self, forKey: .keyboardWheelHaptic) ?? .light
        uiHaptic = try c.decodeIfPresent(HapticLevel.self, forKey: .uiHaptic) ?? .light
        showScrollWheel = try c.decodeIfPresent(Bool.self, forKey: .showScrollWheel) ?? true
        showPanWheel = try c.decodeIfPresent(Bool.self, forKey: .showPanWheel) ?? true
        threeFingerAutoIme = try c.decodeIfPresent(Bool.self, forKey: .threeFingerAutoIme) ?? true
        tapTextAutoIme = try c.decodeIfPresent(Bool.self, forKey: .tapTextAutoIme) ?? true
        capsuleSize = try c.decodeIfPresent(CapsuleSize.self, forKey: .capsuleSize) ?? .medium
    }
}
