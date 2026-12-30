import SwiftUI
import UIKit

/// Device name, connection preferences, primary relay, network check and app info.
struct SettingsSheet: View {
    private enum ActiveSheet: Identifiable {
        case relayScanner
        case unlockCredential(DeviceItem)
        case easyTierScanner
        case easyTierNodes
        case easyTierShare(String)

        var id: String {
            switch self {
            case .relayScanner: return "relayScanner"
            case .unlockCredential(let device): return "unlock:\(device.id)"
            case .easyTierScanner: return "easyTierScanner"
            case .easyTierNodes: return "easyTierNodes"
            case .easyTierShare: return "easyTierShare"
            }
        }
    }

    @ObservedObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var saved = false
    @State private var idCopied = false
    @State private var activeSheet: ActiveSheet?
    @State private var easyTierPeers: [EasyTierRoom.Peer] = []
    @State private var scannedEasyTierCode: String?
    @State private var pendingEasyTierCode: String?
    @State private var relayCode = ""
    @State private var addingRelay = false
    @State private var relayFeedback: Feedback?
    @State private var releaseNotesPayload: ReleaseNotesPayload?
    @FocusState private var nameFocused: Bool
    @AppStorage(AppAppearance.storageKey) private var appearance = AppAppearance.system

    private var relayOnlyBinding: Binding<Bool> {
        Binding(get: { model.relayOnly }, set: { model.setRelayOnly($0) })
    }

    private var touchModeBinding: Binding<TouchMode> {
        Binding(get: { model.defaultTouchMode }, set: { model.setDefaultTouchMode($0) })
    }

    private var languageBinding: Binding<AppLanguage> {
        Binding(get: { model.appLanguage }, set: { model.setAppLanguage($0) })
    }

    private var shortLocalId: String {
        let id = model.localDeviceId
        guard id.count > 18 else { return id }
        return "\(id.prefix(8))…\(id.suffix(8))"
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent {
                        TextField(model.modelName, text: $name)
                            .multilineTextAlignment(.trailing)
                            .focused($nameFocused)
                            .onSubmit(save)
                            .submitLabel(.done)
                            .accessibilityLabel(MobileUiStrings.settingsDeviceNameLabel(isChinese: !model.isEnglish))
                            .accessibilityHint(model.tr("留空时使用 \(model.modelName)", "Uses \(model.modelName) when left empty"))
                    } label: {
                        Label(MobileUiStrings.settingsDeviceNameLabel(isChinese: !model.isEnglish), systemImage: "ipad.and.iphone")
                    }
                    if !model.localDeviceId.isEmpty {
                        LabeledContent {
                            HStack(spacing: Theme.Spacing.s) {
                                Text(shortLocalId)
                                    .font(.system(.footnote, design: .monospaced))
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                                Button(idCopied ? model.tr("已复制", "Copied") : MobileUiStrings.settingsCopyBtn(isChinese: !model.isEnglish)) {
                                    UIPasteboard.general.string = model.localDeviceId
                                    idCopied = true
                                    UIAccessibility.post(notification: .announcement, argument: model.tr("已复制完整本机 ID", "Copied full device ID"))
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                                .disabled(idCopied)
                            }
                        } label: {
                            Label(MobileUiStrings.settingsDeviceIdLabel(isChinese: !model.isEnglish), systemImage: "number")
                        }
                    }
                } header: {
                    Text(MobileUiStrings.settingsSecThisDevice(isChinese: !model.isEnglish))
                } footer: {
                    Text(saved ? model.tr("已保存设备名称", "Device name saved") : model.tr("电脑上看到的这台设备的名称，最多 \(AppModel.maxNameLength) 个字，留空则使用设备型号", "Name shown to computers (up to \(AppModel.maxNameLength) chars; leave empty for model name)"))
                }

                Section(MobileUiStrings.settingsSecAppearance(isChinese: !model.isEnglish)) {
                    Picker(selection: $appearance) {
                        Text(MobileUiStrings.settingsThemeSystem(isChinese: !model.isEnglish)).tag(AppAppearance.system)
                        Text(MobileUiStrings.settingsThemeLight(isChinese: !model.isEnglish)).tag(AppAppearance.light)
                        Text(MobileUiStrings.settingsThemeDark(isChinese: !model.isEnglish)).tag(AppAppearance.dark)
                    } label: {
                        Label(MobileUiStrings.settingsThemeTitle(isChinese: !model.isEnglish), systemImage: "circle.lefthalf.filled")
                    }
                    Picker(selection: languageBinding) {
                        ForEach(AppLanguage.allCases) { lang in
                            Text(lang.label(isEnglish: model.isEnglish)).tag(lang)
                        }
                    } label: {
                        Label(MobileUiStrings.settingsLangTitle(isChinese: !model.isEnglish), systemImage: "globe")
                    }
                }

                Section {
                    Toggle(isOn: Binding(get: { model.publicRelays }, set: model.setPublicRelays)) {
                        VStack(alignment: .leading) {
                            Text(MobileUiStrings.settingsPublicRelaysTitle(isChinese: zh))
                            Text(MobileUiStrings.settingsPublicRelaysDesc(isChinese: zh))
                                .font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                    if model.ownRelayCount > 0 {
                        Toggle(isOn: relayOnlyBinding) {
                            Label(model.tr("只走中转", "Relay Only"), systemImage: "arrow.triangle.branch")
                        }
                    }
                    Picker(selection: touchModeBinding) {
                        Text(model.tr("触控板", "Trackpad")).tag(TouchMode.trackpad)
                        Text(model.tr("直触", "Direct")).tag(TouchMode.direct)
                    } label: {
                        Label(model.tr("默认触控模式", "Default Touch Mode"), systemImage: "hand.point.up.left")
                    }
                } header: {
                    Text(model.tr("连接", "Connection"))
                } footer: {
                    Text(connectionFooter)
                }

                Section {
                    Toggle(isOn: Binding(get: { model.audioEnabled }, set: model.setAudioEnabled)) {
                        Label(model.tr("允许播放电脑声音", "Play Computer Audio"), systemImage: "speaker.wave.2")
                    }
                } header: {
                    Text(MobileUiStrings.audioFsAudio(isChinese: !model.isEnglish))
                } footer: {
                    Text(model.tr(
                        "开启后可在远程会话中调节本机播放音量。关闭不影响电脑自身的音量。",
                        "When enabled, you can adjust playback volume during a session without changing the computer's own volume."
                    ))
                }

                Section {
                    Toggle(isOn: Binding(get: { model.clipboardSyncEnabled }, set: model.setClipboardSyncEnabled)) {
                        Label(model.tr("剪贴板双向同步", "Clipboard Sync"), systemImage: "doc.on.clipboard")
                    }
                    if model.clipboardSyncEnabled {
                        Toggle(isOn: Binding(get: { model.clipboardAutoPush }, set: model.setClipboardAutoPush)) {
                            Label(model.tr("切回前台自动发送到电脑", "Auto-Send on Foreground"), systemImage: "arrow.up.doc")
                        }
                    }
                } header: {
                    Text(model.tr("剪贴板", "Clipboard"))
                } footer: {
                    Text(model.tr(
                        "与电脑双向同步文字和图片。若不希望 iOS 每次询问粘贴权限，可在系统「设置 → Remote Control → 从其他 App 粘贴」中设为「允许」。",
                        "Syncs text and images both ways. To skip iOS paste prompts, set Paste from Other Apps to Allow in iOS Settings."
                    ))
                }

                AutoUnlockSettingsSection(model: model) { device in
                    activeSheet = .unlockCredential(device)
                }

                ownRelaysSection

                EasyTierSettingsSection(
                    model: model, peers: $easyTierPeers, pendingScannedCode: $pendingEasyTierCode,
                    onScanQR: { activeSheet = .easyTierScanner },
                    onEditNodes: { activeSheet = .easyTierNodes },
                    onShareCode: { activeSheet = .easyTierShare($0) }
                )

                NetworkCheckSection(model: model)

                Section(MobileUiStrings.settingsSecAbout(isChinese: !model.isEnglish)) {
                    LabeledContent {
                        Text(Self.version)
                    } label: {
                        Label(model.tr("版本", "Version"), systemImage: "info.circle")
                    }
                    Button {
                        releaseNotesPayload = model.currentReleaseNotesPayload()
                    } label: {
                        HStack {
                            Label(model.tr("更新日志", "Release Notes"), systemImage: "doc.text")
                                .foregroundStyle(.primary)
                            Spacer(minLength: 0)
                            Image(systemName: "chevron.right")
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(.tertiary)
                        }
                    }
                    UpdateCheckRow(model: model) { release in
                        releaseNotesPayload = model.availableReleaseNotesPayload(for: release)
                    }
                }
            }
            .navigationTitle(MobileUiStrings.commonSettings(isChinese: !model.isEnglish))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(model.tr("完成", "Done"), action: saveAndClose)
                }
            }
            // One-parameter onChange: the iOS 17 variants are unavailable on the iOS 16 target.
            .onChange(of: name) { value in
                if value.count > AppModel.maxNameLength {
                    name = String(value.prefix(AppModel.maxNameLength))
                }
                saved = false
            }
            .onChange(of: nameFocused) { focused in
                if !focused { save() }
            }
            .task(id: saved) {
                guard saved else { return }
                try? await Task.sleep(nanoseconds: 1_500_000_000)
                if !Task.isCancelled { saved = false }
            }
            .task(id: idCopied) {
                guard idCopied else { return }
                try? await Task.sleep(nanoseconds: 1_500_000_000)
                if !Task.isCancelled { idCopied = false }
            }
        }
        .sheet(item: $activeSheet, onDismiss: {
            pendingEasyTierCode = scannedEasyTierCode
            scannedEasyTierCode = nil
        }) { sheet in
            Group {
                switch sheet {
                case .relayScanner:
                    PairingScannerSheet(uiHapticLevel: model.feedbackPrefs.uiHaptic, onCode: { code in
                        relayCode = code
                        relayFeedback = nil
                        activeSheet = nil
                    }, openSettings: model.openAppSettings)
                case .unlockCredential(let device):
                    UnlockCredentialSheet(model: model, device: device) {
                        activeSheet = nil
                    }
                case .easyTierScanner:
                    PairingScannerSheet(uiHapticLevel: model.feedbackPrefs.uiHaptic, onCode: { code in
                        scannedEasyTierCode = code
                        activeSheet = nil
                    }, openSettings: model.openAppSettings)
                case .easyTierNodes:
                    EasyTierNodesSheet(model: model, peers: $easyTierPeers)
                case .easyTierShare(let code):
                    EasyTierRoomShareSheet(model: model, code: code)
                }
            }
            .modifier(AppAppearanceModifier())
        }
        .overlay {
            ReleaseNotesOverlay(
                payload: releaseNotesPayload,
                isEnglish: model.isEnglish
            ) {
                releaseNotesPayload = nil
            }
        }
        .onAppear {
            name = model.customName
            model.probeOwnRelays(watch: true)
        }
        .onDisappear {
            save()
            model.probeOwnRelays(watch: false)
        }
    }

    private var connectionFooter: String {
        let touch = model.tr(
            "触控板：像笔记本触控板一样移动光标；直触：点哪按哪。",
            "Trackpad: move the cursor like a laptop trackpad; Direct: tap where you want to click."
        )
        return model.ownRelayCount > 0
            ? model.tr(
                "只走中转：优先经自建中转连接（未设首选且中转不可用时自动切回自动线路；设首选后可锁定测试）。",
                "Relay Only: prefers private relays (falls back to Auto if unreachable unless a primary relay is set to lock it). "
            ) + touch
            : touch
    }

    private var zh: Bool { !model.isEnglish }

    private var ownRelaysSection: some View {
        Section {
            ForEach(model.ownRelays) { relay in
                if relay.pendingRemove {
                    HStack {
                        Text(MobileUiStrings.settingsRelayRemovedPrefix(isChinese: zh) + relay.shortHost)
                        Spacer()
                        Button(MobileUiStrings.settingsRelayUndo(isChinese: zh)) {
                            model.undoRemoveOwnRelay(relay.url)
                        }
                        .buttonStyle(.borderless)
                    }
                } else {
                    ownRelayRow(relay)
                }
            }
            if model.ownRelays.isEmpty {
                Text(MobileUiStrings.settingsRelayEmptyHint(isChinese: zh))
                    .font(.footnote).foregroundStyle(.secondary)
            }
            DisclosureGroup(MobileUiStrings.settingsRelayAddRow(isChinese: zh)) {
                TextField(MobileUiStrings.settingsRelayCodeHint(isChinese: zh), text: $relayCode, axis: .vertical)
                    .lineLimit(1...3)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                HStack {
                    PasteButton(payloadType: String.self) { strings in
                        if let first = strings.first { relayCode = first }
                    }
                    .accessibilityLabel(MobileUiStrings.settingsRelayPasteBtn(isChinese: zh))
                    Button(MobileUiStrings.settingsRelayScanBtn(isChinese: zh)) { activeSheet = .relayScanner }
                    Spacer()
                    Button(addingRelay ? MobileUiStrings.settingsRelayAddingBtn(isChinese: zh)
                                       : MobileUiStrings.settingsRelayAddBtn(isChinese: zh), action: addRelay)
                        .disabled(relayCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                if let relayFeedback {
                    PasteFeedbackRow(feedback: relayFeedback).font(.footnote)
                }
            }
            .disabled(addingRelay)
        } header: {
            HStack {
                Text(MobileUiStrings.settingsSecPrivateRelays(isChinese: zh))
                Spacer()
                Button(model.relayProbeRunning ? MobileUiStrings.settingsRelayProbing(isChinese: zh)
                                               : MobileUiStrings.settingsRelayReprobe(isChinese: zh)) {
                    model.probeOwnRelays()
                }
                .disabled(model.relayProbeRunning || model.ownRelayCount == 0)
            }
        } footer: {
            if !model.publicRelays && model.ownRelayCount == 0 {
                Text(MobileUiStrings.settingsRelayAllDisabledNotice(isChinese: zh))
            }
        }
    }

    private func addRelay() {
        addingRelay = true
        relayFeedback = nil
        model.claimOwnRelay(relayCode.trimmingCharacters(in: .whitespacesAndNewlines)) { result in
            addingRelay = false
            relayFeedback = result
            if result.ok { relayCode = "" }
            UIAccessibility.post(notification: .announcement, argument: result.message)
        }
    }

    private func ownRelayRow(_ relay: OwnRelay) -> some View {
        let color: Color
        switch relay.state {
        case .home, .on: color = .green
        case .pdown, .down, .fail: color = .orange
        case .off, .wait: color = .secondary
        }
        let statusColor: Color
        switch relay.state {
        case .pdown, .down, .fail: statusColor = .orange
        default: statusColor = .secondary
        }
        return HStack(spacing: 8) {
            Circle().fill(color).frame(width: 7, height: 7).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(relay.shortHost)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(relay.enabled ? .primary : .secondary)
                    .lineLimit(1)
                Text(relay.statusText(isChinese: zh))
                    .font(.caption)
                    .foregroundStyle(statusColor)
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
            if relay.enabled {
                let primaryLabel = relay.primary ? (zh ? "首选" : "Primary") : (zh ? "设首选" : "Pin")
                Button {
                    model.setPrimaryRelay(relay.primary ? "" : relay.url)
                } label: {
                    Text(primaryLabel)
                        .font(.caption.weight(.medium))
                        .foregroundStyle(relay.primary ? Color.accentColor : Color.secondary)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(
                            Capsule().fill(relay.primary ? Color.accentColor.opacity(0.16) : Color.secondary.opacity(0.12))
                        )
                }
                .buttonStyle(.plain)
                .accessibilityLabel(relay.primary ? MobileUiStrings.settingsRelayClearPrimary(isChinese: zh)
                                                  : MobileUiStrings.settingsRelaySetPrimary(isChinese: zh))
            }
            Toggle("", isOn: Binding(get: { relay.enabled }, set: { model.setOwnRelayEnabled(relay.url, enabled: $0) }))
                .labelsHidden()
                .accessibilityLabel(relay.shortHost)
            Button(role: .destructive) {
                model.removeOwnRelay(relay.url)
            } label: {
                Image(systemName: "xmark")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.tertiary)
                    .frame(width: 24, height: 24)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(MobileUiStrings.settingsRelayRemove(isChinese: zh))
        }
        .padding(.vertical, 2)
        .swipeActions(edge: .trailing) {
            Button(MobileUiStrings.settingsRelayRemove(isChinese: zh), role: .destructive) {
                model.removeOwnRelay(relay.url)
            }
        }
    }

    /// Saves the name; "已保存" shows only when it really changed.
    private func save() {
        let before = model.customName
        model.setDeviceName(name)
        if model.customName != before { saved = true }
        // Show what was stored (trimmed, tabs removed, cut to the limit).
        if name != model.customName && !(model.customName.isEmpty && name == model.modelName) {
            name = model.customName
        }
    }

    private func saveAndClose() {
        save()
        dismiss()
    }

    private static var version: String {
        let v = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let b = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        return "\(v) (\(b))"
    }
}

/// Read-only network check (IPv6, NAT, relays), collapsible with a copyable report.
struct NetworkCheckSection: View {
    @ObservedObject var model: AppModel
    @State private var copied = false
    @State private var aiCopied = false
    @State private var collapsed = false

    private var hasItems: Bool {
        if case .done(let report) = model.networkCheck { return !report.checks.isEmpty }
        return false
    }

    var body: some View {
        Section {
            HStack(spacing: Theme.Spacing.m) {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(MobileUiStrings.settingsNetCheckTitle(isChinese: !model.isEnglish))
                        Text(statusLine)
                            .font(.footnote)
                            .foregroundStyle(statusColor)
                    }
                } icon: {
                    Image(systemName: "stethoscope")
                }
                Spacer(minLength: 0)
                actions
            }
            if model.localNetworkDenied {
                localNetworkRow
            }
            if case .done(let report) = model.networkCheck, !collapsed {
                ForEach(report.checks) { item in
                    checkRow(item)
                }
                if !report.plainText.isEmpty {
                    HStack(spacing: Theme.Spacing.s) {
                        Spacer()
                        if DoctorReportAdapter.aiContextOnly(report) != nil {
                            Button(
                                aiCopied ? model.tr("已复制 AI 上下文", "AI Context Copied") : model.tr("复制 AI 诊断上下文", "Copy AI Context"),
                                action: copyAiContext
                            )
                            .buttonStyle(.bordered)
                            .disabled(aiCopied)
                        }
                        Button(copied ? model.tr("已复制", "Copied") : MobileUiStrings.settingsNetCheckCopyReport(isChinese: !model.isEnglish), action: copyReport)
                            .buttonStyle(.bordered)
                            .disabled(copied)
                    }
                }
            }
        } header: {
            Text(MobileUiStrings.settingsSecNetwork(isChinese: !model.isEnglish))
        } footer: {
            Text(model.tr(
                "仅作只读检测，不会修改这台设备的网络设置；连不上或延迟高时可复制诊断报告排查",
                "Read-only diagnostics; never changes device network settings. Copy the report for troubleshooting if needed."
            ))
        }
        .onChange(of: model.networkCheck) { phase in
            if case .running = phase {
                collapsed = false
                copied = false
                aiCopied = false
            }
        }
        .task(id: copied) {
            guard copied else { return }
            do {
                try await Task.sleep(nanoseconds: 1_600_000_000)
                copied = false
            } catch {
                // A new report or dismissal cancels the confirmation.
            }
        }
        .task(id: aiCopied) {
            guard aiCopied else { return }
            do {
                try await Task.sleep(nanoseconds: 1_600_000_000)
                aiCopied = false
            } catch {
            }
        }
    }

    @ViewBuilder
    private var actions: some View {
        switch model.networkCheck {
        case .idle:
            Button(MobileUiStrings.settingsNetCheckStart(isChinese: !model.isEnglish)) { model.runNetworkCheck() }
                .buttonStyle(.bordered)
        case .running:
            ProgressView()
                .accessibilityHidden(true)
        case .done:
            HStack(spacing: Theme.Spacing.s) {
                if hasItems {
                    Button {
                        withAnimation(Theme.Motion.quick) { collapsed.toggle() }
                    } label: {
                        Text(collapsed ? model.tr("展开", "Show") : model.tr("收起", "Hide"))
                    }
                    .buttonStyle(.bordered)
                    .accessibilityLabel(collapsed ? model.tr("展开诊断详情", "Show diagnostics") : model.tr("收起诊断详情", "Hide diagnostics"))
                }
                Button(MobileUiStrings.settingsNetCheckRetest(isChinese: !model.isEnglish)) { model.runNetworkCheck() }
                    .buttonStyle(.bordered)
                    .accessibilityLabel(model.tr("重新检测", "Run diagnostics again"))
            }
        case .failed:
            Button(MobileUiStrings.commonRetry(isChinese: !model.isEnglish)) { model.runNetworkCheck() }
                .buttonStyle(.bordered)
        }
    }

    private var statusLine: String {
        switch model.networkCheck {
        case .idle:
            return MobileUiStrings.settingsNetCheckIdle(isChinese: !model.isEnglish)
        case .running:
            return model.tr("正在检测，约 3–5 秒…", "Running diagnostics (~3–5s)…")
        case .done(let report):
            let sec = String(format: "%.1f", Double(report.elapsedMs) / 1000)
            let base = if model.localNetworkDenied && report.level == .ok {
                model.tr("本地网络权限未开启（局域网直连受限）", "Local Network permission is off (LAN limited)")
            } else if model.localNetworkDenied {
                "\(report.summary) · " + model.tr("本地网络权限未开启", "Local Network off")
            } else {
                report.summary
            }
            return "\(base) · \(sec) " + model.tr("秒", "s")
        case .failed(let message):
            return model.tr("检测失败：\(message)", "Failed: \(message)")
        }
    }

    /// The app toast lives on the session screen, so the copy confirms here instead.
    private func copyReport() {
        model.copyNetworkReport()
        copied = true
        UIAccessibility.post(notification: .announcement, argument: model.tr("已复制诊断报告", "Diagnostic report copied"))
    }

    private func copyAiContext() {
        guard model.copyNetworkAiContext() else { return }
        aiCopied = true
        UIAccessibility.post(notification: .announcement, argument: model.tr("已复制 AI 诊断上下文", "AI diagnostic context copied"))
    }

    /// iOS-only check: Local Network access (the shared engine cannot see it).
    private var localNetworkRow: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline) {
                Image(systemName: Self.symbol(.warn))
                    .foregroundStyle(Self.color(.warn))
                    .accessibilityLabel(Self.levelName(.warn, isEnglish: model.isEnglish))
                Text(model.tr("本地网络权限", "Local Network Permission"))
                Spacer(minLength: Theme.Spacing.s)
                Text(model.tr("未开启", "Off"))
                    .foregroundStyle(.secondary)
            }
            Text(model.tr(
                "局域网发现和同一网络下的直连都会失败。请在「设置 › 隐私与安全性 › 本地网络」中打开 Remote Control。",
                "LAN discovery and same-network direct connections will fail. Enable Remote Control in Settings › Privacy & Security › Local Network."
            ))
                .font(.footnote)
                .foregroundStyle(.secondary)
            Button(model.tr("前往设置", "Open Settings"), action: model.openAppSettings)
                .buttonStyle(.bordered)
        }
    }

    private var statusColor: Color {
        switch model.networkCheck {
        case .done(let report):
            if model.localNetworkDenied && report.level == .ok {
                return Self.color(.warn)
            }
            return Self.color(report.level)
        case .failed: return .red
        default: return .secondary
        }
    }

    private func checkRow(_ item: NetworkCheckItem) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline) {
                Image(systemName: Self.symbol(item.level))
                    .foregroundStyle(Self.color(item.level))
                    .accessibilityLabel(Self.levelName(item.level, isEnglish: model.isEnglish))
                Text(item.title)
                Spacer(minLength: Theme.Spacing.s)
                Text(item.value)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.trailing)
            }
            if !item.detail.isEmpty {
                Text(item.detail)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }

    static func color(_ level: NetworkCheckLevel) -> Color {
        switch level {
        case .ok: return .green
        case .info: return .secondary
        case .warn: return .orange
        case .error: return .red
        }
    }

    static func symbol(_ level: NetworkCheckLevel) -> String {
        switch level {
        case .ok: return "checkmark.circle.fill"
        case .info: return "info.circle.fill"
        case .warn: return "exclamationmark.triangle.fill"
        case .error: return "xmark.octagon.fill"
        }
    }

    static func levelName(_ level: NetworkCheckLevel, isEnglish: Bool = false) -> String {
        switch level {
        case .ok: return isEnglish ? "OK" : "正常"
        case .info: return isEnglish ? "Info" : "信息"
        case .warn: return isEnglish ? "Warning" : "注意"
        case .error: return isEnglish ? "Error" : "异常"
        }
    }
}

/// Manual check against GitHub Releases (`ios-v*` tags); opens the release page in Safari to
/// download the latest IPA for sideloading.
struct UpdateCheckRow: View {
    @ObservedObject var model: AppModel
    var onShowNotes: ((AppReleaseInfo) -> Void)? = nil
    @Environment(\.openURL) private var openURL

    var body: some View {
        HStack(spacing: Theme.Spacing.m) {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text(model.tr("检查更新", "Check for Updates"))
                    Text(statusText)
                        .font(.footnote)
                        .foregroundStyle(statusColor)
                }
            } icon: {
                Image(systemName: "arrow.down.circle")
            }
            Spacer(minLength: 0)
            actionButton
        }
    }

    private var zh: Bool { !model.isEnglish }

    @ViewBuilder
    private var actionButton: some View {
        switch model.updatePhase {
        case .idle, .upToDate:
            checkSplitButton(title: model.tr("检查", "Check"))
        case .checking:
            ProgressView()
                .accessibilityHidden(true)
        case .available(let release):
            HStack(spacing: Theme.Spacing.xs) {
                if let onShowNotes {
                    Button(model.tr("日志", "Notes")) { onShowNotes(release) }
                        .buttonStyle(.bordered)
                }
                Button(model.tr("前往下载", "Download")) { openURL(release.htmlURL) }
                    .buttonStyle(.borderedProminent)
            }
        case .failed:
            checkSplitButton(title: MobileUiStrings.commonRetry(isChinese: zh))
        }
    }

    private func checkSplitButton(title: String) -> some View {
        HStack(spacing: 4) {
            Button(title) { model.checkForUpdates() }
                .buttonStyle(.bordered)
            Menu {
                channelMenuItem(
                    channel: .prerelease,
                    title: MobileUiStrings.settingsUpdChannelPrerelease(isChinese: zh),
                    desc: MobileUiStrings.settingsUpdChannelPrereleaseDesc(isChinese: zh)
                )
                channelMenuItem(
                    channel: .stable,
                    title: MobileUiStrings.settingsUpdChannelStable(isChinese: zh),
                    desc: MobileUiStrings.settingsUpdChannelStableDesc(isChinese: zh)
                )
            } label: {
                Image(systemName: "chevron.down")
                    .font(.caption.weight(.semibold))
                    .frame(minHeight: 16)
            }
            .buttonStyle(.bordered)
            .accessibilityLabel(model.tr("选择更新频道", "Select update channel"))
        }
    }

    private func channelMenuItem(channel: UpdateChannel, title: String, desc: String) -> some View {
        Button {
            model.checkForUpdates(channel: channel)
        } label: {
            Text(title)
            Text(desc)
            if model.updateChannel == channel {
                Image(systemName: "checkmark")
            }
        }
    }

    private var statusText: String {
        switch model.updatePhase {
        case .idle:
            return model.tr("手动检查 GitHub 最新版本", "Check GitHub for the latest release")
        case .checking:
            return MobileUiStrings.settingsUpdChecking(isChinese: zh)
        case .upToDate(let channel):
            let currentIsPre = AppUpdateParser.isPrereleaseVersion(AppModel.appVersion)
            switch channel {
            case .stable:
                return currentIsPre
                    ? MobileUiStrings.settingsUpdUpToDateOnPrerelease(isChinese: zh)
                    : MobileUiStrings.settingsUpdUpToDateStable(isChinese: zh)
            case .prerelease:
                return currentIsPre
                    ? MobileUiStrings.settingsUpdUpToDatePrerelease(isChinese: zh)
                    : MobileUiStrings.settingsUpdUpToDate(isChinese: zh)
            }
        case .available(let release):
            let prefix = release.isPrerelease
                ? MobileUiStrings.settingsUpdFoundPrereleasePrefix(isChinese: zh)
                : MobileUiStrings.settingsUpdFoundStablePrefix(isChinese: zh)
            return prefix + release.version
        case .failed(let message):
            return message
        }
    }

    private var statusColor: Color {
        switch model.updatePhase {
        case .available: return .accentColor
        case .upToDate: return .green
        case .failed: return .red
        default: return .secondary
        }
    }
}

/// Manages per-host Windows Auto-Unlock credentials stored in the iOS Keychain.
struct AutoUnlockSettingsSection: View {
    @ObservedObject var model: AppModel
    let onEdit: (DeviceItem) -> Void

    var body: some View {
        let pairedWindows = model.devices.filter(\.unlockSettings)
        Section {
            if pairedWindows.isEmpty {
                Text(model.tr("暂无已配对电脑", "No paired computers yet"))
                    .foregroundStyle(.secondary)
            } else {
                ForEach(pairedWindows) { device in
                    let meta = model.unlockCredentials[device.id]
                    HStack(spacing: Theme.Spacing.s) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(device.displayName)
                                .lineLimit(1)
                            if let meta {
                                Text(meta.isPin ? model.tr("已保存 PIN", "PIN saved") : model.tr("已保存密码", "Password saved"))
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            } else {
                                Text(model.tr("未设置", "Not configured"))
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        Spacer(minLength: Theme.Spacing.s)
                        if let meta {
                            Toggle("", isOn: Binding(
                                get: { meta.auto },
                                set: { model.setUnlockCredentialAuto(hostId: device.id, auto: $0) }
                            ))
                            .labelsHidden()
                            .accessibilityLabel(model.tr("自动解锁 \(device.displayName)", "Auto-unlock \(device.displayName)"))
                        }
                        Button(meta == nil ? model.tr("设置", "Set") : model.tr("修改", "Edit")) {
                            onEdit(device)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        if meta != nil {
                            Button(role: .destructive) {
                                model.removeUnlockCredential(hostId: device.id)
                            } label: {
                                Label(model.tr("删除", "Remove"), systemImage: "trash")
                            }
                        }
                    }
                }
            }
        } header: {
            Text(model.tr("自动解锁", "Auto-Unlock"))
        } footer: {
            Text(model.tr(
                "凭据仅保存在本机钥匙串中，不随 iCloud 备份。Windows 主机需安装后台服务，并授予此会话隐私控制权限。",
                "Credentials stay in this device’s Keychain and are excluded from iCloud backups. The Windows host needs the background service and must allow privacy controls for this session."
            ))
        }
    }
}

/// Modal editor for a single host's Auto-Unlock PIN or password, hosted outside `Form`.
private struct UnlockCredentialSheet: View {
    @ObservedObject var model: AppModel
    let device: DeviceItem
    let onDismiss: () -> Void
    @State private var secret = ""
    @State private var isPin: Bool
    @State private var autoUnlock: Bool
    @State private var saveFailed = false

    init(model: AppModel, device: DeviceItem, onDismiss: @escaping () -> Void) {
        self.model = model
        self.device = device
        self.onDismiss = onDismiss
        let meta = model.unlockCredentials[device.id]
        _isPin = State(initialValue: meta?.isPin ?? true)
        _autoUnlock = State(initialValue: meta?.auto ?? true)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section(device.displayName) {
                    Picker(model.tr("凭据类型", "Credential Type"), selection: $isPin) {
                        Text("PIN").tag(true)
                        Text(model.tr("密码", "Password")).tag(false)
                    }
                    .pickerStyle(.segmented)

                    SecureField(
                        isPin ? model.tr("输入 Windows PIN", "Enter Windows PIN") : model.tr("输入 Windows 密码", "Enter Windows Password"),
                        text: $secret
                    )
                    .textContentType(.password)

                    Toggle(model.tr("锁屏时自动解锁", "Unlock automatically when locked"), isOn: $autoUnlock)

                    if saveFailed {
                        Text(model.tr("无法保存到钥匙串，请重试", "Could not save to Keychain. Please try again."))
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }

                if model.unlockCredentials[device.id] != nil {
                    Section {
                        Button(role: .destructive) {
                            model.removeUnlockCredential(hostId: device.id)
                            onDismiss()
                        } label: {
                            Label(model.tr("移除已保存凭据", "Remove Saved Credential"), systemImage: "trash")
                        }
                    }
                }
            }
            .navigationTitle(model.tr("解锁凭据", "Unlock Credential"))
            .navigationBarTitleDisplayMode(.inline)
            .onChange(of: secret) { _ in saveFailed = false }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(MobileUiStrings.commonCancel(isChinese: !model.isEnglish), action: onDismiss)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(model.tr("保存", "Save")) {
                        if model.saveUnlockCredential(hostId: device.id, secret: secret, isPin: isPin, auto: autoUnlock) {
                            onDismiss()
                        } else {
                            saveFailed = true
                        }
                    }
                    .disabled(secret.isEmpty)
                }
            }
        }
    }
}
