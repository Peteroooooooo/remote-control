import PhotosUI
import QuickLook
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Floating session controls and their existing detail pages.
struct SessionControlCenter: View {
    @ObservedObject var model: AppModel
    @ObservedObject var screen: ScreenController
    @ObservedObject var gamepads: GamepadController
    @ObservedObject private var telemetry: SessionTelemetry
    @ObservedObject private var files = FileTransfers.shared

    let isStreaming: Bool
    let showScrim: Bool
    let onClose: () -> Void
    let onRotate: () -> Void
    let onCreateDisplay: () -> Void
    let onLockMouse: () -> Void

    enum Page: String {
        case root, display, audio, quality, security, input
        case touchFeedback = "touch_feedback", fileTransfer = "files"
    }
    private var page: Page { model.controlPage.flatMap(Page.init(rawValue:)) ?? .root }
    @State private var navigatingForward = true
    @State private var pendingRemoval: MonitorInfo?
    @State private var showPrivacyDriverHint = false
    @State private var gamepadInstallToken: UInt64?
    @State private var importingFiles = false
    @State private var pickingPhotos = false
    @State private var pickedPhotos: [PhotosPickerItem] = []
    @State private var previewURL: URL?
    @Namespace private var monitorPillNamespace
    @AppStorage(GlassTranslucency.storageKey) private var glassTranslucency = GlassTranslucency.defaultValue
    @AppStorage(GlassBlur.storageKey) private var glassBlur = GlassBlur.defaultValue
    @AppStorage(FloatingCapsuleOverlay.edgeAutoHideStorageKey) private var edgeAutoHide = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.dynamicTypeSize) private var typeSize

    init(
        model: AppModel,
        screen: ScreenController,
        gamepads: GamepadController,
        isStreaming: Bool,
        showScrim: Bool = true,
        onClose: @escaping () -> Void,
        onRotate: @escaping () -> Void,
        onCreateDisplay: @escaping () -> Void,
        onLockMouse: @escaping () -> Void
    ) {
        self.model = model
        self.screen = screen
        self.gamepads = gamepads
        self._telemetry = ObservedObject(wrappedValue: model.telemetry)
        self.isStreaming = isStreaming
        self.showScrim = showScrim
        self.onClose = onClose
        self.onRotate = onRotate
        self.onCreateDisplay = onCreateDisplay
        self.onLockMouse = onLockMouse
    }

    var body: some View {
        GeometryReader { geo in
            let availW = geo.size.width
            let availH = geo.size.height
            let isDualColumn = availW >= MobileUiTokens.controlCenterDualMinWidth
            let isLargeDual = availW >= MobileUiTokens.controlCenterTabletMinWidth && availH >= MobileUiTokens.controlCenterTabletMinHeight
            let horizontalMargin: CGFloat = isLargeDual ? 48 : 32
            let sheetWidth: CGFloat = isDualColumn
                ? min(max(availW - horizontalMargin, 280), isLargeDual ? 820 : 760)
                : min(max(availW - 24, 260), 420)
            ZStack {
                if showScrim {
                    Theme.ControlCenter.scrim
                        .ignoresSafeArea()
                        .contentShape(Rectangle())
                        .onTapGesture { onClose() }
                }

                if page == .root {
                    rootBackdrop
                        .ignoresSafeArea()
                        .allowsHitTesting(false)
                    rootPanel(width: sheetWidth, height: availH, dual: isDualColumn, large: isLargeDual)
                } else {
                    detailPanel(width: sheetWidth, size: geo.size, isDualColumn: isDualColumn, isLargeDual: isLargeDual)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .quickLookPreview($previewURL)
        .fileImporter(
            isPresented: $importingFiles,
            allowedContentTypes: [.data, .folder],
            allowsMultipleSelection: true
        ) { result in
            guard let peerId = model.activeDevice?.id else { return }
            do {
                files.send(to: peerId, urls: try result.get(), model: model)
            } catch {
                model.showToast(error.localizedDescription)
            }
        }
        .photosPicker(
            isPresented: $pickingPhotos,
            selection: $pickedPhotos,
            matching: .any(of: [.images, .videos])
        )
        .onChange(of: pickedPhotos) { items in
            guard let peerId = model.activeDevice?.id, !items.isEmpty else { return }
            pickedPhotos = []
            files.send(to: peerId, photos: items, model: model)
        }
        .alert(
            model.tr("物理熄屏需要虚拟显示驱动", "Physical Screen-Off Requires a Driver"),
            isPresented: $showPrivacyDriverHint
        ) {
            Button(model.tr("好", "OK"), role: .cancel) {}
        } message: {
            Text(model.tr(
                "请先在电脑上安装虚拟显示驱动，或继续使用黑屏遮罩。已保留自动隐私设置。",
                "Install the virtual display driver on the computer or keep using Black Overlay. Auto-privacy has not changed."
            ))
        }
        .confirmationDialog(
            model.tr("关闭虚拟屏", "Close Virtual Display"),
            isPresented: Binding(get: { pendingRemoval != nil }, set: { if !$0 { pendingRemoval = nil } }),
            titleVisibility: .visible,
            presenting: pendingRemoval
        ) { monitor in
            Button(model.tr("关闭 \(monitor.title)", "Close \(monitor.title)"), role: .destructive) {
                if let current = model.monitors.first(where: { $0.displayID == monitor.displayID && $0.kind == monitor.kind }) {
                    model.closeVirtualDisplay(current)
                }
            }
            Button(MobileUiStrings.commonCancel(isChinese: !model.isEnglish), role: .cancel) {}
        } message: { _ in
            Text(model.tr("该虚拟屏将从电脑上移除。", "This virtual display will be removed from the computer."))
        }
        .confirmationDialog(
            model.tr("在当前电脑上安装 ViGEmBus？", "Install ViGEmBus on this PC?"),
            isPresented: Binding(get: { gamepadInstallToken != nil }, set: { if !$0 { gamepadInstallToken = nil } }),
            titleVisibility: .visible,
            presenting: gamepadInstallToken
        ) { token in
            Button(model.tr("安装", "Install")) { model.installGamepadDriver(for: token) }
            Button(MobileUiStrings.commonCancel(isChinese: !model.isEnglish), role: .cancel) {}
        } message: { _ in
            Text(model.tr(
                "Windows 可能请求管理员确认。此操作不会在本机安装驱动。",
                "Windows may request administrator approval. No driver will be installed on this device."
            ))
        }
    }

    // Keep the video and the dismissal hit area in SessionView. Only the root
    // gets a full-screen backdrop, so the detail pages keep their own sheet.
    @ViewBuilder
    private var rootBackdrop: some View {
        if reduceTransparency {
            Color(white: 0.08)
        } else {
            ContinuousGlassBlur(blur: glassBlur, style: .systemThinMaterialDark)
                .overlay {
                    let tint = GlassTranslucency.scaleOverlayAlpha(
                        contrast == .increased ? 0.72 : 0.48,
                        translucency: glassTranslucency, minFactor: 0.78
                    )
                    Color.black.opacity(tint)
                }
        }
    }

    private func rootPanel(width: CGFloat, height: CGFloat, dual: Bool, large: Bool) -> some View {
        let gap: CGFloat = large ? 28 : (width < 640 ? 16 : 24)
        let column = dual ? (width - gap) / 2 : width
        let compact = height < 392 || column < 310
        let slider: CGFloat = large ? 54 : (compact ? 46 : 52)
        let orb: CGFloat = min(large ? 60 : 56, max(44, (column - 40) / 5))
        let tileHeight: CGFloat = large ? 96 : (compact ? 82 : 89)
        let layout = dual
            ? AnyLayout(HStackLayout(alignment: .top, spacing: gap))
            : AnyLayout(VStackLayout(spacing: 20))

        return VStack(spacing: compact ? 10 : 16) {
            rootHeader(isDualColumn: dual)
                .layoutPriority(1)
            let modules = GlassGroup(spacing: 2) {
                layout {
                    VStack(spacing: compact ? 12 : 18) {
                        quickToggleOrbRow(orbSize: orb, iconSize: orb * 0.43)
                        volumeControls(height: slider)
                    }
                    .frame(width: column)
                    VStack(spacing: compact ? 8 : 12) {
                        settingsTiles(height: tileHeight, compact: compact)
                        if model.phase == .connected {
                            fileTransferRootCard(narrow: column < 310 || typeSize > .large)
                        }
                    }
                    .frame(width: column)
                }
                .glassMaterializeTransition()
            }
            ViewThatFits(in: .vertical) {
                modules
                ScrollView(.vertical) { modules }
            }
        }
        .frame(width: width)
        .frame(maxHeight: max(0, height - 20))
        .environment(\.colorScheme, .dark)
    }

    private func detailPanel(width sheetWidth: CGFloat, size: CGSize, isDualColumn: Bool, isLargeDual: Bool) -> some View {
        let availW = size.width
        let availH = size.height
        let isNarrow = availW < MobileUiTokens.controlCenterNarrowWidth
        let verticalMargin: CGFloat = isLargeDual ? 48 : 28
        let sheetMaxHeight: CGFloat = isDualColumn
            ? min(max(availH - verticalMargin, 240), MobileUiTokens.controlCenterDualMaxHeight)
            : min(max(availH - verticalMargin, 280), MobileUiTokens.controlCenterSingleMaxHeight)
        let sliderHeight: CGFloat = isLargeDual ? MobileUiTokens.controlCenterSliderHeightTablet : MobileUiTokens.controlCenterSliderHeight
        let sheetRadius: CGFloat = isLargeDual ? 30 : (isNarrow ? 26 : 28)
        let sheetPadH: CGFloat = isLargeDual ? 18 : (isNarrow ? 11 : 16)
        let sheetPadTop: CGFloat = isLargeDual ? 15 : (isNarrow ? 11 : 12)
        let sheetPadBottom: CGFloat = isLargeDual ? 16 : (isNarrow ? 12 : 13)

        return VStack(spacing: isLargeDual ? MobileUiTokens.controlCenterPageGapTablet : (isNarrow ? MobileUiTokens.controlCenterPageGapNarrow : MobileUiTokens.controlCenterPageGap)) {
            subpageHeader(title: pageTitle(page)) {
                if page == .touchFeedback && isTouchFeedbackModified {
                    touchFeedbackResetChip
                }
            }

            let bodyContent = Group {
                switch page {
                case .root: EmptyView()
                case .display:
                    displaySubpage(isDualColumn: isDualColumn)
                case .audio:
                    audioSubpage(isDualColumn: isDualColumn, sliderHeight: sliderHeight)
                case .quality:
                    qualitySubpage(isDualColumn: isDualColumn)
                case .security:
                    securitySubpage(isDualColumn: isDualColumn)
                case .input:
                    inputSubpage(isDualColumn: isDualColumn)
                case .touchFeedback:
                    touchFeedbackSubpage(isDualColumn: isDualColumn)
                case .fileTransfer:
                    fileTransferSubpage
                }
            }
            .id(page)
            .transition(subpageTransition)
            .frame(maxWidth: .infinity, alignment: .topLeading)
            ViewThatFits(in: .vertical) {
                bodyContent
                ScrollView(.vertical, showsIndicators: false) { bodyContent }
            }
            .clipped()
            .frame(maxWidth: .infinity)
        }
        .padding(.horizontal, sheetPadH)
        .padding(.top, sheetPadTop)
        .padding(.bottom, sheetPadBottom)
        .frame(width: sheetWidth)
        .background {
            sheetBackground(cornerRadius: sheetRadius)
        }
        .clipShape(RoundedRectangle(cornerRadius: sheetRadius, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: sheetRadius, style: .continuous)
                .strokeBorder(Theme.ControlCenter.rimStrongGradient, lineWidth: 1.25)
                .allowsHitTesting(false)
        }
        .shadow(color: Color.black.opacity(0.56), radius: 24, y: 12)
        .frame(maxHeight: sheetMaxHeight)
        .animation(reduceMotion ? nil : Theme.Motion.controlCenterResize, value: page)
        .environment(\.colorScheme, .dark)
    }

    // MARK: - Sheet Background

    @ViewBuilder
    private func sheetBackground(cornerRadius: CGFloat) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let boost = GlassTranslucency.opaqueBoost(for: glassTranslucency)
        let scale = GlassTranslucency.tintOpacity(for: glassTranslucency) / 0.55
        let topOpacity: Double = boost > 0
            ? 0.56 + boost * (1.0 - 0.56)
            : max(0.56 * scale, 0.22)
        let bottomOpacity: Double = boost > 0
            ? 0.64 + boost * (1.0 - 0.64)
            : max(0.64 * scale, 0.28)
        let topColor = glassTranslucency == GlassTranslucency.scaleBaseline
            ? Theme.ControlCenter.sheetTop
            : Color(red: 24.0 / 255.0, green: 28.0 / 255.0, blue: 38.0 / 255.0)
                .opacity(min(max(topOpacity, 0.22), 1.0))
        let bottomColor = glassTranslucency == GlassTranslucency.scaleBaseline
            ? Theme.ControlCenter.sheetBottom
            : Color(red: 13.0 / 255.0, green: 17.0 / 255.0, blue: 25.0 / 255.0)
                .opacity(min(max(bottomOpacity, 0.28), 1.0))

        ZStack {
            ContinuousGlassBlur(blur: glassBlur, style: .systemUltraThinMaterialDark)
                .clipShape(shape)
            shape.fill(
                LinearGradient(
                    colors: [topColor, bottomColor],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
            )

            // Top vertical specular sheen
            shape.fill(
                LinearGradient(
                    stops: [
                        .init(color: Color.white.opacity(0.11), location: 0.0),
                        .init(color: Color.white.opacity(0.025), location: 0.18),
                        .init(color: Color.clear, location: 0.44),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )
            .allowsHitTesting(false)

            // Soft top-left radial highlight
            shape.fill(
                RadialGradient(
                    colors: [Color.white.opacity(0.09), Color.clear],
                    center: .topLeading,
                    startRadius: 8,
                    endRadius: 260
                )
            )
            .allowsHitTesting(false)

            // Subtle bottom-right counter-glow
            shape.fill(
                RadialGradient(
                    colors: [Color.white.opacity(0.055), Color.clear],
                    center: .bottomTrailing,
                    startRadius: 4,
                    endRadius: 220
                )
            )
            .allowsHitTesting(false)
        }
    }

    // MARK: - Top Bar

    private func rootHeader(isDualColumn: Bool) -> some View {
        let inline = isDualColumn && !typeSize.isAccessibilitySize
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                deviceTelemetryStrip
                if inline && showMonitorStrip {
                    monitorPillGroup
                }
                Spacer(minLength: 0)
                Button {
                    playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                    onClose()
                } label: {
                    Image(systemName: "xmark")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                        .controlGlass(in: Circle(), interactive: true)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(model.tr("收起控制中心", "Close Control Center"))
            }
            if !inline && showMonitorStrip {
                monitorPillGroup
            }
        }
    }

    private var isTouchFeedbackModified: Bool {
        !model.feedbackPrefs.isDefault
            || model.scrollSpeedPct != 100
            || model.trackpadSensitivityPct != 100
            || glassTranslucency != GlassTranslucency.defaultValue
            || glassBlur != GlassBlur.defaultValue
    }

    private var touchFeedbackResetChip: some View {
        Button {
            let level = model.feedbackPrefs.uiHaptic
            model.resetFeedbackPrefs()
            if model.scrollSpeedPct != 100 { model.setScrollSpeedPct(100) }
            if model.trackpadSensitivityPct != 100 { model.setTrackpadSensitivityPct(100) }
            glassTranslucency = GlassTranslucency.defaultValue
            glassBlur = GlassBlur.defaultValue
            playFeedbackHaptic(level: level, style: .light)
        } label: {
            Text(model.tr("恢复默认", "Reset"))
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(Theme.ControlCenter.textSecondary)
                .lineLimit(1)
                .padding(.horizontal, 9)
                .frame(height: 22)
                .background(Color.white.opacity(20.0 / 255.0), in: Capsule())
                .overlay {
                    Capsule()
                        .strokeBorder(Color.white.opacity(40.0 / 255.0), lineWidth: 0.6)
                        .allowsHitTesting(false)
                }
        }
        .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.95))
    }

    private func subpageHeader<Accessory: View>(
        title: String,
        @ViewBuilder titleAccessory: () -> Accessory
    ) -> some View {
        HStack(spacing: 8) {
            Button {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                navigate(to: .root)
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 11, weight: .semibold))
                    Text(MobileUiStrings.commonBack(isChinese: !model.isEnglish))
                        .font(.system(size: 11.5, weight: .semibold))
                }
                .foregroundStyle(Theme.ControlCenter.textPrimary)
                .padding(.leading, 8)
                .padding(.trailing, 11)
                .frame(minWidth: 44, minHeight: 36)
                .controlGlass(in: Capsule(), interactive: true)
            }
            .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.95))

            Text(title)
                .font(.headline.weight(.semibold))
                .foregroundStyle(Theme.ControlCenter.textPrimary)
                .lineLimit(2)
                .minimumScaleFactor(0.82)

            titleAccessory()

            Spacer(minLength: 8)

            closeCircleButton
        }
        .frame(minHeight: 30)
    }

    private var deviceTelemetryStrip: some View {
        let name = Text(model.activeDevice?.displayName ?? model.tr("电脑", "Computer"))
            .font(.subheadline.weight(.semibold))
            .lineLimit(1)
        let stats = Text("\(telemetry.stats.fps) fps  ·  \(telemetry.stats.rttMs) ms")
            .font(.footnote.weight(.medium))
            .monospacedDigit()
            .foregroundStyle(Theme.ControlCenter.textSecondary)
            .lineLimit(1)
        return HStack(spacing: 8) {
            Circle()
                .fill(model.phase == .connected ? Theme.ControlCenter.liveGreen : Theme.ControlCenter.warn)
                .frame(width: 8, height: 8)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    name
                    Divider().frame(height: 13)
                    stats
                }
                VStack(alignment: .leading, spacing: 1) {
                    name
                    stats.minimumScaleFactor(0.8)
                }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(model.phase == .connected ? model.tr("已连接", "Connected") : model.tr("未连接", "Not connected"))
    }

    private var showMonitorStrip: Bool {
        (model.phase == .connected || model.hasNoDisplay)
            && (!model.hostMac || model.vdriverStatus == .installed || !model.monitors.isEmpty)
    }

    private func monitorTitle(_ monitor: MonitorInfo) -> String {
        guard model.isEnglish else { return monitor.title }
        if monitor.isVirtual { return "Virtual \(monitor.slot > 0 ? monitor.slot : monitor.index + 1)" }
        return monitor.primary ? "Main \(monitor.index + 1)" : "Display \(monitor.index + 1)"
    }

    private var monitorPillGroup: some View {
        HStack(spacing: 4) {
            ViewThatFits(in: .horizontal) {
                let tabs = HStack(spacing: 4) {
                    if model.monitors.isEmpty {
                        Text(model.tr("暂无可用显示器", "No Display"))
                            .font(.footnote.weight(.medium))
                            .foregroundStyle(Theme.ControlCenter.textTertiary)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 44)
                    } else {
                        ForEach(model.monitors) { monitor in
                            let selected = monitor.index == model.currentMonitor
                            Button {
                                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                                model.selectMonitor(monitor.index)
                            } label: {
                                Text(monitorTitle(monitor))
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                                    .font(.footnote.weight(selected ? .semibold : .medium))
                                    .foregroundStyle(selected ? Theme.ControlCenter.inkDark : Theme.ControlCenter.textPrimary.opacity(0.88))
                                    .padding(.horizontal, 10)
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                                    .background {
                                        if selected {
                                            Capsule()
                                                .fill(Theme.ControlCenter.activeFill)
                                                .padding(.vertical, 5)
                                                .matchedGeometryEffect(id: "activeMonitorPill", in: monitorPillNamespace)
                                        }
                                    }
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                    }

                    if !model.hostMac || model.vdriverStatus == .installed {
                        Button {
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            onCreateDisplay()
                        } label: {
                            Image(systemName: "plus")
                                .font(.body.weight(.semibold))
                                .foregroundStyle(Theme.ControlCenter.textPrimary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(!model.canOpenVirtualDisplay)
                        .opacity(model.canOpenVirtualDisplay ? 1 : 0.42)
                        .accessibilityLabel(MobileUiStrings.displayVdModalTitle(isChinese: !model.isEnglish))
                    }
                }
                .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.segmentedThumb, value: model.currentMonitor)

                tabs.fixedSize(horizontal: true, vertical: false)
                ScrollView(.horizontal, showsIndicators: false) { tabs }
                    .fixedSize(horizontal: false, vertical: true)
            }

            Divider().frame(height: 16)
            Button {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                navigate(to: .display)
            } label: {
                HStack(spacing: 2) {
                    Text(MobileUiStrings.sessionFsManage(isChinese: !model.isEnglish))
                    Image(systemName: "chevron.right")
                        .font(.system(size: 12, weight: .semibold))
                }
                .font(.footnote.weight(.medium))
                .foregroundStyle(Theme.ControlCenter.textPrimary.opacity(0.84))
                .padding(.leading, 8)
                .padding(.trailing, 6)
                .frame(minHeight: 44)
                .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .fixedSize(horizontal: true, vertical: false)
        }
        .padding(.horizontal, 5)
        .controlGlass(in: Capsule())
    }

    private var closeCircleButton: some View {
        Button {
            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
            onClose()
        } label: {
            Image(systemName: "xmark")
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(Theme.ControlCenter.textPrimary)
                .frame(width: 28, height: 28)
                .background(Theme.ControlCenter.controlFill, in: Circle())
                .overlay {
                    Circle()
                        .strokeBorder(Theme.ControlCenter.rimGradient, lineWidth: 0.75)
                        .allowsHitTesting(false)
                }
        }
        .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.92))
        .accessibilityLabel(model.tr("收起控制中心", "Close Control Center"))
    }

    // MARK: - Quick controls

    private func quickToggleOrbRow(orbSize: CGFloat, iconSize: CGFloat) -> some View {
        let gameMouseActive = screen.capturingMouse || screen.mouseLockPaused
        let gameMouseSubtitle: String? = {
            if screen.capturingMouse { return model.tr("已锁定", "Locked") }
            if screen.mouseLockPaused { return model.tr("已暂停", "Paused") }
            return nil
        }()

        let columns = typeSize.isAccessibilitySize ? 2 : 5
        let grid = Array(repeating: GridItem(.flexible(), spacing: 4, alignment: .top), count: columns)
        return LazyVGrid(columns: grid, spacing: 12) {
            quickOrb(
                title: model.tr("隐私屏", "Privacy"),
                subtitle: model.privacyScreen
                    ? (model.privacyPhysical ? model.tr("物理熄屏", "Physical Off") : model.tr("遮罩中", "On"))
                    : nil,
                systemImage: model.privacyScreen ? (model.privacyPhysical ? "power" : "eye.slash.fill") : "eye.slash",
                active: model.privacyScreen,
                disabled: model.pendingPrivacy != nil || !model.canTogglePrivacy,
                size: orbSize, iconSize: iconSize
            ) {
                model.togglePrivacyScreen()
            }

            quickOrb(
                title: model.tr("游戏鼠标", "Game Mouse"),
                subtitle: gameMouseSubtitle,
                systemImage: gameMouseActive ? "computermouse.fill" : "computermouse",
                active: gameMouseActive,
                disabled: !isStreaming || model.phase != .connected,
                size: orbSize, iconSize: iconSize
            ) {
                if UIDevice.current.userInterfaceIdiom != .pad {
                    model.showToast(model.tr("外接鼠标锁定仅支持 iPad", "External mouse lock is available on iPad"))
                } else if screen.mouseLockPaused {
                    screen.cancelPausedMouseLock()
                } else {
                    onLockMouse()
                }
            }

            quickOrb(
                title: MobileUiStrings.sessionCcClipboard(isChinese: !model.isEnglish),
                systemImage: "doc.on.clipboard",
                active: model.clipboardSyncEnabled,
                disabled: model.phase != .connected,
                size: orbSize, iconSize: iconSize
            ) {
                model.setClipboardSyncEnabled(!model.clipboardSyncEnabled)
            }

            quickOrb(
                title: model.tr("多点触控", "Multi-Touch"),
                systemImage: "hand.draw",
                active: model.touchMode == .native,
                disabled: !model.touchCapable || !model.canSendSessionInput,
                size: orbSize, iconSize: iconSize
            ) {
                model.setTouchMode(model.touchMode == .native ? model.defaultTouchMode : .native)
            }

            quickOrb(
                title: model.tr("贴边收起", "Edge Hide"),
                systemImage: edgeAutoHide ? "sidebar.right" : "capsule",
                active: edgeAutoHide,
                disabled: false,
                size: orbSize, iconSize: iconSize
            ) {
                edgeAutoHide.toggle()
            }
        }
    }

    private func quickOrb(
        title: String,
        subtitle: String? = nil,
        systemImage: String,
        active: Bool,
        disabled: Bool,
        size: CGFloat, iconSize: CGFloat,
        action: @escaping () -> Void
    ) -> some View {
        let state = active ? MobileUiStrings.sessionFsStateOn(isChinese: !model.isEnglish)
                           : MobileUiStrings.sessionFsStateOff(isChinese: !model.isEnglish)
        return Button {
            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
            action()
        } label: {
            VStack(spacing: 6) {
                Image(systemName: systemImage)
                    .font(.system(size: iconSize, weight: .medium))
                    .frame(width: size, height: size)
                    .overlay(alignment: .bottom) {
                        if active {
                            Circle().fill(.white).frame(width: 5, height: 5)
                                .padding(.bottom, size * 0.1)
                        }
                    }
                    .controlGlass(in: Circle(), active: active, interactive: true)
                    .opacity(disabled ? 0.55 : 1)
                Text(title)
                    .font(.caption.weight(.medium))
                    .multilineTextAlignment(.center)
                    .minimumScaleFactor(0.88)
                    .fixedSize(horizontal: false, vertical: true)
                if let subtitle {
                    Text(subtitle)
                        .font(.caption2)
                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(.white)
        .disabled(disabled)
        .accessibilityLabel(title)
        .accessibilityValue(subtitle ?? state)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    // MARK: - Settings and transfers

    private func settingsTiles(height: CGFloat, compact: Bool) -> some View {
        let spacing: CGFloat = compact ? 8 : 12
        let columns = Array(repeating: GridItem(.flexible(), spacing: spacing), count: typeSize.isAccessibilitySize ? 1 : 2)
        return LazyVGrid(columns: columns, spacing: spacing) {
            ForEach(MobileUiTokens.controlCenterMenuOrder, id: \.rawValue) { item in
                switch item {
                case .quality:
                    settingsTile(.quality, icon: "display", tint: .cyan,
                                 title: MobileUiStrings.sessionFsNavQualityTitle(isChinese: !model.isEnglish),
                                 value: qualitySummary, height: height)
                case .security:
                    settingsTile(.security, icon: "checkmark.shield", tint: .mint,
                                 title: MobileUiStrings.securityFsNavSecurityTitle(isChinese: !model.isEnglish),
                                 value: securitySummary, height: height)
                case .input:
                    settingsTile(.input, icon: "gamecontroller", tint: Color(red: 0.77, green: 0.73, blue: 1),
                                 title: model.tr("输入与外设", "Input & Peripherals"),
                                 value: inputSummary, height: height)
                case .touchFeedback:
                    settingsTile(.touchFeedback, icon: "hand.tap", tint: .orange,
                                 title: MobileUiStrings.feedbackSecTouchFeedback(isChinese: !model.isEnglish),
                                 value: isTouchFeedbackModified ? model.tr("自定义", "Custom") : MobileUiStrings.commonDefault(isChinese: !model.isEnglish),
                                 height: height)
                case .keyboardShortcuts, .guide:
                    EmptyView()
                }
            }
        }
    }

    private func settingsTile(_ target: Page, icon: String, tint: Color, title: String, value: String, height: CGFloat) -> some View {
        let shape = RoundedRectangle(cornerRadius: 25, style: .continuous)
        return Button {
            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
            navigate(to: target)
        } label: {
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Image(systemName: icon)
                        .font(.title3.weight(.medium))
                        .foregroundStyle(contrast == .increased ? Color.white : tint)
                        .frame(minHeight: 24)
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                }
                Text(title)
                    .font(.subheadline.weight(.semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Text(value)
                    .font(.caption)
                    .foregroundStyle(Theme.ControlCenter.textSecondary)
                    .lineLimit(typeSize.isAccessibilitySize ? nil : 2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, minHeight: height, maxHeight: .infinity, alignment: .leading)
            .contentShape(shape)
            .controlGlass(in: shape, interactive: true)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityValue(value)
    }

    private func volumeControls(height: CGFloat) -> some View {
        VStack(spacing: 8) {
            Button {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                navigate(to: .audio)
            } label: {
                HStack(spacing: 6) {
                    Text(MobileUiStrings.audioFsAudio(isChinese: !model.isEnglish))
                        .font(.subheadline.weight(.semibold))
                    Spacer(minLength: 4)
                    Text(audioHeaderSummary)
                        .font(.footnote)
                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                        .lineLimit(2)
                    Image(systemName: "chevron.right")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 8)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            volumeSliders(height: height, owner: .root)
        }
    }

    private func fileTransferRootCard(narrow: Bool) -> some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 6))
        return layout {
            Button {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                navigate(to: .fileTransfer)
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "arrow.up.arrow.down")
                        .font(.body.weight(.medium))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.tr("文件传输", "Files"))
                            .font(.subheadline.weight(.semibold))
                            .lineLimit(1)
                        Text(fileTransferSummary)
                            .font(.caption)
                            .foregroundStyle(Theme.ControlCenter.textSecondary)
                            .lineLimit(1)
                    }
                    Image(systemName: "chevron.right")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(model.tr("打开文件传输详情", "Open File Transfers"))
            .accessibilityValue(fileTransferSummary)

            HStack(spacing: 6) {
                Button {
                    playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                    model.openFileTransferDir()
                    onClose()
                } label: {
                    Image(systemName: "folder")
                        .font(.title3)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(model.tr("打开目录", "Open Folder"))

                Button {
                    playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                    importingFiles = true
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "arrow.up")
                        if !narrow || typeSize.isAccessibilitySize {
                            Text(model.tr("发文件", "Send"))
                        }
                    }
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Theme.ControlCenter.inkDark)
                    .padding(.horizontal, 13)
                    .padding(.vertical, 9)
                    .background(Theme.ControlCenter.activeFill, in: Capsule())
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Capsule())
                }
                .fixedSize(horizontal: true, vertical: false)
                .accessibilityLabel(model.tr("发文件", "Send Files"))
            }
            .buttonStyle(.plain)
            .disabled(model.activeDevice == nil)
        }
        .padding(.leading, 16)
        .padding(.trailing, 10)
        .padding(.vertical, 9)
        .controlGlass(in: RoundedRectangle(cornerRadius: 31, style: .continuous))
    }

    @ViewBuilder
    private func volumeSliders(height: CGFloat, owner: Page) -> some View {
        let token = model.sessionGeneration
        ForEach(["host_volume", "volume"], id: \.self) { control in
            let host = control == "host_volume"
            SessionVolumeSlider(
                title: host ? MobileUiStrings.audioFsHostSpeaker(isChinese: !model.isEnglish) : model.tr("传回本机", "This Device"),
                volume: host ? model.audio.hostVolume : (model.audioEnabled ? model.audio.displayVolume : 0),
                active: host ? model.audio.hostVolume > 0 : (model.audioEnabled && model.audio.isAudible),
                systemImage: host ? "speaker.wave.2.fill" : "iphone",
                mutedSystemImage: host ? "speaker.slash.fill" : "iphone.slash",
                height: height,
                standalone: owner == .root,
                mutedLabel: host || model.audioEnabled ? model.tr("已静音", "Muted") : MobileUiStrings.sessionFsStateOff(isChinese: !model.isEnglish),
                onMute: {
                    if owner == .root { playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light) }
                    if host { model.toggleHostAudioMute() }
                    else if model.audioEnabled { model.toggleStreamAudio() }
                    else { model.setAudioEnabled(true) }
                },
                onEdit: { stage, value in model.editVolume(control, stage: stage, value: value, page: owner.rawValue, token: token) }
            )
            .disabled(model.phase != .connected)
            .opacity(owner == .root && model.phase != .connected ? 0.45 : 1)
        }
    }

    // MARK: - Subpage 1: Display Management

    private var activeDpiMonitor: MonitorInfo? {
        model.monitors.first { $0.index == model.currentMonitor && $0.supportsDpiScaling }
    }

    private func displaySubpage(isDualColumn: Bool) -> some View {
        subpageDualColumn(isDualColumn: isDualColumn) {
            displaysListCard
        } right: {
            VStack(spacing: 10) {
                virtualRoleCard
                displayDpiCard
                shortcutDisplayCard
            }
        }
    }

    private func monitorDescription(_ monitor: MonitorInfo) -> String {
        guard model.isEnglish, let kind = monitor.kind.title else { return monitor.detail }
        let label: String
        switch monitor.kind {
        case .persistent: label = "Persistent"
        case .temporary: label = "Temporary"
        case .automatic: label = "Automatic"
        case .none: return monitor.detail
        }
        return monitor.detail.replacingOccurrences(of: kind, with: label)
    }

    private func displayRow(_ monitor: MonitorInfo) -> some View {
        let selected = monitor.index == model.currentMonitor
        let title = monitorTitle(monitor)
        return HStack(spacing: 4) {
            Button {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                model.selectMonitor(monitor.index)
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: monitor.isVirtual ? "display.2" : "display")
                        .font(.body)
                        .foregroundStyle(selected ? Color.cyan : Color.secondary)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(title)
                            .font(.subheadline.weight(.semibold))
                        Text(monitorDescription(monitor))
                            .font(.caption)
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                    }
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    if selected {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.body)
                            .foregroundStyle(.cyan)
                            .accessibilityHidden(true)
                    }
                }
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(selected ? .isSelected : [])

            if monitor.isVirtual && monitor.kind != .persistent && !monitor.displayID.isEmpty {
                Button(role: .destructive) {
                    pendingRemoval = monitor
                } label: {
                    Image(systemName: "xmark.circle")
                        .font(.title3)
                        .foregroundStyle(Theme.ControlCenter.danger)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(model.tr("关闭 \(title)", "Close \(title)"))
            }
        }
    }

    private var displaysListCard: some View {
        let showCreate = !model.hostMac || model.vdriverStatus == .installed
        return glassCard(title: model.tr("显示器列表", "Displays"), icon: "display", tint: .cyan) {
            VStack(spacing: 5) {
                if model.monitors.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(model.tr("暂无可用显示器", "No Display Available"))
                            .font(.subheadline.weight(.medium))
                        if showCreate && model.canOpenVirtualDisplay {
                            Text(model.tr("新建虚拟屏即可开始查看桌面。", "Create a virtual display to view the desktop."))
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
                } else {
                    ForEach(model.monitors) { monitor in
                        if monitor.id != model.monitors.first?.id { Divider() }
                        displayRow(monitor)
                    }
                }

                if showCreate {
                    Divider()
                    Button {
                        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                        onCreateDisplay()
                    } label: {
                        HStack(spacing: 8) {
                            Label(model.tr("新建虚拟屏", "New Virtual Display"), systemImage: "plus.circle.fill")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(.cyan)
                                .multilineTextAlignment(.leading)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 0)
                            Text("\(model.virtualDisplayCount)/\(AppModel.maxVirtualDisplays)")
                                .font(.footnote)
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                                .fixedSize()
                        }
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(!model.canOpenVirtualDisplay)

                    if model.virtualDisplayCount >= AppModel.maxVirtualDisplays {
                        Text(model.tr(
                            "已达到 \(AppModel.maxVirtualDisplays) 块虚拟屏的上限",
                            "Reached the limit of \(AppModel.maxVirtualDisplays) virtual displays"
                        ))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    }
                }

                if let error = model.vdisplayError {
                    Text(error)
                        .font(.footnote)
                        .foregroundStyle(Theme.ControlCenter.danger)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    @ViewBuilder
    private var virtualRoleCard: some View {
        if model.canPhysicalOff {
            glassCard(
                title: model.tr("虚拟屏用作", "Use Virtual Display As"),
                meta: model.physicalOff ? model.tr("主屏", "Main Screen") : model.tr("副屏", "Second Screen"),
                icon: "display.2",
                tint: .cyan
            ) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 3) {
                        glassChip(
                            title: model.tr("副屏", "Second Screen"),
                            selected: !model.physicalOff
                        ) {
                            model.setVirtualMain(false)
                        }
                        glassChip(
                            title: model.tr("主屏", "Main Screen"),
                            selected: model.physicalOff
                        ) {
                            model.setVirtualMain(true)
                        }
                    }
                    .padding(3)
                    .background(Color.white.opacity(0.075), in: Capsule())
                    .overlay {
                        Capsule()
                            .strokeBorder(Color.white.opacity(0.12), lineWidth: 0.5)
                            .allowsHitTesting(false)
                    }
                    .disabled(model.phase != .connected)

                    Text(model.physicalOff
                        ? model.tr("对方实体屏已关闭，断开连接后自动恢复。",
                                   "Remote physical displays are off. They come back when you disconnect.")
                        : model.tr("对方实体屏照常显示。选「主屏」会关闭实体屏，窗口都移到虚拟屏，断开后自动恢复。",
                                   "Remote physical displays stay on. Main Screen turns them off and moves all windows over; they come back when you disconnect."))
                    .font(.system(size: 10.5))
                    .foregroundStyle(Theme.ControlCenter.textTertiary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    @ViewBuilder
    private var displayDpiCard: some View {
        if let dpiMonitor = activeDpiMonitor {
            let activeDpi = model.sessionMonitorDpi[dpiMonitor.displayID]
                ?? (model.vdisplayPreferences.rememberMonitorDpi ? (model.vdisplayPreferences.monitorDpi[dpiMonitor.displayID] ?? 0) : 0)
            let isDefaultDpi = activeDpi == 0
            glassCard(
                title: model.tr("显示缩放", "Display Scale"),
                meta: activeDpi != 0 ? "\(activeDpi)%" : dpiMonitor.scaleLabel,
                icon: "rectangle.resize",
                tint: .cyan
            ) {
                VStack(spacing: 8) {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 3) {
                            glassChip(
                                title: model.tr("还原", "Reset"),
                                selected: isDefaultDpi
                            ) {
                                model.setMonitorDpi(monitorId: dpiMonitor.displayID, dpiPercent: 0)
                            }
                            ForEach(dpiMonitor.dpiSteps, id: \.self) { step in
                                glassChip(
                                    title: "\(step)%",
                                    selected: activeDpi == step
                                ) {
                                    model.setMonitorDpi(monitorId: dpiMonitor.displayID, dpiPercent: step)
                                }
                            }
                        }
                        .padding(3)
                        .background(Color.white.opacity(0.075), in: Capsule())
                        .overlay {
                            Capsule()
                                .strokeBorder(Color.white.opacity(0.12), lineWidth: 0.5)
                                .allowsHitTesting(false)
                        }
                    }
                    .disabled(model.phase != .connected)

                    glassSwitchRow(
                        title: model.tr("记住缩放比例", "Remember Scaling"),
                        isOn: Binding(
                            get: { model.vdisplayPreferences.rememberMonitorDpi },
                            set: { model.setRememberMonitorDpi($0) }
                        )
                    )
                }
            }
        } else {
            glassCard(title: model.tr("显示缩放", "Display Scale"), icon: "rectangle.resize", tint: .cyan) {
                Text(model.tr(
                    "当前显示器不支持远程 DPI 缩放，或尚未获取到可用缩放档位。",
                    "Remote DPI scaling is unavailable for the current display or no scale steps were reported."
                ))
                .font(.system(size: 10.5))
                .foregroundStyle(Theme.ControlCenter.textTertiary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    @ViewBuilder
    private var shortcutDisplayCard: some View {
        if let record = model.shortcutCatalog.computers.first(where: { $0.host == model.activeDevice?.id }) {
            let available = model.monitors.filter { ShortcutWorkspace.monitor($0.displayID, in: model.monitors) != nil }
            glassCard(title: model.tr("快捷入口默认显示器", "Shortcut Display"), icon: "sparkles.rectangle.stack", tint: .indigo) {
                VStack(alignment: .leading, spacing: 6) {
                    Picker(
                        model.tr("快捷入口默认显示器", "Shortcut Display"),
                        selection: Binding(
                            get: { record.defaultDisplay ?? "" },
                            set: { model.setShortcutDefault($0.isEmpty ? nil : $0) }
                        )
                    ) {
                        Text(model.tr("跟随电脑主屏", "Host Primary Display")).tag("")
                        if let id = record.defaultDisplay, !available.contains(where: { $0.displayID == id }) {
                            Text(model.tr("上次选择的显示器（不可用）", "Previous Display (Unavailable)")).tag(id)
                        }
                        ForEach(available) { monitor in
                            Text(monitor.title).tag(monitor.displayID)
                        }
                    }
                    .pickerStyle(.menu)
                    .tint(Theme.ControlCenter.textPrimary)

                    Text(model.tr(
                        "供 Siri、聚焦搜索与快捷指令打开电脑时使用，不会切换当前画面。",
                        "Used when opening this computer from Siri, Spotlight or Shortcuts. This does not switch the current display."
                    ))
                    .font(.system(size: 10))
                    .foregroundStyle(Theme.ControlCenter.textTertiary)
                }
            }
        }
    }

    // MARK: - Subpage 2: Audio

    private func audioSubpage(isDualColumn: Bool, sliderHeight: CGFloat) -> some View {
        subpageDualColumn(isDualColumn: isDualColumn) {
            glassCard(title: model.tr("音量控制", "Volume"), meta: audioHeaderSummary, icon: "speaker.wave.2.fill", tint: .blue) {
                VStack(spacing: 10) {
                    glassSwitchRow(
                        title: model.tr("传回电脑声音到本机", "Stream Computer Audio to This Device"),
                        isOn: Binding(
                            get: { model.audioEnabled },
                            set: { model.setAudioEnabled($0) }
                        )
                    )

                    volumeSliders(height: sliderHeight, owner: .audio)
                }
            }
        } right: {
            glassCard(title: model.tr("编码与声道", "Codec & Channels"), icon: "waveform", tint: .blue) {
                VStack(spacing: 10) {
                    HStack(spacing: 8) {
                        Text(model.tr("当前采样率", "Sample Rate"))
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(Theme.ControlCenter.textSecondary)
                        Spacer()
                        Text(formattedSampleRate(model.audio.activeRateHz))
                            .font(.system(size: 10.5, weight: .semibold))
                            .monospacedDigit()
                            .foregroundStyle(Theme.ControlCenter.textPrimary)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Color.white.opacity(0.11), in: Capsule())
                            .overlay {
                                Capsule()
                                    .strokeBorder(Color.white.opacity(0.16), lineWidth: 0.5)
                                    .allowsHitTesting(false)
                            }
                    }

                    glassSwitchRow(
                        title: MobileUiStrings.audioFsLossless(isChinese: !model.isEnglish),
                        subtitle: model.audio.lossless
                            ? model.tr("未压缩直传，音质无损，局域网推荐（约 1.5 Mbps）", "Uncompressed audio, best for LAN (~1.5 Mbps)")
                            : model.tr("低延迟 Opus 编码，省流量且抗抖动，移动网络推荐", "Low-latency Opus, bandwidth-friendly for WAN"),
                        isOn: Binding(
                            get: { model.audio.lossless },
                            set: { model.setAudioOptions(lossless: $0, channels: model.audio.channels) }
                        ),
                        disabled: !model.audioEnabled || model.phase != .connected
                    )

                    HStack(spacing: 8) {
                        Text(MobileUiStrings.audioFsAudioChannel(isChinese: !model.isEnglish))
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(Theme.ControlCenter.textPrimary)
                        Spacer()
                        glassSegmented(
                            options: [
                                (2, MobileUiStrings.audioFsStereo(isChinese: !model.isEnglish)),
                                (1, MobileUiStrings.audioFsMono(isChinese: !model.isEnglish)),
                            ],
                            selection: model.audio.channels,
                            disabled: !model.audioEnabled || model.phase != .connected
                        ) { ch in
                            model.setAudioOptions(lossless: model.audio.lossless, channels: ch)
                        }
                        .frame(width: 156)
                    }

                    Text(
                        model.audioEnabled
                            ? model.audio.statusSummary
                            : model.tr("未启用声音传回；仍可调节电脑音量。", "Audio stream off; you can still adjust computer volume.")
                    )
                    .font(.system(size: 10.5))
                    .foregroundStyle(Theme.ControlCenter.textTertiary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    // MARK: - Subpage 3: Quality & Route

    private var showRouteOption: Bool {
        model.ownRelayCount > 0 || model.activeDevice?.hasSelfHostedRelay == true
    }

    private func qualitySubpage(isDualColumn: Bool) -> some View {
        subpageDualColumn(isDualColumn: isDualColumn) {
            glassCard(title: model.tr("画质预设", "Video Quality"), icon: "sparkles.tv", tint: .cyan) {
                VStack(alignment: .leading, spacing: 10) {
                    presetRow(title: MobileUiStrings.sessionFsResolution(isChinese: !model.isEnglish),
                              options: QualityPrefs.resOptions, key: "res", selected: model.quality.resPreset)
                    presetRow(title: MobileUiStrings.sessionFsFps(isChinese: !model.isEnglish) + " (fps)",
                              options: QualityPrefs.fpsOptions, key: "fps", selected: model.quality.fpsPreset)
                    presetRow(title: MobileUiStrings.sessionFsBitrateLimit(isChinese: !model.isEnglish),
                              options: QualityPrefs.mbpsOptions, key: "mbps", selected: model.quality.mbpsPreset)
                }
            }
        } right: {
            VStack(spacing: 10) {
                glassCard(title: model.tr("当前连接与解码", "Connection & Decode"), icon: "network", tint: .green) {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 8) {
                            telemetryStatBox(
                                label: model.tr("实时码率", "Bitrate"),
                                value: formattedBitrate(telemetry.stats.kbps)
                            )
                            telemetryStatBox(
                                label: model.tr("解码方式", "Decode"),
                                value: model.tr("硬件解码", "HW Decode")
                            )
                        }

                        HStack(spacing: 8) {
                            let encoderSuffix = model.softwareEncoder ? model.tr(" · 软编", " · SW Encode") : ""
                            Text("\(Int(model.streamSize.width))×\(Int(model.streamSize.height))\(encoderSuffix)")
                                .font(.system(size: 11.5, weight: .semibold))
                                .monospacedDigit()
                                .foregroundStyle(Theme.ControlCenter.textPrimary)
                            Text(connectionMetricsLine)
                                .font(.system(size: 11, weight: .medium))
                                .monospacedDigit()
                                .foregroundStyle(Theme.ControlCenter.textSecondary)
                        }

                        if let w = model.activeWindow {
                            let sub = RunningWindowItem.cleanSubtitle(title: w.title, appName: w.appName)
                            if !sub.isEmpty {
                                Text("\(w.displayApp) · \(sub)")
                                    .font(.system(size: 10.5))
                                    .foregroundStyle(Theme.ControlCenter.textTertiary)
                                    .lineLimit(1)
                            }
                        }

                        if telemetry.isVpnDegraded {
                            Text(model.tr(
                                "检测到系统 VPN，请在代理 App 中将中转域名设为 DIRECT 或切到规则模式。",
                                "VPN detected. Set relay domains to DIRECT in your proxy app or use rule mode."
                            ))
                            .font(.system(size: 10.5))
                            .foregroundStyle(Theme.ControlCenter.warn)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 7)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Theme.ControlCenter.warn.opacity(0.14), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                        }
                    }
                }

                glassCard(title: model.tr("连接与显示", "Route & HUD"), icon: "point.3.connected.trianglepath.dotted", tint: .green) {
                    VStack(spacing: 10) {
                        if showRouteOption {
                            glassSwitchRow(
                                title: model.tr("只走中转", "Relay Only"),
                                isOn: Binding(get: { model.relayOnly }, set: { model.setRelayOnly($0) })
                            )
                            VStack(alignment: .leading, spacing: 5) {
                                Text(model.tr("中转模式", "Relay Mode"))
                                    .font(.system(size: 11, weight: .semibold))
                                    .foregroundStyle(Theme.ControlCenter.textSecondary)
                                glassSegmented(
                                    options: [
                                        (0, model.tr("智能", "Auto")),
                                        (1, model.tr("强制 TCP", "Force TCP")),
                                    ],
                                    selection: model.relayTcp ? 1 : 0,
                                    onSelect: { model.setRelayTcp($0 == 1) }
                                )
                            }
                        }
                        glassSwitchRow(
                            title: model.tr("显示帧率与延迟", "Show FPS & Latency HUD"),
                            isOn: Binding(get: { model.showStatsHud }, set: { model.setShowStatsHud($0) })
                        )
                    }
                }
            }
        }
    }

    private func telemetryStatBox(label: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.system(size: 9.5, weight: .medium))
                .foregroundStyle(Theme.ControlCenter.textTertiary)
            Text(value)
                .font(.system(size: 12, weight: .semibold))
                .monospacedDigit()
                .foregroundStyle(Theme.ControlCenter.textPrimary)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.white.opacity(0.065), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.white.opacity(0.10), lineWidth: 0.5)
                .allowsHitTesting(false)
        }
    }

    private func presetRow(title: String, options: [QualityPrefs.Option], key: String, selected: Int) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(Theme.ControlCenter.textSecondary)

            glassSegmented(
                options: options.map { option in
                    let label = option.value == 0
                        ? MobileUiStrings.sessionFsAuto(isChinese: !model.isEnglish)
                        : (option.value == 1 ? MobileUiStrings.sessionFsNative(isChinese: !model.isEnglish) : option.label)
                    return (option.value, label)
                },
                selection: selected,
                onSelect: { model.setQuality(key, $0) }
            )
        }
    }

    // MARK: - Subpage 4: Security & Privacy

    private var displayedPrivacyOverlay: Bool {
        if model.hostLinux { return true }
        return model.privacyScreen ? !model.privacyPhysical : model.vdisplayPreferences.privacyOverlay
    }

    private func securitySubpage(isDualColumn: Bool) -> some View {
        subpageDualColumn(isDualColumn: isDualColumn) {
            glassCard(title: MobileUiStrings.securityPrivacyScreen(isChinese: !model.isEnglish), icon: "checkmark.shield.fill", tint: .mint) {
                VStack(alignment: .leading, spacing: 10) {
                    Button {
                        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                        model.togglePrivacyScreen()
                    } label: {
                        HStack(spacing: 10) {
                            Label(
                                model.privacyScreen
                                    ? model.tr("关闭隐私屏", "Turn Off Privacy Screen")
                                    : model.tr("开启隐私屏", "Turn On Privacy Screen"),
                                systemImage: model.privacyScreen ? (model.privacyPhysical ? "power" : "eye.slash.fill") : "eye.slash"
                            )
                            .font(.subheadline.weight(.semibold))
                            .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 0)
                            if model.pendingPrivacy != nil { ProgressView().tint(.mint) }
                        }
                        .foregroundStyle(model.privacyScreen ? Theme.ControlCenter.inkDark : Theme.ControlCenter.textPrimary)
                        .padding(.horizontal, 13)
                        .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
                        .background(model.privacyScreen ? Theme.ControlCenter.activeFill : Color.white.opacity(0.10), in: Capsule())
                        .overlay { Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.6).allowsHitTesting(false) }
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .disabled(model.pendingPrivacy != nil || !model.canTogglePrivacy)
                    .opacity((model.pendingPrivacy != nil || !model.canTogglePrivacy) ? 0.48 : 1)

                    if model.pendingPrivacy == nil && model.privacyScreen {
                        Text(model.privacyPhysical ? model.tr("物理熄屏中", "Physical Off") : model.tr("黑屏遮罩中", "Overlay On"))
                            .font(.footnote.weight(.semibold))
                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                    }
                    Text(privacySubtitle)
                        .font(.footnote)
                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)

                    if !model.privacyNotice.isEmpty {
                        Label(model.privacyNotice, systemImage: "exclamationmark.triangle.fill")
                            .font(.footnote.weight(.medium))
                            .foregroundStyle(Theme.ControlCenter.danger)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    if !model.hostMac {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(model.tr("隐私方式", "Privacy Mode"))
                                .font(.subheadline.weight(.medium))
                            if model.privacyScreen {
                                Text(model.tr("关闭隐私屏后可切换", "Turn off to switch"))
                                    .font(.footnote)
                                    .foregroundStyle(Theme.ControlCenter.textSecondary)
                            }

                            glassSegmented(
                                options: [
                                    (true, model.tr("黑屏遮罩", "Black Overlay")),
                                    (false, model.tr("物理熄屏", "Physical Off")),
                                ],
                                selection: displayedPrivacyOverlay,
                                disabled: !model.privacyAllowed || model.privacyScreen || model.pendingPrivacy != nil,
                                disabledValues: model.hostLinux ? [false] : []
                            ) { overlay in
                                if !overlay && model.hostLinux { return }
                                if !overlay && !model.vdisplayPreferences.canSelectPhysicalPrivacy(driver: model.vdriverStatus) {
                                    showPrivacyDriverHint = true
                                    return
                                }
                                model.setPrivacyOverlay(overlay)
                            }
                        }
                    }

                    glassSwitchRow(
                        title: model.tr("连接时自动开启隐私屏", "Auto-Enable Privacy Screen on Connect"),
                        isOn: Binding(
                            get: { model.vdisplayPreferences.autoPrivacy },
                            set: { model.setAutoPrivacy($0) }
                        ),
                        disabled: !model.privacyAllowed || (!model.vdisplayPreferences.autoPrivacy &&
                            !model.vdisplayPreferences.canEnableAutoPrivacy(hostMac: model.hostMac, driver: model.vdriverStatus))
                    )

                    let lockTitle = model.tr("断开连接时自动锁屏", "Lock on Disconnect")
                    if model.privacyScreen {
                        Button {
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            model.showToast(model.tr(
                                "隐私屏开启时必须保持断开自动锁屏，关闭隐私屏后可更改。",
                                "Lock on Disconnect is required while Privacy Screen is active."
                            ))
                        } label: {
                            HStack(spacing: 10) {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(lockTitle)
                                        .font(.subheadline.weight(.medium))
                                    Text(model.tr("隐私屏开启期间断开自动锁屏", "Required while Privacy Screen is active"))
                                        .font(.footnote)
                                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                                }
                                Spacer(minLength: 0)
                                Image(systemName: "lock.fill")
                                    .foregroundStyle(.mint)
                            }
                            .multilineTextAlignment(.leading)
                            .padding(.horizontal, 13)
                            .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
                            .background(Color.white.opacity(0.10), in: Capsule())
                            .overlay { Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.6).allowsHitTesting(false) }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityValue(model.tr("隐私屏强制开启", "Forced"))
                    } else {
                        glassSwitchRow(
                            title: lockTitle,
                            isOn: Binding(
                                get: { model.vdisplayPreferences.lockOnDisconnect },
                                set: { model.setLockOnDisconnect($0) }
                            ),
                            disabled: !model.privacyAllowed || model.phase != .connected
                        )
                    }
                }
            }
        } right: {
            glassCard(title: model.tr("系统控制", "System Controls"), icon: "keyboard", tint: .mint) {
                VStack(spacing: 9) {
                    let sysKeyDisabled = model.phase != .connected
                        || !model.canSendSessionInput
                        || (!model.hostMac && model.hostLinux)
                    Button {
                        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                        if model.hostMac {
                            model.sendMacForceQuit()
                            model.showToast(model.tr("已发送强制退出 (⌘⌥Esc)", "Sent Force Quit (⌘⌥Esc)"))
                        } else {
                            model.sendCtrlAltDel()
                            model.showToast(model.tr("已发送 Ctrl+Alt+Del", "Sent Ctrl+Alt+Del"))
                        }
                    } label: {
                        Label(
                            model.hostMac
                                ? model.tr("强制退出 (⌘⌥Esc)", "Force Quit (⌘⌥Esc)")
                                : model.tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"),
                            systemImage: model.hostMac ? "xmark.octagon" : "key.horizontal"
                        )
                        .font(.subheadline.weight(.semibold))
                        .fixedSize(horizontal: false, vertical: true)
                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                        .padding(.horizontal, 13)
                        .frame(maxWidth: .infinity, minHeight: 46)
                        .background(Color.white.opacity(0.10), in: Capsule())
                        .overlay { Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.6).allowsHitTesting(false) }
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .disabled(sysKeyDisabled)
                    .opacity(sysKeyDisabled ? 0.48 : 1)

                    if model.remoteLocked && model.remoteCanUnlock {
                        Button {
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            model.triggerManualUnlock()
                        } label: {
                            VStack(spacing: 3) {
                                Label(model.tr("解锁电脑", "Unlock Computer"), systemImage: "lock.open.fill")
                                    .font(.subheadline.weight(.semibold))
                                if !model.hasActiveUnlockCredential {
                                    Text(model.tr("未配置凭据", "Not Set"))
                                        .font(.footnote)
                                }
                            }
                            .fixedSize(horizontal: false, vertical: true)
                            .foregroundStyle(Theme.ControlCenter.inkDark)
                            .padding(.horizontal, 13)
                            .frame(maxWidth: .infinity, minHeight: 46)
                            .background(Theme.ControlCenter.activeFill, in: Capsule())
                            .contentShape(Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    // MARK: - Subpage 5: Input, Peripherals, PiP & Clipboard

    private func inputSubpage(isDualColumn: Bool) -> some View {
        subpageDualColumn(isDualColumn: isDualColumn) {
            VStack(spacing: 10) {
                glassCard(title: model.tr("画中画与触控", "PiP & Touch"), icon: "pip.enter", tint: .purple) {
                    VStack(alignment: .leading, spacing: 10) {
                        Button {
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            onClose()
                            model.togglePictureInPicture()
                        } label: {
                            HStack {
                                Label(
                                    model.pictureInPicturePhase == .idle
                                        ? model.tr("开启画中画", "Start Picture in Picture")
                                        : model.tr("关闭画中画", "Stop Picture in Picture"),
                                    systemImage: model.pictureInPicturePhase == .idle ? "pip.enter" : "pip.exit"
                                )
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(Theme.ControlCenter.textPrimary)
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(Theme.ControlCenter.textTertiary)
                            }
                            .padding(.horizontal, 10)
                            .frame(height: 36)
                            .background(Color.white.opacity(0.10), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                            .overlay { RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Color.white.opacity(0.14), lineWidth: 0.6).allowsHitTesting(false) }
                        }
                        .buttonStyle(.plain)
                        .disabled(model.pictureInPicturePhase == .stopping ||
                                  (model.pictureInPicturePhase == .idle && !model.canStartPictureInPicture))
                        .opacity((model.pictureInPicturePhase == .stopping ||
                                  (model.pictureInPicturePhase == .idle && !model.canStartPictureInPicture)) ? 0.45 : 1)

                        glassSwitchRow(
                            title: model.tr("原生多点触控", "Native Multi-Touch"),
                            subtitle: model.touchCapable
                                ? model.tr("最多直传 10 个触点，多指手势交给电脑处理。", "Forward up to 10 fingers directly to the computer.")
                                : model.tr("当前主机或会话不支持原生触控。", "Native touch is unavailable in this session."),
                            isOn: Binding(
                                get: { model.touchMode == .native },
                                set: { model.setTouchMode($0 ? .native : model.defaultTouchMode) }
                            ),
                            disabled: !model.touchCapable || !model.canSendSessionInput
                        )
                    }
                }

                if UIDevice.current.userInterfaceIdiom == .pad, isStreaming {
                    glassCard(title: model.tr("外接鼠标锁定", "External Mouse Lock"), icon: "computermouse.fill", tint: .purple) {
                        VStack(alignment: .leading, spacing: 8) {
                            if screen.mouseLockPaused {
                                Button {
                                    playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                                    screen.cancelPausedMouseLock()
                                } label: {
                                    Label(model.tr("取消鼠标自动恢复", "Cancel Mouse Lock Resume"), systemImage: "lock.open")
                                        .font(.system(size: 12, weight: .semibold))
                                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                                        .frame(maxWidth: .infinity)
                                        .frame(height: 34)
                                        .background(Color.white.opacity(0.11), in: Capsule())
                                }
                                .buttonStyle(.plain)
                            } else {
                                Button {
                                    playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                                    onLockMouse()
                                } label: {
                                    Label(model.tr("锁定外接鼠标", "Lock External Mouse"), systemImage: "computermouse")
                                        .font(.system(size: 12, weight: .semibold))
                                        .foregroundStyle(Theme.ControlCenter.inkDark)
                                        .frame(maxWidth: .infinity)
                                        .frame(height: 34)
                                        .background(Theme.ControlCenter.activeFill, in: Capsule())
                                }
                                .buttonStyle(.plain)
                            }
                            Text(model.tr(
                                "短按 Esc 发送到电脑，长按 1 秒或轻点「解锁鼠标」退出锁定。",
                                "Tap Esc to send to the computer. Hold for 1 second or tap Unlock Mouse to release."
                            ))
                            .font(.system(size: 10))
                            .foregroundStyle(Theme.ControlCenter.textTertiary)
                        }
                    }
                }
            }
        } right: {
            VStack(spacing: 10) {
                if model.phase == .connected {
                        glassCard(title: model.tr("剪贴板", "Clipboard"), icon: "doc.on.clipboard.fill", tint: .purple) {
                        VStack(alignment: .leading, spacing: 10) {
                            glassSwitchRow(
                                title: model.tr("剪贴板双向同步", "Clipboard Sync"),
                                isOn: Binding(
                                    get: { model.clipboardSyncEnabled },
                                    set: { model.setClipboardSyncEnabled($0) }
                                )
                            )
                            if model.clipboardSyncEnabled {
                                glassSwitchRow(
                                    title: model.tr("切回前台自动发送到电脑", "Auto-Send on Foreground"),
                                    isOn: Binding(
                                        get: { model.clipboardAutoPush },
                                        set: { model.setClipboardAutoPush($0) }
                                    )
                                )
                            }
                            HStack {
                                Text(model.tr("手动发送剪贴板到电脑", "Send Clipboard to \(model.hostShortName)"))
                                    .font(.system(size: 11.5, weight: .medium))
                                    .foregroundStyle(Theme.ControlCenter.textPrimary)
                                Spacer()
                                PasteButton(payloadType: ClipboardTransferItem.self) { items in
                                    if let first = items.first {
                                        model.sendClipboardFromPasteButton(first.payload)
                                    }
                                }
                                .labelStyle(.titleAndIcon)
                                .controlSize(.small)
                                .tint(Theme.ControlCenter.activeFill)
                            }
                            if let status = model.lastClipboardStatus {
                                Text(status.label(isEnglish: model.isEnglish, host: model.hostShortName))
                                    .font(.system(size: 10))
                                    .foregroundStyle(Theme.ControlCenter.textTertiary)
                            }
                        }
                    }
                }

                if model.phase == .connected && !model.hostMac {
                    glassCard(title: model.tr("外接手柄", "Game Controllers"), meta: gamepadDriverStatus, icon: "gamecontroller.fill", tint: .purple) {
                        VStack(alignment: .leading, spacing: 10) {
                            glassSwitchRow(
                                title: model.tr("转发外接手柄", "Forward Controllers"),
                                isOn: $model.gamepadEnabled
                            )

                            if !gamepads.names.isEmpty {
                                VStack(alignment: .leading, spacing: 4) {
                                    ForEach(gamepads.names, id: \.self) { name in
                                        Text(name)
                                            .font(.system(size: 11, weight: .medium))
                                            .foregroundStyle(Theme.ControlCenter.textSecondary)
                                    }
                                }
                            }

                            glassSwitchRow(
                                title: model.tr("手柄震动", "Controller Rumble"),
                                isOn: $model.gamepadRumbleEnabled,
                                disabled: !model.gamepadEnabled
                            )

                            if model.gamepadDriver == .installing {
                                HStack(spacing: 8) {
                                    ProgressView().tint(.white)
                                    Text(model.tr("正在安装 ViGEmBus…", "Installing ViGEmBus…"))
                                        .font(.system(size: 11))
                                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                                }
                            }

                            if !model.gamepadDriverError.isEmpty {
                                Text(model.gamepadDriverError)
                                    .font(.system(size: 10.5))
                                    .foregroundStyle(Theme.ControlCenter.danger)
                            }

                            if model.gamepadDriver.canInstall {
                                Button {
                                    gamepadInstallToken = model.sessionGeneration
                                } label: {
                                    Text(model.tr("在电脑上安装手柄驱动…", "Install Controller Driver on PC…"))
                                        .font(.system(size: 11.5, weight: .semibold))
                                        .foregroundStyle(Theme.ControlCenter.inkDark)
                                        .frame(maxWidth: .infinity)
                                        .frame(height: 32)
                                        .background(Theme.ControlCenter.activeFill, in: Capsule())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - Subpage 6: Touch & Feedback

    private func touchFeedbackSubpage(isDualColumn: Bool) -> some View {
        subpageDualColumn(isDualColumn: isDualColumn) { rippleHapticCard } right: {
            VStack(spacing: 10) { wheelsKeyboardCard; appearanceCard }
        }
    }

    private var rippleHapticCard: some View {
        glassCard(title: model.tr("波纹与震动反馈", "Ripple & Haptic Matrix"), icon: "waveform.path", tint: .orange) {
            VStack(spacing: 8) {
                HStack(spacing: 6) {
                    Text(model.tr("操作方式", "Mode"))
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(model.tr("波纹", "Ripple"))
                        .frame(width: 50)
                    Text(model.tr("长按圈", "Hold Ring"))
                        .frame(width: 56)
                    Text(model.tr("震动", "Haptic"))
                        .frame(width: 54)
                }
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(Theme.ControlCenter.textTertiary)

                feedbackMatrixRow(MobileUiStrings.sessionFsTrackpad(isChinese: !model.isEnglish),
                                  ripple: \.trackpadRipple, hold: \.trackpadHoldRing, haptic: \.trackpadHaptic)
                feedbackMatrixRow(model.tr("直触", "Direct"),
                                  ripple: \.directRipple, hold: \.directHoldRing, haptic: \.directHaptic)
                feedbackMatrixRow(model.tr("原生多点", "Native Touch"), haptic: \.nativeTouchHaptic)
                feedbackMatrixRow(model.tr("键盘与滚轮", "Keys & Wheel"), haptic: \.keyboardWheelHaptic)
                feedbackMatrixRow(model.tr("界面按钮", "UI Controls"), haptic: \.uiHaptic)

                if model.feedbackPrefs.hasHoldCueWarning() {
                    HStack(spacing: 6) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 11, weight: .semibold))
                        Text(model.tr("长按右键当前无视觉和震动提示", "Long-press right-click currently has no visual or haptic cue."))
                            .font(.system(size: 10.5, weight: .medium))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .foregroundStyle(Theme.ControlCenter.warn)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(Theme.ControlCenter.warn.opacity(0.14), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
            }
        }
    }

    private var wheelsKeyboardCard: some View {
        glassCard(title: model.tr("辅助轮盘与键盘", "Wheels & Auto-Keyboard"), icon: "dial.low", tint: .orange) {
            VStack(spacing: 10) {
                MultiplierCapsuleSlider(
                    title: MobileUiStrings.feedbackFbScrollSpeedTitle(isChinese: !model.isEnglish),
                    pct: model.scrollSpeedPct,
                    hapticLevel: model.feedbackPrefs.uiHaptic
                ) { model.setScrollSpeedPct($0) }
                MultiplierCapsuleSlider(
                    title: MobileUiStrings.feedbackFbTrackpadSensitivityTitle(isChinese: !model.isEnglish),
                    pct: model.trackpadSensitivityPct,
                    hapticLevel: model.feedbackPrefs.uiHaptic
                ) { model.setTrackpadSensitivityPct($0) }
                glassSwitchRow(title: model.tr("悬浮滚轮", "Floating Scroll Wheel"), isOn: feedback(\.showScrollWheel))
                glassSwitchRow(title: model.tr("缩放平移轮盘", "Zoom Pan Wheel"), isOn: feedback(\.showPanWheel))
                glassSwitchRow(title: model.tr("三指轻点直接弹出系统键盘", "Three-Finger Tap Opens System Keyboard"),
                               isOn: feedback(\.threeFingerAutoIme))
                glassSwitchRow(title: model.tr("点击输入框自动弹出键盘", "Auto-Open Keyboard on Text Fields"),
                               isOn: feedback(\.tapTextAutoIme))
            }
        }
    }

    private var appearanceCard: some View {
        glassCard(title: model.tr("界面外观", "Appearance"), icon: "circle.lefthalf.filled", tint: .purple) {
            VStack(spacing: 10) {
                HStack(alignment: .center, spacing: 10) {
                    Text(model.tr("胶囊大小", "Capsule Size"))
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                    Spacer(minLength: 8)
                    glassSegmented(
                        options: CapsuleSize.allCases.map { ($0, $0.label(isEnglish: model.isEnglish)) },
                        selection: model.feedbackPrefs.capsuleSize
                    ) { feedback(\.capsuleSize).wrappedValue = $0 }
                    .frame(width: 120)
                }
                .frame(minHeight: 28)

                LiquidSlimSlider(
                    title: model.tr("背景通透度", "Background Translucency"),
                    value: $glassTranslucency,
                    range: 0...100,
                    detents: [0, GlassTranslucency.defaultValue, 50, 100],
                    hapticLevel: model.feedbackPrefs.uiHaptic,
                    style: .darkGlass
                )

                LiquidSlimSlider(
                    title: model.tr("背景磨砂", "Glass Blur"),
                    value: $glassBlur,
                    range: 0...100,
                    detents: [0, GlassBlur.defaultValue, 50, 100],
                    hapticLevel: model.feedbackPrefs.uiHaptic,
                    style: .darkGlass
                )
            }
        }
    }

    private func feedback<T>(_ field: WritableKeyPath<FeedbackPrefs, T>) -> Binding<T> {
        Binding(get: { model.feedbackPrefs[keyPath: field] }, set: { value in
            var prefs = model.feedbackPrefs
            prefs[keyPath: field] = value
            model.updateFeedbackPrefs(prefs)
        })
    }

    @ViewBuilder private func feedbackFlag(_ field: WritableKeyPath<FeedbackPrefs, Bool>?) -> some View {
        if let field {
            let toggle = feedback(field)
            glassPillToggle(title: toggle.wrappedValue ? model.tr("开", "On") : model.tr("关", "Off"),
                            active: toggle.wrappedValue) {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                toggle.wrappedValue.toggle()
            }
        } else {
            Text("—").font(.system(size: 11)).foregroundStyle(Color.white.opacity(0.26))
        }
    }

    private func feedbackMatrixRow(_ title: String, ripple: WritableKeyPath<FeedbackPrefs, Bool>? = nil,
                                   hold: WritableKeyPath<FeedbackPrefs, Bool>? = nil,
                                   haptic field: WritableKeyPath<FeedbackPrefs, HapticLevel>) -> some View {
        let level = feedback(field)
        return HStack(spacing: 6) {
            Text(title)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(Theme.ControlCenter.textPrimary)
                .frame(maxWidth: .infinity, alignment: .leading)
            feedbackFlag(ripple).frame(width: 50)
            feedbackFlag(hold).frame(width: 56)
            glassPillToggle(title: level.wrappedValue.label(isEnglish: model.isEnglish), active: level.wrappedValue != .off) {
                let next = level.wrappedValue.next()
                level.wrappedValue = next
                previewFeedbackHaptic(level: next)
            }
            .frame(width: 54)
        }
        .padding(.vertical, 3)
    }

    // MARK: - Subpage 7: File Transfer (24pt circular × dismiss)

    private var fileTransferSubpage: some View {
        VStack(spacing: 10) {
            HStack(spacing: 8) {
                if model.activeDevice != nil {
                    Button {
                        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                        importingFiles = true
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: "arrow.up")
                                .font(.system(size: 11.5, weight: .bold))
                            Text(model.tr("发文件", "Send Files"))
                                .font(.system(size: 12, weight: .semibold))
                                .lineLimit(1)
                        }
                        .foregroundStyle(Theme.ControlCenter.inkDark)
                        .frame(maxWidth: .infinity)
                        .frame(height: 34)
                        .background(Theme.ControlCenter.activeFill, in: Capsule())
                    }
                    .buttonStyle(.plain)

                    Button {
                        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                        pickingPhotos = true
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: "photo")
                                .font(.system(size: 11.5, weight: .semibold))
                            Text(model.tr("发照片或视频", "Photos / Videos"))
                                .font(.system(size: 12, weight: .semibold))
                                .lineLimit(1)
                        }
                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                        .frame(maxWidth: .infinity)
                        .frame(height: 34)
                        .background(Theme.ControlCenter.controlFill, in: Capsule())
                        .overlay {
                            Capsule()
                                .strokeBorder(Theme.ControlCenter.rimGradient, lineWidth: 0.75)
                                .allowsHitTesting(false)
                        }
                    }
                    .buttonStyle(.plain)
                }

                Button {
                    playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                    model.openFileTransferDir()
                    onClose()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "folder")
                            .font(.system(size: 11.5, weight: .semibold))
                        Text(model.tr("打开目录", "Folder"))
                            .font(.system(size: 12, weight: .semibold))
                            .lineLimit(1)
                    }
                    .foregroundStyle(Theme.ControlCenter.textPrimary)
                    .padding(.horizontal, 12)
                    .frame(maxWidth: model.activeDevice == nil ? .infinity : nil)
                    .frame(height: 34)
                    .background(Theme.ControlCenter.controlFill, in: Capsule())
                    .overlay {
                        Capsule()
                            .strokeBorder(Theme.ControlCenter.rimGradient, lineWidth: 0.75)
                            .allowsHitTesting(false)
                    }
                }
                .buttonStyle(.plain)
                .disabled(model.activeDevice == nil)
            }

            glassCard(title: model.tr("传输记录", "Transfers"), meta: "\(files.entries.count)", icon: "arrow.up.arrow.down", tint: .orange) {
                if files.entries.isEmpty {
                    Text(model.tr("暂无传输记录", "No transfers yet"))
                        .font(.system(size: 11.5))
                        .foregroundStyle(Theme.ControlCenter.textTertiary)
                        .frame(maxWidth: .infinity, alignment: .center)
                        .padding(.vertical, 12)
                } else {
                    VStack(spacing: 7) {
                        ForEach(files.entries) { entry in
                            switch entry {
                            case .job(let job): transferJobRow(job)
                            case .text(let text): ReceivedTextRow(item: text, model: model)
                            }
                        }
                    }
                }
            }
        }
    }

    private func transferJobRow(_ job: TransferJob) -> some View {
        let detail = (job.phase == "Failed" ? job.errorMessage : nil)
            ?? (job.progressLine.isEmpty ? transferPhaseLabel(job.phase) : job.progressLine)
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Image(systemName: job.isReceive ? "arrow.down" : "arrow.up")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(Theme.ControlCenter.textPrimary)
                    .frame(width: 24, height: 24)
                    .background(Color.white.opacity(0.12), in: Circle())

                VStack(alignment: .leading, spacing: 1.5) {
                    Text(job.title.isEmpty ? model.tr("文件传输", "File Transfer") : job.title)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                        .lineLimit(1)

                    Text("\(peerName(job.peerId)) · \(detail)")
                        .font(.system(size: 10))
                        .foregroundStyle(job.phase == "Failed" ? Theme.ControlCenter.danger : Theme.ControlCenter.textTertiary)
                        .lineLimit(1)
                }

                Spacer(minLength: 4)

                Text(transferPhaseLabel(job.phase))
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(transferPhaseColor(job.phase))
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(transferPhaseColor(job.phase).opacity(0.16), in: Capsule())

                if !job.isActive && !job.canCancel {
                    Button {
                        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                        files.dismissJob(job.jobId)
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(Theme.ControlCenter.textPrimary)
                            .frame(width: 24, height: 24)
                            .background(Color.white.opacity(0.115), in: Circle())
                            .overlay {
                                Circle()
                                    .strokeBorder(Theme.ControlCenter.rimGradient, lineWidth: 0.75)
                                    .allowsHitTesting(false)
                            }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(model.tr("清除此条记录", "Dismiss transfer"))
                }
            }

            if job.isActive || job.phase == "Completed" {
                GeometryReader { barGeo in
                    let pct = CGFloat(job.progressFraction)
                    ZStack(alignment: .leading) {
                        Capsule()
                            .fill(Color.black.opacity(0.36))
                        Capsule()
                            .fill(Theme.ControlCenter.activeFill)
                            .frame(width: max(0, barGeo.size.width * pct))
                    }
                }
                .frame(height: 4)
            }

            if job.canRetry || job.canCancel || job.phase == "Completed" {
                HStack(spacing: 8) {
                    if job.canRetry {
                        Button(MobileUiStrings.commonRetry(isChinese: !model.isEnglish)) {
                            files.retry(job.jobId, model: model)
                        }
                        .transferAction(ink: Theme.ControlCenter.inkDark, fill: Theme.ControlCenter.activeFill)
                    }
                    if job.canCancel {
                        Button(MobileUiStrings.commonCancel(isChinese: !model.isEnglish)) {
                            files.cancel(job.jobId, model: model)
                        }
                        .transferAction(ink: Theme.ControlCenter.danger, fill: Theme.ControlCenter.dangerFill)
                    }
                    if !job.isReceive, job.phase == "Completed" {
                        Button(model.tr("打开目录", "Folder")) {
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            model.openFileTransferDir()
                            onClose()
                        }
                        .transferAction(ink: Theme.ControlCenter.textPrimary, fill: Color.white.opacity(0.12))
                    }
                    if job.isReceive, job.phase == "Completed" {
                        if let url = job.savedURL {
                            Button(model.tr("打开", "Open")) {
                                previewURL = url
                            }
                            .transferAction(ink: Theme.ControlCenter.textPrimary, fill: Color.white.opacity(0.12))

                            ShareLink(item: url) {
                                Image(systemName: "square.and.arrow.up")
                                    .font(.system(size: 10.5, weight: .semibold))
                                    .foregroundStyle(Theme.ControlCenter.textPrimary)
                                    .frame(width: 28, height: 24)
                                    .background(Color.white.opacity(0.12), in: Capsule())
                            }
                            .buttonStyle(.plain)
                        }

                        Button(model.tr("打开目录", "Folder")) {
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            files.openReceiveFolder(model: model)
                        }
                        .transferAction(ink: Theme.ControlCenter.textPrimary, fill: Color.white.opacity(0.12))
                    }
                }
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 9)
        .background(Color.white.opacity(0.065), in: RoundedRectangle(cornerRadius: 15, style: .continuous))
    }

    // MARK: - Reusable Dark Liquid Glass Controls

    private func glassCard<Content: View>(
        title: String,
        meta: String? = nil,
        icon: String? = nil,
        tint: Color = .white,
        @ViewBuilder content: () -> Content
    ) -> AnyView {
        let card = VStack(alignment: .leading, spacing: 9) {
            HStack {
                HStack(spacing: 7) {
                    if let icon {
                        Image(systemName: icon)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(tint)
                            .frame(width: 18, height: 18)
                            .accessibilityHidden(true)
                    }
                    Text(title)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
                if let meta {
                    Text(meta)
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                        .monospacedDigit()
                        .lineLimit(1)
                }
            }
            content()
        }
        .padding(.horizontal, 13)
        .padding(.vertical, 11)
        .controlGlass(in: RoundedRectangle(cornerRadius: 24, style: .continuous), interactive: false)
        return AnyView(card)
    }

    private func glassChip(title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button {
            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
            action()
        } label: {
            Text(title)
                .font(.system(size: 10.5, weight: selected ? .semibold : .medium))
                .foregroundStyle(selected ? Theme.ControlCenter.inkDark : Theme.ControlCenter.textPrimary.opacity(0.88))
                .padding(.horizontal, 10)
                .frame(height: 25)
                .background(
                    selected ? Theme.ControlCenter.activeFill : Color.white.opacity(0.095),
                    in: Capsule()
                )
                .animation(reduceMotion ? nil : Theme.Motion.orbState, value: selected)
        }
        .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.95))
    }

    private func glassPillToggle(title: String, active: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(active ? Theme.ControlCenter.inkDark : Theme.ControlCenter.textSecondary)
                .frame(minWidth: 44, minHeight: 24)
                .padding(.horizontal, 8)
                .background(
                    active ? Theme.ControlCenter.activeFill : Color.white.opacity(0.09),
                    in: Capsule()
                )
                .animation(reduceMotion ? nil : Theme.Motion.orbState, value: active)
        }
        .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.95))
    }

    private func glassSwitchRow(
        title: String,
        subtitle: String? = nil,
        isOn: Binding<Bool>,
        disabled: Bool = false
    ) -> some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(Theme.ControlCenter.textPrimary)
                if let subtitle {
                    Text(subtitle)
                        .font(.system(size: 10))
                        .foregroundStyle(Theme.ControlCenter.textTertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 8)
            GlassSwitch(isOn: isOn, disabled: disabled) {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
            }
        }
        .opacity(disabled ? 0.45 : 1)
    }

    @ViewBuilder
    private func subpageDualColumn<Left: View, Right: View>(
        isDualColumn: Bool,
        @ViewBuilder left: () -> Left,
        @ViewBuilder right: () -> Right
    ) -> some View {
        if isDualColumn {
            HStack(alignment: .top, spacing: 12) {
                left()
                    .frame(maxWidth: .infinity, alignment: .top)
                right()
                    .frame(maxWidth: .infinity, alignment: .top)
            }
        } else {
            VStack(spacing: 10) {
                left()
                right()
            }
        }
    }

    private func glassSegmented<T: Hashable>(
        options: [(T, String)],
        selection: T,
        disabled: Bool = false,
        disabledValues: Set<T> = [],
        onSelect: @escaping (T) -> Void
    ) -> some View {
        GlassSegmentedBar(
            options: options,
            selection: selection,
            disabled: disabled,
            disabledValues: disabledValues,
            hapticLevel: model.feedbackPrefs.uiHaptic,
            onSelect: onSelect
        )
    }

    // MARK: - Helpers & Live Summaries

    /// Subtle `12pt` horizontal slide + fade matching Android `FullscreenControlCenter.kt` (`220ms` in / `180ms` out).
    private var subpageTransition: AnyTransition {
        if reduceMotion { return .opacity }
        let enterOffset: CGFloat = navigatingForward ? 12 : -12
        let exitOffset: CGFloat = navigatingForward ? -12 : 12
        return .asymmetric(
            insertion: .modifier(
                active: HorizontalSlideModifier(offset: enterOffset, opacity: 0),
                identity: HorizontalSlideModifier(offset: 0, opacity: 1)
            ).animation(Theme.Motion.controlCenterSubpageIn),
            removal: .modifier(
                active: HorizontalSlideModifier(offset: exitOffset, opacity: 0),
                identity: HorizontalSlideModifier(offset: 0, opacity: 1)
            ).animation(Theme.Motion.controlCenterSubpageOut)
        )
    }

    private func navigate(to next: Page) {
        navigatingForward = next != .root
        let event = next == .root ? ["action": "back"] : ["action": "open_page", "page": next.rawValue]
        withAnimation(reduceMotion ? nil : Theme.Motion.controlCenterSubpageIn) { _ = model.navigate(event) }
    }

    private func formattedSampleRate(_ rateHz: Int) -> String {
        let hz = rateHz > 0 ? rateHz : 48000
        if hz % 1000 == 0 {
            return "\(hz / 1000) kHz"
        }
        return String(format: "%.1f kHz", Double(hz) / 1000.0)
    }

    private func formattedBitrate(_ kbps: Int) -> String {
        if kbps >= 1000 {
            return String(format: "%.1f Mbps", Double(kbps) / 1000.0)
        }
        return "\(max(0, kbps)) kbps"
    }

    private func pageTitle(_ target: Page) -> String {
        switch target {
        case .root: return model.tr("控制中心", "Control Center")
        case .display: return model.tr("显示器管理", "Displays")
        case .audio: return model.tr("声音设置", "Audio")
        case .quality: return MobileUiStrings.sessionFsNavQualityTitle(isChinese: !model.isEnglish)
        case .security: return MobileUiStrings.securityFsNavSecurityTitle(isChinese: !model.isEnglish)
        case .input: return model.tr("输入与外设", "Input & Peripherals")
        case .touchFeedback: return model.tr("触控与反馈", "Touch & Feedback")
        case .fileTransfer: return MobileUiStrings.sessionCcFiles(isChinese: !model.isEnglish)
        }
    }

    private var audioHeaderSummary: String {
        guard model.audioEnabled else { return model.tr("未传回本机", "Stream Off") }
        return model.audio.statusSummary
    }

    private var qualitySummary: String {
        let path = telemetry.stats.pathLabel(isEnglish: model.isEnglish)
        let res = QualityPrefs.resOptions.first(where: { $0.value == model.quality.resPreset })?.label ?? "自动"
        let resText = model.quality.resPreset == 0
            ? MobileUiStrings.sessionFsAuto(isChinese: !model.isEnglish)
            : (model.quality.resPreset == 1 ? MobileUiStrings.sessionFsNative(isChinese: !model.isEnglish) : res)
        let fpsText = model.quality.fpsPreset == 0
            ? MobileUiStrings.sessionFsAuto(isChinese: !model.isEnglish)
            : "\(model.quality.fpsPreset) fps"
        return path.isEmpty ? "\(resText) · \(fpsText)" : "\(path) · \(resText) · \(fpsText)"
    }

    private var securitySummary: String {
        switch model.privacyMode {
        case "physical": return model.tr("物理熄屏中", "Physical Off")
        case "overlay": return model.tr("黑屏遮罩中", "Overlay On")
        case "off": return MobileUiStrings.sessionFsStateOff(isChinese: !model.isEnglish)
        default: return model.tr("尚未报告", "Not reported")
        }
    }

    private var inputSummary: String {
        switch model.touchMode {
        case .trackpad: return MobileUiStrings.sessionFsTrackpad(isChinese: !model.isEnglish)
        case .direct: return model.tr("直触", "Direct")
        case .native: return model.tr("多点触控", "Multi-Touch")
        }
    }

    private var fileTransferSummary: String {
        switch files.entries.first {
        case .job(let job) where job.isActive:
            let pct = Int((job.progressFraction * 100).rounded())
            return model.tr("\(files.activeCount) 项传输中 · \(pct)%", "\(files.activeCount) active · \(pct)%")
        case .job(let job): return job.title.isEmpty ? transferPhaseLabel(job.phase) : job.title
        case .text(let item): return item.text
        case nil: return model.tr("暂无传输记录", "No transfers yet")
        }
    }

    private var connectionMetricsLine: String {
        let stats = telemetry.stats
        var parts = ["\(stats.fps) fps", "\(stats.rttMs) ms"]
        let path = stats.pathLabel(isEnglish: model.isEnglish)
        if !path.isEmpty { parts.append(path) }
        return parts.joined(separator: " · ")
    }

    private var privacySubtitle: String {
        if !model.privacyAllowed && !model.privacyScreen {
            return model.tr("当前会话没有隐私控制权限", "Privacy controls unavailable")
        }
        if model.privacyScreen {
            return model.privacyPhysical
                ? model.tr("点击恢复电脑物理屏幕", "Tap to restore host displays")
                : model.tr("点击撤下电脑黑屏遮罩", "Tap to remove black overlay")
        }
        if model.hostMac {
            return model.tr("隐藏 Mac 屏幕并停用本机键鼠", "Hide Mac displays and block local input")
        }
        return displayedPrivacyOverlay
            ? model.tr("以黑屏遮罩隐藏电脑屏幕", "Hide host screen with black overlay")
            : model.tr("以物理熄屏关闭电脑显示器", "Power off host physical monitors")
    }

    private var gamepadDriverStatus: String {
        switch model.gamepadDriver {
        case .unknown: return model.tr("主机未报告", "Not reported")
        case .missing: return model.tr("未安装", "Not installed")
        case .installing: return model.tr("安装中", "Installing")
        case .installed: return model.tr("已安装", "Installed")
        case .failed: return model.tr("安装失败", "Install failed")
        }
    }

    private func peerName(_ id: String) -> String {
        model.devices.first { $0.id == id }?.displayName ?? String(id.prefix(8))
    }

    private func transferPhaseLabel(_ phase: String) -> String {
        switch phase {
        case "Preparing": return model.tr("准备中", "Preparing")
        case "Transferring": return model.tr("传输中", "Transferring")
        case "Reconnecting": return model.tr("重连中", "Reconnecting")
        case "Completed": return model.tr("已完成", "Completed")
        case "Cancelled": return model.tr("已取消", "Cancelled")
        case "Failed": return model.tr("失败", "Failed")
        default: return phase
        }
    }

    private func transferPhaseColor(_ phase: String) -> Color {
        switch phase {
        case "Reconnecting": return Theme.ControlCenter.warn
        case "Completed": return Theme.ControlCenter.pingGreen
        case "Failed": return Theme.ControlCenter.danger
        default: return Theme.ControlCenter.textPrimary
        }
    }
}

/// Subtle fixed-offset horizontal slide + opacity modifier for Control Center subpage transitions.
private struct HorizontalSlideModifier: ViewModifier {
    let offset: CGFloat
    let opacity: Double

    func body(content: Content) -> some View {
        content
            .offset(x: offset)
            .opacity(opacity)
    }
}

/// Segmented control with a spring-gliding pure-white thumb matching Android's `P2SegmentedBar`.
private struct GlassSegmentedBar<T: Hashable>: View {
    let options: [(T, String)]
    let selection: T
    var disabled: Bool = false
    var disabledValues: Set<T> = []
    var hapticLevel: HapticLevel = .light
    let onSelect: (T) -> Void

    @Namespace private var thumbNamespace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 3) {
            ForEach(options, id: \.0) { value, label in
                let isSelected = selection == value
                let itemDisabled = disabled || disabledValues.contains(value)
                Button {
                    guard !itemDisabled, !isSelected else { return }
                    playFeedbackHaptic(level: hapticLevel, style: .light)
                    onSelect(value)
                } label: {
                    Text(label)
                        .font(.system(size: 10.5, weight: isSelected ? .semibold : .medium))
                        .lineLimit(1)
                        .minimumScaleFactor(0.72)
                        .padding(.horizontal, 2)
                        .foregroundStyle(isSelected ? Theme.ControlCenter.inkDark : Theme.ControlCenter.textSecondary)
                        .frame(maxWidth: .infinity, minHeight: 24, maxHeight: 24, alignment: .center)
                        .background {
                            if isSelected {
                                Capsule()
                                    .fill(Theme.ControlCenter.activeFill)
                                    .matchedGeometryEffect(id: "segThumb", in: thumbNamespace)
                            }
                        }
                }
                .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.96))
                .disabled(itemDisabled)
                .opacity(disabledValues.contains(value) ? 0.4 : 1)
            }
        }
        .padding(3)
        .background(Color.black.opacity(0.30), in: Capsule())
        .overlay {
            Capsule()
                .strokeBorder(Color.white.opacity(0.12), lineWidth: 0.5)
                .allowsHitTesting(false)
        }
        .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.segmentedThumb, value: selection)
        .opacity(disabled ? 0.45 : 1)
    }
}

/// Pure-white Liquid Glass switch (`SLIM-G6-A`, zero system blue/green tint).
private struct GlassSwitch: View {
    @Binding var isOn: Bool
    var disabled: Bool = false
    var onToggle: () -> Void = {}
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            guard !disabled else { return }
            onToggle()
            withAnimation(reduceMotion ? Theme.Motion.fade : Theme.Motion.switchKnob) {
                isOn.toggle()
            }
        } label: {
            ZStack(alignment: isOn ? .trailing : .leading) {
                Capsule()
                    .fill(isOn ? Theme.ControlCenter.activeFill : Color.black.opacity(0.34))
                    .overlay {
                        if isOn {
                            Capsule()
                                .strokeBorder(Theme.ControlCenter.rimWhiteActive, lineWidth: 0.75)
                                .allowsHitTesting(false)
                        } else {
                            Capsule()
                                .strokeBorder(Color.white.opacity(0.12), lineWidth: 0.5)
                                .allowsHitTesting(false)
                        }
                    }
                    .frame(width: 38, height: 22)

                Circle()
                    .fill(isOn ? Theme.ControlCenter.inkDark : Color.white.opacity(0.88))
                    .frame(width: 18, height: 18)
                    .padding(2)
            }
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(isOn ? "On" : "Off")
    }
}

/// Custom capsule-bar slider matching Android's `L2SlimSlider` (smooth drag, tap-to-seek, haptic detents).
struct LiquidSlimSlider: View {
    enum Style {
        case darkGlass
        case adaptive
    }

    let title: String
    var systemImage: String? = nil
    @Binding var value: Double
    var range: ClosedRange<Double> = 0...100
    var detents: [Double] = [0, 50, 100]
    var hapticLevel: HapticLevel = .light
    var style: Style = .darkGlass

    @State private var isDragging = false
    @State private var lastDetentHit: Int?
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var normalized: Double {
        let span = range.upperBound - range.lowerBound
        guard span > 0 else { return 0 }
        return min(max((value - range.lowerBound) / span, 0), 1)
    }

    private var percentText: String {
        "\(Int(value.rounded()))%"
    }

    private var trackFill: Color {
        switch style {
        case .darkGlass:
            return Color.black.opacity(0.38)
        case .adaptive:
            return colorScheme == .dark ? Color.white.opacity(0.12) : Color.black.opacity(0.10)
        }
    }

    private var trackRim: Color {
        switch style {
        case .darkGlass:
            return Color.white.opacity(0.14)
        case .adaptive:
            return colorScheme == .dark ? Color.white.opacity(0.16) : Color.black.opacity(0.08)
        }
    }

    private var barFill: Color {
        switch style {
        case .darkGlass:
            return Theme.ControlCenter.activeFill
        case .adaptive:
            return colorScheme == .dark ? Color.white.opacity(0.92) : Color.accentColor
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 8) {
                if let systemImage {
                    Label(title, systemImage: systemImage)
                        .font(style == .darkGlass ? .system(size: 12, weight: .medium) : .body)
                        .foregroundStyle(style == .darkGlass ? Theme.ControlCenter.textPrimary : .primary)
                } else {
                    Text(title)
                        .font(style == .darkGlass ? .system(size: 12, weight: .medium) : .body)
                        .foregroundStyle(style == .darkGlass ? Theme.ControlCenter.textPrimary : .primary)
                }
                Spacer(minLength: 8)
                Text(percentText)
                    .font(style == .darkGlass ? .system(size: 11, weight: .medium) : .subheadline)
                    .monospacedDigit()
                    .foregroundStyle(style == .darkGlass ? Theme.ControlCenter.textSecondary : .secondary)
            }

            GeometryReader { geo in
                let width = max(geo.size.width, 1)
                let fillWidth = max(normalized > 0 ? 10 : 0, width * CGFloat(normalized))

                ZStack(alignment: .leading) {
                    Capsule()
                        .fill(trackFill)

                    Capsule()
                        .fill(barFill)
                        .frame(width: min(fillWidth, width))
                }
                .clipShape(Capsule())
                .overlay {
                    Capsule()
                        .strokeBorder(trackRim, lineWidth: 0.5)
                        .allowsHitTesting(false)
                }
                .scaleEffect(
                    x: isDragging ? 1.01 : 1.0,
                    y: isDragging ? 1.08 : 1.0,
                    anchor: .center
                )
                .animation(reduceMotion ? nil : Theme.Motion.sliderStretch, value: isDragging)
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { gesture in
                            if !isDragging {
                                isDragging = true
                                lastDetentHit = Int(value.rounded())
                                playFeedbackHaptic(level: hapticLevel, style: .light)
                            }
                            let frac = min(max(Double(gesture.location.x / width), 0), 1)
                            let raw = range.lowerBound + frac * (range.upperBound - range.lowerBound)
                            let stepped = raw.rounded()
                            if Int(stepped) != Int(value.rounded()) {
                                let prev = value.rounded()
                                value = stepped
                                triggerDetentIfCrossed(from: prev, to: stepped)
                            }
                        }
                        .onEnded { _ in
                            isDragging = false
                            lastDetentHit = nil
                            playFeedbackHaptic(level: hapticLevel, style: .light)
                        }
                )
            }
            .frame(height: 20)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(title)
            .accessibilityValue(percentText)
            .accessibilityAdjustableAction { direction in
                let step = 5.0
                switch direction {
                case .increment:
                    value = min(range.upperBound, (value + step).rounded())
                    playFeedbackHaptic(level: hapticLevel, style: .light)
                case .decrement:
                    value = max(range.lowerBound, (value - step).rounded())
                    playFeedbackHaptic(level: hapticLevel, style: .light)
                @unknown default:
                    break
                }
            }
        }
    }

    private func triggerDetentIfCrossed(from prev: Double, to next: Double) {
        for detent in detents {
            let d = detent.rounded()
            let crossed = (prev < d && next >= d) || (prev > d && next <= d) || next == d
            if crossed && lastDetentHit != Int(d) {
                lastDetentHit = Int(d)
                playFeedbackHaptic(level: hapticLevel, style: .light)
                return
            }
        }
    }
}

private extension View {
    @ViewBuilder
    func controlGlass<S: Shape>(in shape: S, active: Bool = false, interactive: Bool = false) -> some View {
        if #available(iOS 26.0, *) {
            glassEffect(.regular.tint(active ? .blue : nil).interactive(interactive), in: shape)
        } else if active {
            background(Color.blue, in: shape)
        } else {
            background(.regularMaterial, in: shape)
        }
    }

    func transferAction(ink: Color, fill: Color) -> some View {
        font(.system(size: 10.5, weight: .semibold))
            .foregroundStyle(ink).padding(.horizontal, 10).frame(height: 24)
            .background(fill, in: Capsule()).buttonStyle(.plain)
    }
}
