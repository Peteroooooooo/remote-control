import SwiftUI

/// Controls floating at the top of the remote screen: disconnect, touch mode, zoom reset,
/// keyboard and the overflow menu. Separate Liquid Glass controls on iOS 26 and later; one
/// material capsule with thin dividers before. The caller places it in a `GlassGroup`.
struct SessionToolbar: View {
    @ObservedObject var model: AppModel
    @ObservedObject var screen: ScreenController
    let keyBarOpen: Bool
    let onKeyboard: () -> Void

    @Namespace private var glassNamespace
    @Environment(\.accessibilityShowButtonShapes) private var showButtonShapes

    var body: some View {
        Group {
            if supportsLiquidGlass {
                glassLayout
            } else {
                capsuleLayout
            }
        }
        // The controls have fixed 44 pt frames, so cap the glyph size at large text sizes.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .animation(Theme.Motion.quick, value: screen.zoomed)
    }

    // MARK: - Layouts

    /// iOS 26 and later: one glass shape per control, tinted keyboard button while the key
    /// bar is open. The zoom reset button morphs in and out of its neighbours.
    private var glassLayout: some View {
        HStack(spacing: Theme.Spacing.s) {
            disconnectButton
                .overlay { borderIfNeeded(Circle()) }
                .floatingGlass(in: Circle(), interactive: true)
                .glassID("disconnect", in: glassNamespace)

            touchModeButton
                .overlay { borderIfNeeded(Capsule()) }
                .floatingGlass(in: Capsule(), interactive: true)
                .glassID("touchMode", in: glassNamespace)

            if screen.zoomed {
                resetZoomButton
                    .overlay { borderIfNeeded(Circle()) }
                    .floatingGlass(in: Circle(), interactive: true)
                    .glassID("resetZoom", in: glassNamespace)
            }

            keyboardButton
                .overlay { borderIfNeeded(Circle()) }
                .floatingGlass(in: Circle(), interactive: true, tint: keyboardTint)
                .glassID("keyboard", in: glassNamespace)

            moreMenu
                .overlay { borderIfNeeded(Circle()) }
                .floatingGlass(in: Circle(), interactive: true)
                .glassID("more", in: glassNamespace)
        }
        .foregroundStyle(.primary)
    }

    /// Before iOS 26: the original single capsule with thin dividers and white symbols.
    private var capsuleLayout: some View {
        HStack(spacing: 2) {
            disconnectButton
            divider
            touchModeButton
            if screen.zoomed {
                divider
                resetZoomButton
            }
            divider
            keyboardButton
                .background(keyboardFallbackFill, in: Circle())
            divider
            moreMenu
        }
        .foregroundStyle(.white)
        .padding(.horizontal, Theme.Spacing.xs)
        .floatingGlass(in: Capsule())
    }

    // MARK: - Controls

    private var disconnectButton: some View {
        Button(action: disconnect) {
            iconLabel("断开", systemImage: "chevron.left")
        }
        .buttonStyle(.plain)
    }

    private var touchModeButton: some View {
        Button(action: toggleTouchMode) {
            // Falls back to the symbol alone when a narrow window can't fit the mode name.
            ViewThatFits(in: .horizontal) {
                Label(touchModeName, systemImage: touchModeSymbol)
                    .labelStyle(.titleAndIcon)
                Label(touchModeName, systemImage: touchModeSymbol)
                    .labelStyle(.iconOnly)
            }
            .font(.subheadline)
            .padding(.horizontal, Theme.Spacing.m)
            .frame(minWidth: Theme.Size.hit, minHeight: Theme.Size.hit)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("触控模式")
        .accessibilityValue(touchModeName)
        .accessibilityHint(touchModeHint)
    }

    private var resetZoomButton: some View {
        Button(action: resetZoom) {
            iconLabel("恢复原大小", systemImage: "arrow.down.right.and.arrow.up.left")
        }
        .buttonStyle(.plain)
    }

    private var keyboardButton: some View {
        Button(action: onKeyboard) {
            iconLabel("键盘", systemImage: keyBarOpen ? "keyboard.chevron.compact.down" : "keyboard")
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(keyBarOpen ? .isSelected : [])
    }

    private var moreMenu: some View {
        Menu {
            if !infoLine.isEmpty {
                Text(infoLine)
            }
            if model.monitors.count > 1 {
                Section("显示器") {
                    ForEach(model.monitors) { monitor in
                        Button {
                            model.selectMonitor(monitor.index)
                        } label: {
                            if monitor.index == model.currentMonitor {
                                Label("\(monitor.title) · \(monitor.shortRes)", systemImage: "checkmark")
                            } else {
                                Text("\(monitor.title) · \(monitor.shortRes)")
                            }
                        }
                    }
                }
            }
            Toggle("只走中转", isOn: relayOnlyBinding)
            Toggle("显示帧率与延迟", isOn: statsHudBinding)
            Button(role: .destructive, action: disconnect) {
                Label("断开连接", systemImage: "xmark.circle")
            }
        } label: {
            iconLabel("更多选项", systemImage: "ellipsis")
        }
    }

    /// An icon-only label in a 44 pt circle that keeps its text for VoiceOver.
    private func iconLabel(_ title: String, systemImage: String) -> some View {
        Label(title, systemImage: systemImage)
            .labelStyle(.iconOnly)
            .font(.body)
            .frame(width: Theme.Size.hit, height: Theme.Size.hit)
            .contentShape(Circle())
    }

    /// Visible edge for custom glass controls when Show Borders / Button Shapes is on.
    @ViewBuilder
    private func borderIfNeeded<S: InsettableShape>(_ shape: S) -> some View {
        if showButtonShapes {
            shape.strokeBorder(Color.primary.opacity(0.6), lineWidth: 1)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }

    private var divider: some View {
        Rectangle()
            .fill(.white.opacity(0.18))
            .frame(width: 0.5, height: 20)
            .accessibilityHidden(true)
    }

    // MARK: - State

    private var touchModeName: String {
        model.touchMode == .trackpad ? "触控板" : "直触"
    }

    private var touchModeSymbol: String {
        model.touchMode == .trackpad ? "rectangle.and.hand.point.up.left" : "hand.point.up.left"
    }

    private var touchModeHint: String {
        model.touchMode == .trackpad ? "轻点切换为直触" : "轻点切换为触控板"
    }

    /// Accent glass on the keyboard button while the key bar is open: the one tinted control.
    private var keyboardTint: Color? {
        keyBarOpen ? Color.accentColor : nil
    }

    /// The same open-state signal for the pre-iOS 26 capsule, as a fill inside the material.
    private var keyboardFallbackFill: Color {
        keyBarOpen ? Theme.Colors.onGlassActive : Color.clear
    }

    private var infoLine: String {
        let s = model.stats
        var parts: [String] = []
        if let name = model.activeDevice?.displayName { parts.append(name) }
        if !s.pathLabel.isEmpty { parts.append(s.pathLabel) }
        if s.rttMs > 0 { parts.append("\(s.rttMs) ms") }
        if s.fps > 0 { parts.append("\(s.fps) fps") }
        return parts.joined(separator: " · ")
    }

    private var relayOnlyBinding: Binding<Bool> {
        Binding(get: { model.relayOnly }, set: { model.setRelayOnly($0) })
    }

    private var statsHudBinding: Binding<Bool> {
        Binding(get: { model.showStatsHud }, set: { model.setShowStatsHud($0) })
    }

    // MARK: - Actions

    private func disconnect() {
        model.disconnect()
    }

    private func toggleTouchMode() {
        model.setTouchMode(model.touchMode == .trackpad ? .direct : .trackpad)
    }

    private func resetZoom() {
        screen.resetZoom()
    }
}
