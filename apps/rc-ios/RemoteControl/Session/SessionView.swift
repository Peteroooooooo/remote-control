import SwiftUI
import UIKit

/// Preference key reporting the bottom edge of the open key bar in global coordinates.
private struct TopControlsBottomKey: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

/// Full-screen remote desktop with the floating 4-edge capsule, key bar, inline unlock dialog, and wheels.
struct SessionView: View {
    @ObservedObject var model: AppModel
    @StateObject private var screen = ScreenController()
    private var gamepads: GamepadController { model.gamepads }
    @StateObject private var modifiers = KeyModifiers()
    @StateObject private var pcKeyboard = PcKeyboardController()
    @State private var keyBarOpen = false
    @State private var keyBarSystemKeyboard = false
    @State private var keyBarAutoOpened = false
    private var controlCenterOpen: Bool { model.controlPage != nil }
    @State private var lockMouseAfterDismiss = false
    @State private var rotateAfterDismiss = false
    @State private var createDisplayAfterDismiss = false
    @State private var toolbarDimmed = false
    @State private var dimWork: DispatchWorkItem?
    @State private var lastToolbarWake: TimeInterval = 0
    @State private var keyboardFrame: CGRect?
    @State private var topControlsBottom: CGFloat = 0
    @State private var hooksOwner = UUID()

    // ScrollWheel & PanWheel center-hub drag-to-reposition state (persisted per orientation).
    @State private var scrollWheelOffset: CGSize = .zero
    @State private var scrollWheelDragging = false
    @State private var scrollWheelDragStartFinger: CGPoint = .zero
    @State private var scrollWheelDragStartOffset: CGSize = .zero
    @State private var panWheelOffset: CGSize = .zero
    @State private var panWheelDragging = false
    @State private var panWheelDragStartFinger: CGPoint = .zero
    @State private var panWheelDragStartOffset: CGSize = .zero

    // Inline password unlock overlay state (FS-08).
    @State private var unlockDialogOpen = false
    @State private var unlockPassword = ""
    @State private var unlockSavePassword = false
    @State private var unlockShowPassword = false
    @State private var unlockBusy = false
    @State private var unlockBusyResetWork: DispatchWorkItem?
    @FocusState private var unlockFieldFocused: Bool

    @AppStorage(GlassTranslucency.storageKey) private var glassTranslucency = GlassTranslucency.defaultValue
    @AppStorage(GlassBlur.storageKey) private var glassBlur = GlassBlur.defaultValue
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// Android parity: show inline password unlock overlay when locked before first frame or when explicitly opened.
    private var lockOverlayVisible: Bool {
        model.remoteLocked
            && model.remoteCanUnlock
            && ((model.hintCode == AppModel.lockedHintCode && !model.hasFirstFrame) || unlockDialogOpen)
    }

    private var unlockOverlayShown: Bool {
        lockOverlayVisible && !model.hasNoDisplay && !controlCenterOpen
    }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            GeometryReader { geo in
                RemoteScreen(
                    model: model,
                    controller: screen,
                    modifiers: modifiers,
                    active: model.layer == .fullscreen && !lockOverlayVisible,
                    topCoveredInset: keyBarOpen && isStreaming ? max(0, topControlsBottom - geo.frame(in: .global).minY) : 0,
                    keyboardFrame: keyBarOpen && isStreaming ? keyboardFrame : nil,
                    onToggleKeyboard: { handleThreeFingerKeyboard() },
                    onReleaseModifiers: { modifiers.releaseArmed() },
                    onScreenInteraction: { dimToolbar() },
                    latchedModifier: { scan in modifiers.state(scan) != .off }
                )
            }
            .ignoresSafeArea()

            // The animation is scoped to the overlay, so the wheels and toolbar are not faded.
            ZStack {
                if model.hasNoDisplay {
                    Rectangle().fill(.black.opacity(0.8)).ignoresSafeArea()
                    NoDisplayHintContent(model: model)
                        .padding(.horizontal, Theme.Spacing.xl)
                } else if !isStreaming && !lockOverlayVisible {
                    ConnectingOverlay(model: model, onOpenUnlockDialog: {
                        unlockDialogOpen = true
                    })
                }
            }
            .animation(Theme.Motion.fade, value: isStreaming)

            // Repositionable 4-edge floating capsule & edge auto-hide grabber (hides when KeyBar is open).
            if !screen.capturingMouse && !(keyBarOpen && isStreaming) {
                FloatingCapsuleOverlay(
                    model: model,
                    screen: screen,
                    keyBarOpen: false,
                    controlCenterOpen: controlCenterOpen,
                    dimmed: toolbarDimmed && isStreaming,
                    isStreaming: isStreaming,
                    onTouch: { wakeToolbar() },
                    onUndim: { wakeToolbar() },
                    onKeyboard: { toggleKeyBar() },
                    onRotate: { rotateScreen() },
                    onToggleControlCenter: { toggleControlCenter() }
                )
            }

            VStack(alignment: .leading, spacing: Theme.Spacing.s) {
                if keyBarOpen && isStreaming {
                    KeyBar(
                        model: model,
                        modifiers: modifiers,
                        pcKeyboard: pcKeyboard,
                        draft: model.draftBinding(for: model.activeDevice?.id ?? ""),
                        focused: $keyBarSystemKeyboard,
                        onClose: { dismissKeyBar() },
                        onReleaseFocus: { screen.focusScreen() },
                        beforeRemoteInput: { screen.flushPendingTap() }
                    )
                    .background {
                        GeometryReader { proxy in
                            Color.clear.preference(key: TopControlsBottomKey.self, value: proxy.frame(in: .global).maxY)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .transition(keyBarTransition)
                }

                // Stats chip stacks under the key bar when open, or top-leading otherwise.
                if model.showStatsHud && model.phase == .connected {
                    StatsHud(telemetry: model.telemetry, isEnglish: model.isEnglish)
                        .allowsHitTesting(false)
                }

                if !screen.capturingMouse && !lockOverlayVisible {
                    hintBannerPill(interactive: true)
                }

                if let req = model.incomingRememberRequest {
                    RememberRequestBanner(
                        device: req,
                        isChinese: !model.isEnglish,
                        onAgree: { model.agreeRemember(req) },
                        onRefuse: { model.refuseRemember(req) }
                    )
                    .frame(maxWidth: .infinity)
                    .transition(
                        reduceMotion
                            ? .opacity
                            : .asymmetric(
                                insertion: .move(edge: .top).combined(with: .opacity).animation(Theme.Motion.bannerIn),
                                removal: .move(edge: .top).combined(with: .opacity).animation(Theme.Motion.bannerOut)
                            )
                    )
                }
            }
            .opacity(screen.capturingMouse ? 0 : 1)
            .accessibilityHidden(screen.capturingMouse)
            .padding(.top, Theme.Spacing.s)
            .padding(.horizontal, Theme.Spacing.m)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.bannerIn, value: model.incomingRememberRequest?.id)
            .animation(Theme.Motion.hintBannerIn, value: model.hintCode)
            .onPreferenceChange(TopControlsBottomKey.self) { topControlsBottom = $0 }

            if screen.capturingMouse {
                hintBannerPill(interactive: false)
                    .padding(.top, 60)
                    .padding(.horizontal, Theme.Spacing.m)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .animation(Theme.Motion.hintBannerIn, value: model.hintCode)
            }

            if isStreaming && !screen.capturingMouse && !controlCenterOpen && !lockOverlayVisible {
                wheels
            }

            ZStack {
                if unlockOverlayShown {
                    Color.black.opacity(0.56)
                        .ignoresSafeArea()
                        .contentShape(Rectangle())
                        .onTapGesture {
                            unlockFieldFocused = false
                            if unlockDialogOpen { unlockDialogOpen = false }
                        }
                        .transition(controlCenterScrimTransition)

                    inlineUnlockCard
                        .transition(controlCenterPanelTransition)
                }
            }
            .animation(
                reduceMotion
                    ? Theme.Motion.fade
                    : (lockOverlayVisible ? Theme.Motion.controlCenterPanelIn : Theme.Motion.controlCenterPanelOut),
                value: lockOverlayVisible
            )
            .zIndex(15)

            if controlCenterOpen && !screen.capturingMouse {
                Theme.ControlCenter.scrim
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { closeControlCenter() }
                    .transition(controlCenterScrimTransition)
                    .zIndex(19)

                SessionControlCenter(
                    model: model,
                    screen: screen,
                    gamepads: gamepads,
                    isStreaming: isStreaming,
                    showScrim: false,
                    onClose: { closeControlCenter() },
                    onRotate: {
                        rotateAfterDismiss = true
                        closeControlCenter()
                    },
                    onCreateDisplay: {
                        createDisplayAfterDismiss = true
                        closeControlCenter()
                    },
                    onLockMouse: {
                        lockMouseAfterDismiss = true
                        closeControlCenter()
                    }
                )
                .transition(controlCenterPanelTransition)
                .zIndex(20)
            }

            SessionToast(
                message: model.toast,
                clearsWheel: isStreaming && (model.feedbackPrefs.showScrollWheel || (screen.zoomed && model.touchMode == .trackpad && model.feedbackPrefs.showPanWheel)),
                bottomObstruction: keyboardObstruction
            )
            .zIndex(30)
        }
        .ignoresSafeArea(.keyboard)
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
        .onAppear {
            modifiers.model = model
            pcKeyboard.model = model
            pcKeyboard.modifiers = modifiers
            gamepads.attach(model, owner: hooksOwner)
            model.installInputHooks(
                owner: hooksOwner,
                releasedAll: { [weak m = modifiers, weak kb = pcKeyboard, weak pads = gamepads] in
                    m?.forget()
                    kb?.forget()
                    pads?.suspendInput()
                },
                pictureChange: { [weak s = screen] in
                    s?.cancelInput()
                },
                gamepadRumble: { [weak pads = gamepads] token, slot, large, small in
                    pads?.rumble(token, slot: slot, large: large, small: small)
                },
                autoImeDirective: { directive in handleAutoImeDirective(directive) },
                confirmedTap: { [weak s = screen] nx, ny in
                    s?.handleConfirmedTap(nx: nx, ny: ny)
                },
                toggleKeyboard: { handleThreeFingerKeyboard() },
                imeChordText: { [weak m = modifiers] _, text in
                    m?.fireModifierChordText(text)
                }
            )
            model.setUnlockOverlayPresented(unlockOverlayShown)
            model.syncAutoIme(barOpen: keyBarOpen)
            modifiers.beforeChange = { [weak s = screen] in s?.flushPendingTap() }
            pcKeyboard.beforeRemoteInput = { [weak s = screen] in s?.flushPendingTap() }
            wakeToolbar()
        }
        .onDisappear {
            model.setUnlockOverlayPresented(false)
            dimWork?.cancel()
            dimWork = nil
            pcKeyboard.releaseAll()
            unlockBusyResetWork?.cancel()
            unlockBusyResetWork = nil
            modifiers.releaseAll()
            gamepads.detach(owner: hooksOwner)
            model.removeInputHooks(owner: hooksOwner)
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) { note in
            guard keyBarOpen, isKeyboardNotificationForScreen(note) else { return }
            keyboardFrame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { note in
            if isKeyboardNotificationForScreen(note) { keyboardFrame = nil }
        }
        .onChange(of: model.gamepadSessionToken) { _ in gamepads.refresh() }
        .onChange(of: model.gamepadRumbleEnabled) { if !$0 { gamepads.stopRumble() } }
        .onChange(of: keyBarOpen) { open in
            wakeToolbar()
            model.syncAutoIme(barOpen: open)
        }
        .onChange(of: controlCenterOpen) { _ in wakeToolbar() }
        .onChange(of: isStreaming) { streaming in
            if streaming {
                model.syncAutoIme(barOpen: keyBarOpen)
            } else if keyBarOpen {
                closeKeyBar(restoreFocus: false)
            }
        }
        .onChange(of: model.feedbackPrefs.tapTextAutoIme) { enabled in
            if !enabled { keyBarAutoOpened = false }
            model.syncAutoIme(barOpen: keyBarOpen)
        }
        .onChange(of: unlockOverlayShown) { shown in
            model.setUnlockOverlayPresented(shown)
            if shown && keyBarOpen {
                closeKeyBar(restoreFocus: false)
            }
        }
        .onChange(of: model.remoteLocked) { locked in
            if !locked {
                unlockDialogOpen = false
                unlockPassword = ""
                unlockBusy = false
                unlockBusyResetWork?.cancel()
                unlockBusyResetWork = nil
            }
        }
        .onChange(of: model.activeDevice?.id) { _ in
            unlockDialogOpen = false
            unlockPassword = ""
            unlockBusy = false
            unlockBusyResetWork?.cancel()
            unlockBusyResetWork = nil
        }
    }

    // MARK: - Inline Password Unlock Overlay (FS-08)

    private var inlineUnlockCard: some View {
        let canSubmit = !unlockBusy && !unlockPassword.isEmpty
        return VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 10) {
                    Image(systemName: "lock.fill")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Theme.ControlCenter.warn)
                    Text(model.tr("解锁电脑", "Unlock Computer"))
                        .font(.headline.weight(.semibold))
                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                    Spacer(minLength: 0)
                    Button {
                        unlockFieldFocused = false
                        if unlockDialogOpen {
                            unlockDialogOpen = false
                        } else {
                            model.returnToHub()
                        }
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(Theme.ControlCenter.textSecondary)
                            .frame(width: 28, height: 28)
                            .background(Color.white.opacity(0.10), in: Circle())
                    }
                    .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.92))
                    .accessibilityLabel(model.tr("关闭", "Close"))
                }

                if let device = model.activeDevice, !device.displayName.isEmpty {
                    Label(device.displayName, systemImage: device.symbolName)
                        .font(.subheadline)
                        .foregroundStyle(Theme.ControlCenter.textSecondary)
                        .lineLimit(1)
                }

                HStack(spacing: 8) {
                    Group {
                        if unlockShowPassword {
                            TextField(
                                model.tr("输入解锁密码", "Enter password"),
                                text: $unlockPassword
                            )
                        } else {
                            SecureField(
                                model.tr("输入解锁密码", "Enter password"),
                                text: $unlockPassword
                            )
                        }
                    }
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled(true)
                    .submitLabel(.done)
                    .focused($unlockFieldFocused)
                    .disabled(unlockBusy)
                    .foregroundStyle(Theme.ControlCenter.textPrimary)
                    .font(.system(size: 15))
                    .onSubmit {
                        if canSubmit { submitInlineUnlock() }
                    }

                    Button {
                        unlockShowPassword.toggle()
                    } label: {
                        Image(systemName: unlockShowPassword ? "eye.slash" : "eye")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(Theme.ControlCenter.textSecondary)
                            .frame(width: 32, height: 32)
                            .contentShape(Circle())
                    }
                    .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.92))
                    .accessibilityLabel(unlockShowPassword ? model.tr("隐藏密码", "Hide password") : model.tr("显示密码", "Show password"))
                }
                .padding(.leading, 14)
                .padding(.trailing, 6)
                .padding(.vertical, 8)
                .background(Color.white.opacity(0.09), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(
                            unlockFieldFocused ? Theme.AirGlass.capsuleActiveInk.opacity(0.6) : Color.white.opacity(0.16),
                            lineWidth: unlockFieldFocused ? 1.0 : 0.75
                        )
                }

                Toggle(isOn: $unlockSavePassword) {
                    Text(model.tr("记住密码", "Remember password"))
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(Theme.ControlCenter.textPrimary)
                }
                .disabled(unlockBusy)
                .tint(Theme.AirGlass.capsuleActiveInk)

                VStack(spacing: 10) {
                    if model.hasActiveUnlockCredential {
                        Button {
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            model.triggerManualUnlock()
                        } label: {
                            HStack(spacing: 8) {
                                if unlockBusy {
                                    ProgressView()
                                        .controlSize(.small)
                                        .tint(Theme.ControlCenter.inkDark)
                                }
                                Text(model.tr("一键解锁（已存密码）", "One-click unlock (saved)"))
                                    .font(.subheadline.weight(.semibold))
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(Theme.ControlCenter.activeFill, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                            .foregroundStyle(Theme.ControlCenter.inkDark)
                        }
                        .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.96))
                        .disabled(unlockBusy)

                        Button(action: submitInlineUnlock) {
                            Text(model.tr("用输入的密码解锁", "Unlock with entered password"))
                                .font(.subheadline.weight(.semibold))
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 11)
                                .background(Color.white.opacity(canSubmit ? 0.14 : 0.06), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                                .foregroundStyle(canSubmit ? Theme.ControlCenter.textPrimary : Theme.ControlCenter.textOff)
                        }
                        .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.96))
                        .disabled(!canSubmit)
                    } else {
                        Button(action: submitInlineUnlock) {
                            HStack(spacing: 8) {
                                if unlockBusy {
                                    ProgressView()
                                        .controlSize(.small)
                                        .tint(Theme.ControlCenter.inkDark)
                                }
                                Text(model.tr("解锁", "Unlock"))
                                    .font(.subheadline.weight(.semibold))
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(
                                canSubmit ? Theme.ControlCenter.activeFill : Color.white.opacity(0.14),
                                in: RoundedRectangle(cornerRadius: 13, style: .continuous)
                            )
                            .foregroundStyle(canSubmit ? Theme.ControlCenter.inkDark : Theme.ControlCenter.textOff)
                        }
                        .buttonStyle(LiquidPressButtonStyle(pressedScale: 0.96))
                        .disabled(!canSubmit)
                    }
                }
            }
            .padding(20)
            .frame(maxWidth: 380)
            .background {
                let shape = RoundedRectangle(cornerRadius: Theme.Radius.panel, style: .continuous)
                ZStack {
                    ContinuousGlassBlur(blur: glassBlur).clipShape(shape)
                    shape.fill(Theme.AirGlass.capsuleFill(translucency: glassTranslucency))
                }
            }
            .overlay {
                RoundedRectangle(cornerRadius: Theme.Radius.panel, style: .continuous)
                    .strokeBorder(Theme.AirGlass.capsuleAwakeRim, lineWidth: 1.0)
                    .allowsHitTesting(false)
            }
            .shadow(color: Color.black.opacity(0.45), radius: 22, y: 10)
            .padding(.horizontal, 20)
            .padding(.bottom, keyboardObstruction)
    }

    private func submitInlineUnlock() {
        let secret = unlockPassword
        guard !secret.isEmpty, !unlockBusy else { return }
        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
        unlockFieldFocused = false
        unlockPassword = ""
        unlockBusy = true
        if unlockSavePassword, let hostId = model.activeDevice?.id, !hostId.isEmpty {
            model.saveUnlockCredential(hostId: hostId, secret: secret, isPin: false, auto: false)
        }
        let bridge = model.bridge
        DispatchQueue.global(qos: .userInitiated).async {
            bridge.sendUnlock(secret: secret, isPin: false, auto: false)
        }
        unlockBusyResetWork?.cancel()
        let reset = DispatchWorkItem {
            unlockBusy = false
            unlockBusyResetWork = nil
        }
        unlockBusyResetWork = reset
        DispatchQueue.main.asyncAfter(deadline: .now() + 3.0, execute: reset)
    }

    // MARK: - Hint Banner Pill

    @ViewBuilder
    private func hintBannerPill(interactive: Bool) -> some View {
        if isStreaming && model.hintCode == AppModel.lockedHintCode {
            let showUnlock = interactive && model.remoteLocked && model.remoteCanUnlock
            HStack {
                Spacer(minLength: 0)
                HStack(spacing: 8) {
                    Image(systemName: "lock.fill")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.orange)
                    Text(model.tr("已锁屏或正在屏保", "Locked or screensaver"))
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    if showUnlock {
                        if model.hasActiveUnlockCredential {
                            Button(action: model.triggerManualUnlock) {
                                Text(model.tr("解锁电脑", "Unlock"))
                                    .font(.caption.weight(.semibold))
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.mini)
                            .tint(.orange)
                            .buttonBorderShape(.capsule)
                        } else {
                            Button {
                                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                                unlockDialogOpen = true
                            } label: {
                                Text(model.tr("输入密码", "Password"))
                                    .font(.caption.weight(.semibold))
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.mini)
                            .tint(.orange)
                            .buttonBorderShape(.capsule)
                        }
                    }
                }
                .padding(.leading, 12)
                .padding(.trailing, showUnlock ? 6 : 12)
                .padding(.vertical, showUnlock ? 5 : 7)
                .floatingGlass(in: Capsule(), interactive: showUnlock)
                .allowsHitTesting(showUnlock)
                Spacer(minLength: 0)
            }
            .transition(hintBannerTransition)
        } else if isStreaming && model.hintCode == AppModel.elevatedHintCode && !model.hintMessage.isEmpty {
            Text(model.hintMessage)
                .font(.caption.weight(.medium))
                .foregroundStyle(.primary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 14)
                .padding(.vertical, 7)
                .floatingGlass(in: Capsule())
                .frame(maxWidth: .infinity)
                .allowsHitTesting(false)
                .transition(hintBannerTransition)
        }
    }

    private var hintBannerTransition: AnyTransition {
        .asymmetric(
            insertion: .opacity.animation(Theme.Motion.hintBannerIn),
            removal: .opacity.animation(Theme.Motion.hintBannerOut)
        )
    }

    /// Bottom left: pan wheel in Trackpad mode only while zoomed (FS-10).
    /// Bottom right: scroll wheel with center-hub drag-to-reposition (FS-09).
    private var wheels: some View {
        GeometryReader { geo in
            let screenW = max(geo.size.width, 1)
            let screenH = max(geo.size.height, 1)
            let isLandscape = screenW > screenH
            let wheelSize = Theme.Size.wheel
            let sidePad = Theme.Spacing.xl
            let bottomPad = Theme.Spacing.xl + keyboardObstruction
            let baseX = max(4, screenW - wheelSize - sidePad)
            let baseY = max(6, screenH - wheelSize - bottomPad)
            let minOffX = min(0, 4 - baseX)
            let maxOffX = max(0, screenW - wheelSize - 4 - baseX)
            let minOffY = min(0, 6 - baseY)
            let maxOffY = max(0, screenH - wheelSize - 6 - baseY)
            let panBaseX = max(4, sidePad)
            let panMinOffX = min(0, 4 - panBaseX)
            let panMaxOffX = max(0, screenW - wheelSize - 4 - panBaseX)

            HStack(alignment: .bottom) {
                if screen.zoomed && model.touchMode == .trackpad && model.feedbackPrefs.showPanWheel {
                    PanWheel(
                        hapticLevel: model.feedbackPrefs.keyboardWheelHaptic,
                        isDragging: panWheelDragging,
                        onPan: { nx, ny, dt in
                            guard isStreaming else { return }
                            dimToolbar()
                            screen.panStep(nx: nx, ny: ny, dt: dt)
                        },
                        onEnd: { screen.panEnded() },
                        onCenterDragStart: { fingerGlobal in
                            panWheelDragStartFinger = fingerGlobal
                            panWheelDragStartOffset = panWheelOffset
                            panWheelDragging = true
                        },
                        onCenterDrag: { fingerGlobal in
                            let rawX = panWheelDragStartOffset.width + (fingerGlobal.x - panWheelDragStartFinger.x)
                            let rawY = panWheelDragStartOffset.height + (fingerGlobal.y - panWheelDragStartFinger.y)
                            panWheelOffset = CGSize(
                                width: min(max(rawX, panMinOffX), panMaxOffX),
                                height: min(max(rawY, minOffY), maxOffY)
                            )
                        },
                        onCenterDragEnd: {
                            panWheelDragging = false
                            saveWheelOffset("pan", landscape: isLandscape, offset: panWheelOffset, screenW: screenW, screenH: screenH)
                        }
                    )
                    .frame(width: wheelSize, height: wheelSize)
                    .offset(panWheelOffset)
                    .transition(panWheelTransition)
                }
                Spacer(minLength: 0)
                if model.feedbackPrefs.showScrollWheel {
                    ScrollWheel(
                        hapticLevel: model.feedbackPrefs.keyboardWheelHaptic,
                        isDragging: scrollWheelDragging,
                        onStart: {
                            guard isStreaming else { return }
                            dimToolbar()
                            screen.prepareWheel()
                        },
                        onStep: { delta, horizontal in
                            guard isStreaming else { return }
                            dimToolbar()
                            model.bridge.wheel(delta, horizontal: horizontal)
                        },
                        onCenterDragStart: { fingerGlobal in
                            scrollWheelDragStartFinger = fingerGlobal
                            scrollWheelDragStartOffset = scrollWheelOffset
                            scrollWheelDragging = true
                        },
                        onCenterDrag: { fingerGlobal in
                            let rawX = scrollWheelDragStartOffset.width + (fingerGlobal.x - scrollWheelDragStartFinger.x)
                            let rawY = scrollWheelDragStartOffset.height + (fingerGlobal.y - scrollWheelDragStartFinger.y)
                            scrollWheelOffset = CGSize(
                                width: min(max(rawX, minOffX), maxOffX),
                                height: min(max(rawY, minOffY), maxOffY)
                            )
                        },
                        onCenterDragEnd: {
                            scrollWheelDragging = false
                            saveWheelOffset("scroll", landscape: isLandscape, offset: scrollWheelOffset, screenW: screenW, screenH: screenH)
                        }
                    )
                    .frame(width: wheelSize, height: wheelSize)
                    .offset(scrollWheelOffset)
                    .transition(scrollWheelTransition)
                }
            }
            .padding(.horizontal, sidePad)
            .padding(.bottom, bottomPad)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.wheelEnter, value: screen.zoomed)
            .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.wheelEnter, value: model.touchMode)
            .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.wheelEnter, value: model.feedbackPrefs.showPanWheel)
            .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.wheelEnter, value: model.feedbackPrefs.showScrollWheel)
            .onChange(of: geo.size) { _ in
                syncWheelOffsets(
                    landscape: isLandscape, screenW: screenW, screenH: screenH,
                    scrollMinX: minOffX, scrollMaxX: maxOffX,
                    panMinX: panMinOffX, panMaxX: panMaxOffX,
                    minY: minOffY, maxY: maxOffY
                )
            }
            .onAppear {
                syncWheelOffsets(
                    landscape: isLandscape, screenW: screenW, screenH: screenH,
                    scrollMinX: minOffX, scrollMaxX: maxOffX,
                    panMinX: panMinOffX, panMaxX: panMaxOffX,
                    minY: minOffY, maxY: maxOffY
                )
            }
        }
    }

    private func wheelDefaultsKey(_ prefix: String, landscape: Bool, axis: String) -> String {
        "rc_wheel_\(prefix)_\(landscape ? "land" : "port")_\(axis)"
    }

    private func saveWheelOffset(_ prefix: String, landscape: Bool, offset: CGSize, screenW: CGFloat, screenH: CGFloat) {
        let defaults = UserDefaults.standard
        defaults.set(Double(offset.width / max(screenW, 1)), forKey: wheelDefaultsKey(prefix, landscape: landscape, axis: "x"))
        defaults.set(Double(offset.height / max(screenH, 1)), forKey: wheelDefaultsKey(prefix, landscape: landscape, axis: "y"))
    }

    private func syncWheelOffsets(
        landscape: Bool, screenW: CGFloat, screenH: CGFloat,
        scrollMinX: CGFloat, scrollMaxX: CGFloat,
        panMinX: CGFloat, panMaxX: CGFloat,
        minY: CGFloat, maxY: CGFloat
    ) {
        let defaults = UserDefaults.standard
        if !scrollWheelDragging {
            let nx = CGFloat(defaults.double(forKey: wheelDefaultsKey("scroll", landscape: landscape, axis: "x")))
            let ny = CGFloat(defaults.double(forKey: wheelDefaultsKey("scroll", landscape: landscape, axis: "y")))
            scrollWheelOffset = CGSize(
                width: min(max(nx * screenW, scrollMinX), scrollMaxX),
                height: min(max(ny * screenH, minY), maxY)
            )
        }
        if !panWheelDragging {
            let nx = CGFloat(defaults.double(forKey: wheelDefaultsKey("pan", landscape: landscape, axis: "x")))
            let ny = CGFloat(defaults.double(forKey: wheelDefaultsKey("pan", landscape: landscape, axis: "y")))
            panWheelOffset = CGSize(
                width: min(max(nx * screenW, panMinX), panMaxX),
                height: min(max(ny * screenH, minY), maxY)
            )
        }
    }

    /// True once the session is connected and the first video frame has arrived.
    private var isStreaming: Bool {
        model.hasLivePicture
    }

    private var controlCenterScrimTransition: AnyTransition {
        .asymmetric(
            insertion: .opacity.animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.controlCenterScrimIn),
            removal: .opacity.animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.controlCenterScrimOut)
        )
    }

    private var controlCenterPanelTransition: AnyTransition {
        if reduceMotion { return .opacity }
        return .asymmetric(
            insertion: .scale(scale: 0.94, anchor: .center)
                .combined(with: .opacity)
                .animation(Theme.Motion.controlCenterPanelIn),
            removal: .scale(scale: 0.95, anchor: .center)
                .combined(with: .opacity)
                .animation(Theme.Motion.controlCenterPanelOut)
        )
    }

    private var panWheelTransition: AnyTransition {
        if reduceMotion { return .opacity }
        return .asymmetric(
            insertion: .scale(scale: 0.82).combined(with: .opacity).animation(Theme.Motion.wheelEnter),
            removal: .scale(scale: 0.84).combined(with: .opacity).animation(Theme.Motion.wheelExit)
        )
    }

    private var scrollWheelTransition: AnyTransition {
        if reduceMotion { return .opacity }
        return .asymmetric(
            insertion: .scale(scale: 0.84).combined(with: .opacity).animation(Theme.Motion.wheelEnter),
            removal: .scale(scale: 0.86).combined(with: .opacity).animation(Theme.Motion.wheelExit)
        )
    }

    /// Android `MorphKeyboardBar` parity: `0.92` scale + fade (`180ms` in, `140ms` out, FastOutSlowIn).
    private var keyBarTransition: AnyTransition {
        if reduceMotion { return .opacity }
        return .asymmetric(
            insertion: .scale(scale: 0.92, anchor: .top).combined(with: .opacity).animation(Theme.Motion.keyBarEnter),
            removal: .scale(scale: 0.92, anchor: .top).combined(with: .opacity).animation(Theme.Motion.keyBarExit)
        )
    }

    private var keyBarEnterAnimation: Animation {
        reduceMotion ? Theme.Motion.fade : Theme.Motion.keyBarEnter
    }

    private var keyBarExitAnimation: Animation {
        reduceMotion ? Theme.Motion.fade : Theme.Motion.keyBarExit
    }

    private func toggleKeyBar() {
        guard isStreaming else { return }
        if keyBarOpen {
            dismissKeyBar()
        } else {
            keyBarAutoOpened = false
            withAnimation(keyBarEnterAnimation) {
                keyBarOpen = true
            }
            model.setDirectIme(true)
            keyBarSystemKeyboard = model.directIme
        }
    }

    private func handleThreeFingerKeyboard() {
        guard isStreaming else { return }
        if keyBarOpen {
            dismissKeyBar()
        } else {
            keyBarAutoOpened = false
            withAnimation(keyBarEnterAnimation) {
                keyBarOpen = true
            }
            if model.feedbackPrefs.threeFingerAutoIme {
                model.setDirectIme(true)
                keyBarSystemKeyboard = model.directIme
            }
        }
    }

    private func handleAutoImeDirective(_ directive: AutoImeDirective) {
        guard isStreaming, !screen.capturingMouse else { return }
        switch directive {
        case let .open(_, _, _, openedBar):
            if !keyBarOpen {
                keyBarAutoOpened = openedBar
                withAnimation(keyBarEnterAnimation) {
                    keyBarOpen = true
                }
            }
            model.setDirectIme(true)
            keyBarSystemKeyboard = model.directIme
        case let .close(closeBar):
            model.retireDirectIme()
            keyBarSystemKeyboard = false
            if closeBar && keyBarOpen {
                closeKeyBar()
            } else {
                keyBarAutoOpened = false
            }
        }
    }

    private func dismissKeyBar(restoreFocus: Bool = true) {
        model.dismissAutoIme()
        closeKeyBar(restoreFocus: restoreFocus)
    }

    private func closeKeyBar(restoreFocus: Bool = true) {
        model.retireDirectIme()
        keyBarSystemKeyboard = false
        keyBarAutoOpened = false
        withAnimation(keyBarExitAnimation) {
            keyBarOpen = false
        }
        keyboardFrame = nil
        pcKeyboard.releaseAll()
        modifiers.releaseAll()
        if restoreFocus { screen.focusScreen() }
    }

    private func toggleControlCenter() {
        if controlCenterOpen {
            closeControlCenter()
        } else {
            if keyBarOpen { dismissKeyBar(restoreFocus: false) }
            withAnimation(reduceMotion ? Theme.Motion.fade : Theme.Motion.controlCenterPanelIn) {
                model.setSessionSheetPresented(true)
            }
        }
    }

    private func closeControlCenter() {
        guard controlCenterOpen else { return }
        withAnimation(reduceMotion ? Theme.Motion.fade : Theme.Motion.controlCenterPanelOut) {
            model.setSessionSheetPresented(false)
        }
        let rotate = rotateAfterDismiss
        let create = createDisplayAfterDismiss
        let lockMouse = lockMouseAfterDismiss
        rotateAfterDismiss = false
        createDisplayAfterDismiss = false
        lockMouseAfterDismiss = false
        guard model.layer == .fullscreen else { return }
        if create && !model.createVirtualDisplayOpen { model.openCreateVirtualDisplay() }
        if lockMouse {
            wakeToolbar()
            DispatchQueue.main.async { screen.startMouseLock() }
        }
        if rotate {
            rotateScreen()
        }
    }

    private func rotateScreen() {
        wakeToolbar()
        let scene = UIApplication.shared.connectedScenes.first { $0.activationState == .foregroundActive } as? UIWindowScene
        model.toggleOrientation(in: scene)
    }

    private func wakeToolbar() {
        if toolbarDimmed { toolbarDimmed = false }
        if keyBarOpen || controlCenterOpen {
            dimWork?.cancel()
            dimWork = nil
            return
        }
        let now = ProcessInfo.processInfo.systemUptime
        // Pointer movement and wheel repeats can arrive every frame.
        if dimWork != nil && now - lastToolbarWake < 0.1 { return }
        lastToolbarWake = now
        dimWork?.cancel()
        let work = DispatchWorkItem {
            toolbarDimmed = true
            dimWork = nil
        }
        dimWork = work
        // Match Android's 3.5s idle-dim timeout (FullscreenScreen.kt delay(3_500L)).
        DispatchQueue.main.asyncAfter(deadline: .now() + 3.5, execute: work)
    }

    /// Working on the picture tucks the toolbar away at once, as on Android; only the toolbar
    /// itself, the key bar and the options wake it.
    private func dimToolbar() {
        guard !keyBarOpen && !controlCenterOpen else { return }
        dimWork?.cancel()
        dimWork = nil
        if !toolbarDimmed { toolbarDimmed = true }
    }

    /// Height of the software keyboard over the bottom of the screen (0 when floating or hidden).
    private var keyboardObstruction: CGFloat {
        guard let kb = keyboardFrame, let view = screen.view, let window = view.window else { return 0 }
        let frame = window.screen.coordinateSpace.convert(kb, to: view)
        return max(0, RcBridge.shared.bottomOcclusion(keyboard: frame, bounds: view.bounds) - view.safeAreaInsets.bottom)
    }

    private func isKeyboardNotificationForScreen(_ note: Notification) -> Bool {
        // From iOS 16.1 onwards the notification object identifies the keyboard's screen.
        guard let kbScreen = note.object as? UIScreen else { return true }
        return kbScreen === screen.view?.window?.screen
    }
}
