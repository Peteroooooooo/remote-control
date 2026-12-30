import RcCore
import SwiftUI
import UIKit

/// One stable input row above the optional full PC keyboard.
struct KeyBar: View {
    @ObservedObject var model: AppModel
    @ObservedObject var modifiers: KeyModifiers
    @ObservedObject var pcKeyboard: PcKeyboardController
    @Binding var draft: String
    @Binding var focused: Bool
    let onClose: () -> Void
    /// The draft field gave up the keyboard: the remote screen must take the hardware
    /// keyboard back, or its keys go nowhere.
    var onReleaseFocus: () -> Void = {}
    /// Sends a held-back trackpad tap before the next remote key or text event.
    var beforeRemoteInput: () -> Void = {}

    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass

    @AppStorage(GlassBlur.storageKey) private var glassBlur = GlassBlur.defaultValue
    @AppStorage(GlassTranslucency.storageKey) private var glassTranslucency = GlassTranslucency.defaultValue
    @AppStorage("rc_keybar_floating") private var floatingMode = false
    @AppStorage("rc_keybar_pos_port_x") private var portOffsetX: Double = 0
    @AppStorage("rc_keybar_pos_port_y") private var portOffsetY: Double = 0
    @AppStorage("rc_keybar_pos_land_x") private var landOffsetX: Double = 0
    @AppStorage("rc_keybar_pos_land_y") private var landOffsetY: Double = 0
    @AppStorage("rc_keybar_wide_width_pct") private var landscapeWidthPct: Int = KeyBar.defaultWidthPct

    @State private var pcKeyboardOpen = false
    @State private var isComposing = false
    @State private var draftHandle = DraftFieldHandle()
    @State private var showDraftSendError = false
    @State private var draftSendErrorMessage: LocalizedStringKey = ""
    @State private var isDraggingBar = false
    @State private var dragDelta: CGSize = .zero

    static let minWidthPct = 50
    static let maxWidthPct = 100
    static let defaultWidthPct = 80

    struct Key: Identifiable {
        let id: String
        let label: String
        let scan: Int
        var chord: Int? = nil
        /// Shortcut modifiers pressed in order; used instead of `chord`.
        var mods: [Int] = []
        var mod = false
        /// Repeats while held (arrows, Backspace, Delete, Space).
        var repeats = false
        /// Subtle danger styling for destructive shortcuts (Alt+F4, Ctrl+Alt+Del, ⌘Q, ⌥⌘Esc).
        var danger = false
        /// SF Symbol drawn instead of `label` where the symbol is clearer.
        var symbol: String? = nil
        /// What VoiceOver reads when `label` alone is unclear (symbols, abbreviations).
        var spoken: String? = nil
    }

    // Complete Windows shortcut clusters matching Android `ALL_MORPH_KEYS` (`MorphKeyBar.kt`).
    // Each cluster is its own literal so the Swift type checker never sees one long expression.
    private static let defaultKeys: [Key] = [
        Key(id: "copy", label: "复制", scan: 0x2E, chord: Scan.ctrl),
        Key(id: "paste", label: "粘贴", scan: 0x2F, chord: Scan.ctrl),
        Key(id: "enter", label: "Enter", scan: Scan.enter, symbol: "return", spoken: "回车"),
        Key(id: "bksp", label: "⌫", scan: Scan.backspace, repeats: true, symbol: "delete.left", spoken: "退格"),
        Key(id: "all", label: "全选", scan: 0x1E, chord: Scan.ctrl),
        Key(id: "del", label: "DEL", scan: Scan.delete, repeats: true, spoken: "Delete 删除"),
        Key(id: "undo", label: "撤销", scan: 0x2C, chord: Scan.ctrl),
    ]
    private static let commonEditKeys: [Key] = [
        Key(id: "cut", label: "剪切", scan: 0x2D, chord: Scan.ctrl),
        Key(id: "redo", label: "重做", scan: 0x15, chord: Scan.ctrl),
        Key(id: "redo_shift", label: "Ctrl+⇧+Z", scan: 0x2C, mods: [Scan.ctrl, Scan.shift], spoken: "Ctrl Shift Z 重做"),
        Key(id: "save", label: "保存", scan: 0x1F, chord: Scan.ctrl),
        Key(id: "find", label: "查找", scan: 0x21, chord: Scan.ctrl),
        Key(id: "replace", label: "替换", scan: 0x23, chord: Scan.ctrl),
    ]
    private static let escapeKeys: [Key] = [
        Key(id: "esc", label: "Esc", scan: Scan.esc, spoken: "Esc 键"),
        Key(id: "wintab", label: "Alt+Tab", scan: Scan.tab, mods: [Scan.alt], spoken: "Alt Tab 切换窗口"),
        Key(id: "tab", label: "Tab", scan: Scan.tab, symbol: "arrow.right.to.line", spoken: "Tab 键"),
    ]
    private static let modifierKeys: [Key] = [
        Key(id: "ctrl", label: "Ctrl", scan: Scan.ctrl, mod: true, spoken: "Ctrl 键"),
        Key(id: "alt", label: "Alt", scan: Scan.alt, mod: true, spoken: "Alt 键"),
        Key(id: "shift", label: "Shift", scan: Scan.shift, mod: true, symbol: "shift", spoken: "Shift 键"),
        Key(id: "win", label: "Win", scan: Scan.win, mod: true, spoken: "Win 键"),
    ]
    private static let editKeys: [Key] = [
        Key(id: "space", label: "空格", scan: Scan.space, repeats: true, spoken: "空格"),
    ]
    private static let arrowKeys: [Key] = [
        Key(id: "left", label: "←", scan: Scan.left, repeats: true, symbol: "arrow.left", spoken: "左方向键"),
        Key(id: "up", label: "↑", scan: Scan.up, repeats: true, symbol: "arrow.up", spoken: "上方向键"),
        Key(id: "down", label: "↓", scan: Scan.down, repeats: true, symbol: "arrow.down", spoken: "下方向键"),
        Key(id: "right", label: "→", scan: Scan.right, repeats: true, symbol: "arrow.right", spoken: "右方向键"),
    ]
    private static let pageKeys: [Key] = [
        Key(id: "home", label: "Home", scan: Scan.home),
        Key(id: "end", label: "End", scan: Scan.end),
        Key(id: "pgup", label: "PgUp", scan: Scan.pgUp, spoken: "向上翻页"),
        Key(id: "pgdn", label: "PgDn", scan: Scan.pgDn, spoken: "向下翻页"),
    ]
    private static let windowsSystemKeys: [Key] = [
        Key(id: "desk", label: "Win+D", scan: 0x20, mods: [Scan.win], spoken: "显示桌面"),
        Key(id: "win_m", label: "Win+M", scan: 0x32, mods: [Scan.win], spoken: "最小化全部窗口"),
        Key(id: "explorer", label: "Win+E", scan: 0x12, mods: [Scan.win], spoken: "文件资源管理器"),
        Key(id: "win_v", label: "Win+V", scan: 0x2F, mods: [Scan.win], spoken: "剪贴板历史"),
        Key(id: "win_r", label: "Win+R", scan: 0x13, mods: [Scan.win], spoken: "运行"),
        Key(id: "win_i", label: "Win+I", scan: 0x17, mods: [Scan.win], spoken: "系统设置"),
        Key(id: "win_x", label: "Win+X", scan: 0x2D, mods: [Scan.win], spoken: "快捷菜单"),
        Key(id: "win_space", label: "Win+Space", scan: Scan.space, mods: [Scan.win], spoken: "切换输入法"),
        Key(id: "taskview", label: "Win+Tab", scan: Scan.tab, mods: [Scan.win], spoken: "任务视图"),
        Key(id: "win_left", label: "Win+←", scan: Scan.left, mods: [Scan.win], spoken: "窗口左贴靠"),
        Key(id: "win_right", label: "Win+→", scan: Scan.right, mods: [Scan.win], spoken: "窗口右贴靠"),
        Key(id: "win_up", label: "Win+↑", scan: Scan.up, mods: [Scan.win], spoken: "窗口最大化"),
        Key(id: "minwin", label: "Win+↓", scan: Scan.down, mods: [Scan.win], spoken: "窗口最小化"),
        Key(id: "shot", label: "Win+Shift+S", scan: 0x1F, mods: [Scan.win, Scan.shift], spoken: "截图"),
        Key(id: "lock", label: "Win+L", scan: 0x26, mods: [Scan.win], spoken: "锁定电脑"),
        Key(id: "prtsc", label: "PrtSc", scan: 0xE037, spoken: "截屏键"),
    ]
    private static let browserAndSystemKeys: [Key] = [
        Key(id: "ctrl_tab", label: "Ctrl+Tab", scan: Scan.tab, mods: [Scan.ctrl], spoken: "切换标签页"),
        Key(id: "newtab", label: "Ctrl+T", scan: 0x14, mods: [Scan.ctrl], spoken: "新建标签页"),
        Key(id: "clstab", label: "Ctrl+W", scan: 0x11, mods: [Scan.ctrl], spoken: "关闭标签页"),
        Key(id: "reopen_tab", label: "Ctrl+Shift+T", scan: 0x14, mods: [Scan.ctrl, Scan.shift], spoken: "重新打开标签页"),
        Key(id: "refresh", label: "F5", scan: Scan.f(5), spoken: "刷新 F5"),
        Key(id: "rename", label: "F2", scan: Scan.f(2), spoken: "重命名 F2"),
        Key(id: "f11_shortcut", label: "F11", scan: Scan.f(11), spoken: "全屏 F11"),
        Key(id: "f12_shortcut", label: "F12", scan: Scan.f(12), spoken: "开发者工具 F12"),
        Key(id: "task", label: "Ctrl+Shift+Esc", scan: Scan.esc, mods: [Scan.ctrl, Scan.shift], spoken: "任务管理器"),
        Key(id: "close", label: "Alt+F4", scan: Scan.f(4), mods: [Scan.alt], danger: true, spoken: "Alt F4 关闭窗口"),
        Key(id: "cad", label: "Ctrl+Alt+Del", scan: Scan.delete, mods: [Scan.ctrl, Scan.alt], danger: true, spoken: "Ctrl Alt Delete"),
    ]
    private static let functionKeys: [Key] = (1...12).map { n in
        Key(id: "win_f\(n)", label: "F\(n)", scan: Scan.f(n))
    }
    private static let clusters: [[Key]] = [
        defaultKeys,
        commonEditKeys,
        escapeKeys,
        modifierKeys,
        editKeys,
        arrowKeys,
        pageKeys,
        windowsSystemKeys,
        browserAndSystemKeys,
        functionKeys,
    ]

    /// A Mac host gets its own keys and shortcuts (`MacShortcuts.swift`).
    private var keyClusters: [[Key]] { model.hostMac ? Self.macClusters : Self.clusters }

    private var slim: Bool { verticalSizeClass == .compact }
    private var pillH: CGFloat { slim ? 26 : 32 }
    private var gap: CGFloat { slim ? 4 : 5 }
    private var draftTakeover: Bool { focused && !model.directIme && !pcKeyboardOpen }

    private var isLandscape: Bool {
        verticalSizeClass == .compact || horizontalSizeClass == .regular
    }

    private var clampedWidthPct: Int {
        min(max(landscapeWidthPct, Self.minWidthPct), Self.maxWidthPct)
    }

    private var persistedOffset: CGSize {
        if isLandscape {
            return CGSize(width: landOffsetX, height: landOffsetY)
        }
        return CGSize(width: portOffsetX, height: portOffsetY)
    }

    private var effectiveOffset: CGSize {
        CGSize(
            width: persistedOffset.width + dragDelta.width,
            height: persistedOffset.height + dragDelta.height
        )
    }

    private var panelMaxWidth: CGFloat {
        guard isLandscape else { return Theme.Size.panelMaxWidth }
        let screenWidth = UIScreen.main.bounds.width
        let available = max(screenWidth - Theme.Spacing.m * 2, 320)
        let scaled = available * CGFloat(clampedWidthPct) / 100.0
        if clampedWidthPct >= Self.maxWidthPct {
            return available
        }
        return max(320, min(scaled, available))
    }

    var body: some View {
        VStack(spacing: gap) {
            HStack(alignment: .bottom, spacing: gap) {
                backButton
                if !draftTakeover {
                    keyRow
                    clusterSeparator
                        .frame(height: pillH)
                }
                // Do not branch around this slot. The native editor owns marked text and focus.
                draftField
                imeButton
                if !draftTakeover { pcKeyboardButton }
                dragHandle
            }
            if pcKeyboardOpen {
                PcKeyboardView(
                    modifiers: modifiers,
                    controller: pcKeyboard,
                    isMac: model.hostMac,
                    rows: model.hostMac ? MacKeyboardLayout.rows : PcKeyboardLayout.rows,
                    hapticLevel: model.feedbackPrefs.keyboardWheelHaptic,
                    onCollapse: togglePcKeyboard
                )
                .transition(.opacity)
            }
        }
        .padding(.horizontal, slim ? 5 : 6)
        .padding(.vertical, slim ? 3 : 4)
        .frame(maxWidth: panelMaxWidth)
        .background {
            if draftTakeover || pcKeyboardOpen {
                surface(RoundedRectangle(cornerRadius: slim ? 18 : 20, style: .continuous))
            } else {
                surface(Capsule())
            }
        }
        .environment(\.colorScheme, .dark)
        .shadow(
            color: Color.black.opacity(isDraggingBar ? 0.45 : (floatingMode ? 0.28 : 0)),
            radius: isDraggingBar ? 16 : 10,
            y: isDraggingBar ? 6 : 4
        )
        .offset(x: effectiveOffset.width, y: effectiveOffset.height)
        .animation(Theme.Motion.quick, value: pcKeyboardOpen)
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .onChange(of: focused) { isFocused in
            if isFocused && pcKeyboardOpen {
                pcKeyboardOpen = false
            }
        }
        .onChange(of: pcKeyboardOpen) { open in
            if !open { pcKeyboard.releaseAll() }
        }
        .onChange(of: model.hostMac) { _ in pcKeyboard.releaseAll() }
        .onChange(of: model.directEditor) { _ in isComposing = false }
        .onDisappear {
            if !model.directIme && isComposing {
                draftHandle.flushComposing?()
            }
            focused = false
        }
        .alert(model.tr("未能发送文字", "Could Not Send Text"), isPresented: $showDraftSendError) {
            Button("好", role: .cancel) {}
        } message: {
            Text(draftSendErrorMessage)
        }
    }

    private func surface<S: InsettableShape>(_ shape: S) -> some View {
        ZStack {
            ContinuousGlassBlur(blur: glassBlur, style: .systemUltraThinMaterialDark).clipShape(shape)
            shape.fill(Color(red: 20 / 255, green: 21 / 255, blue: 26 / 255)
                .opacity(GlassTranslucency.scaleOverlayAlpha(0.92, translucency: glassTranslucency)))
            shape.strokeBorder(.white.opacity(isDraggingBar ? 0x75 / 255 : 0x38 / 255),
                               lineWidth: isDraggingBar ? 1.25 : 0.75)
        }
        .allowsHitTesting(false)
    }

    private var draftField: some View {
        let editor = model.directEditor
        let token = model.sessionGeneration
        let boxShape = RoundedRectangle(cornerRadius: pillH / 2, style: .continuous)
        let hasDraft = !draft.isEmpty || (!model.directIme && isComposing)
        return HStack(alignment: .bottom, spacing: slim ? 3 : 4) {
            DraftTextField(
                placeholder: model.tr("草稿箱", "Draft"),
                directGeneration: editor?.generation,
                currentDirectGeneration: {
                    guard let gen = editor?.generation, model.acceptsDirectIme(token: token, epoch: gen) else { return nil }
                    return gen
                },
                onDirectPreedit: { gen, text in
                    model.bridge.imeReducerEvent(sessionToken: token, kind: RC_IME_PREEDIT, generation: gen, text: text)
                },
                onDirectCancelComposition: { gen in
                    model.bridge.imeReducerEvent(sessionToken: token, kind: RC_IME_CANCEL_COMPOSITION, generation: gen)
                },
                onDirectBackspace: { gen, count in
                    guard count > 0 else { return true }
                    beforeRemoteInput()
                    for _ in 0..<count {
                        if !model.bridge.imeReducerEvent(sessionToken: token, kind: RC_IME_BACKSPACE, generation: gen) {
                            return false
                        }
                    }
                    return true
                },
                onDirectFinalize: { gen, text in
                    guard !text.utf8.contains(0) else {
                        draftSendErrorMessage = "文字含空字符或单个字符过长，未发送。"
                        showDraftSendError = true
                        return false
                    }
                    beforeRemoteInput()
                    if !model.bridge.imeReducerEvent(sessionToken: token, kind: RC_IME_FINALIZE, generation: gen, text: text) {
                        draftSendErrorMessage = "文字含空字符或单个字符过长，未发送。"
                        showDraftSendError = true
                        return false
                    }
                    // A modifier chord is consumed by ime_chord_text on the main queue.
                    if text.contains(where: { $0.isNewline || $0 == "\t" }) { modifiers.releaseArmed() }
                    return true
                },
                onDirectInvalidText: {
                    draftSendErrorMessage = "文字含空字符或单个字符过长，未发送。"
                    showDraftSendError = true
                },
                text: model.directIme ? .constant("") : $draft,
                isFocused: $focused,
                isComposing: $isComposing,
                modifierActive: { modifiers.anyActive },
                onModifierText: { sendAsKeys($0) },
                onEmptyBackspace: {
                    if let editor {
                        beforeRemoteInput()
                        model.bridge.imeReducerEvent(sessionToken: editor.token, kind: RC_IME_BACKSPACE, generation: editor.generation)
                    } else {
                        tapKey(Scan.backspace)
                    }
                },
                onSubmit: { submitFromKeyboard() },
                onForwardKey: { tapKey($0) },
                onFocusReleased: { onReleaseFocus() },
                handle: draftHandle,
                maxLines: draftTakeover ? (slim ? 3 : 4) : 1
            )
            .onAppear {
                if let editor = draftHandle.owner as? UITextView {
                    editor.font = .preferredFont(forTextStyle: .footnote)
                    editor.textContainerInset = UIEdgeInsets(top: 3, left: 0, bottom: 3, right: 0)
                    editor.overrideUserInterfaceStyle = .dark
                }
            }
            .id(editor)
            .accessibilityLabel(model.tr("文字输入框", "Text input"))
            .accessibilityHint(
                model.directIme
                    ? model.tr("选字后立即发送，回车直接发给电脑", "Committed text and Return go directly to the computer")
                    : model.tr("输入后点发送；为空时退格直接发给电脑；按住修饰键时输入的字符直接作为组合键发出", "Tap Send to submit the draft. Backspace on an empty draft goes to the computer.")
            )
            .fixedSize(horizontal: false, vertical: true)
            .frame(height: draftTakeover ? nil : pillH)
            .clipped()
            .opacity(draftTakeover ? 1 : 0)
            .accessibilityHidden(!draftTakeover)
            .overlay(alignment: .leading) {
                if !draftTakeover {
                    Button {
                        model.setDirectIme(false)
                        pcKeyboardOpen = false
                        focused = true
                    } label: {
                        Text(draft.isEmpty ? model.tr("草稿箱", "Draft") : draft)
                            .font(.system(size: slim ? 11 : 12))
                            .foregroundStyle(.white.opacity(draft.isEmpty ? 0.55 : 0.95))
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, minHeight: pillH, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(isComposing)
                    .accessibilityLabel(model.tr("编辑草稿", "Edit draft"))
                }
            }

            if hasDraft {
                Button {
                    if !model.directIme { draftHandle.clear?() }
                    draft = ""
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 9, weight: .semibold))
                        .frame(width: 18, height: 18)
                        .background(.white.opacity(0x24 / 255), in: Circle())
                        .frame(height: pillH)
                }
                .accessibilityLabel(model.tr("清空草稿", "Clear draft"))
            }
            if hasDraft || draftTakeover {
                Button(action: sendTyped) {
                    Text(model.tr("发送", "Send"))
                        .font(.system(size: slim ? 10.5 : 11.5, weight: .bold))
                        .foregroundStyle(draft.isEmpty ? .white.opacity(0.5) : Theme.ControlCenter.inkDark)
                        .lineLimit(1)
                        .padding(.horizontal, slim ? 7 : 9)
                        .frame(height: slim ? 20 : 24)
                        .background(draft.isEmpty ? .white.opacity(0x1F / 255) : MobileUiTokens.capsuleToggleActiveFill, in: Capsule())
                        .frame(height: pillH)
                }
                .fixedSize()
                .disabled(draft.isEmpty || isComposing)
            }
        }
        .buttonStyle(.plain)
        .foregroundStyle(.white)
        .padding(.leading, slim ? 7 : 9)
        .padding(.trailing, 4)
        .frame(minWidth: hasDraft ? 98 : 60, maxWidth: draftTakeover ? .infinity : (slim ? 172 : 230),
               minHeight: pillH)
        .background(.white.opacity(draftTakeover ? 0x21 / 255 : 0x17 / 255), in: boxShape)
        .overlay { boxShape.strokeBorder(.white.opacity(draftTakeover ? 0x5C / 255 : 0x24 / 255), lineWidth: 0.5) }
    }

    private var backButton: some View {
        let backToShortcuts = isLandscape && draftTakeover
        return Button {
            if backToShortcuts {
                playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                focused = false
            } else { close() }
        } label: {
            Image(systemName: backToShortcuts ? "bolt.fill" : "chevron.left")
                .font(.system(size: slim ? 13 : 15, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: pillH, height: pillH)
                .background(.white.opacity(0x1F / 255), in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(backToShortcuts ? model.tr("切回快捷键栏", "Back to shortcuts")
                                           : model.tr("变回主胶囊", "Back to capsule"))
    }

    /// Apple-style 6-dot (`2×3`) drag grip for floating/morphing bar positioning.
    /// Drag to reposition; double-tap to snap back to default docked position.
    private var dragHandle: some View {
        let dotColor = Color.primary.opacity(isDraggingBar ? 0.92 : 0.48)
        return VStack(spacing: 3.5) {
            ForEach(0..<3, id: \.self) { _ in
                HStack(spacing: 3.5) {
                    Circle().fill(dotColor).frame(width: 3, height: 3)
                    Circle().fill(dotColor).frame(width: 3, height: 3)
                }
            }
        }
        .frame(width: slim ? 26 : 24, height: pillH)
        .background(
            isDraggingBar ? Color.primary.opacity(0.18) : Color.clear,
            in: Capsule()
        )
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 2, coordinateSpace: .global)
                .onChanged { value in
                    if !isDraggingBar {
                        isDraggingBar = true
                        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                    }
                    dragDelta = value.translation
                }
                .onEnded { value in
                    commitDrag(translation: value.translation)
                }
        )
        .simultaneousGesture(
            TapGesture(count: 2).onEnded {
                resetBarPosition()
            }
        )
        .accessibilityLabel(model.tr("拖动键盘栏", "Drag keyboard bar"))
        .accessibilityHint(model.tr("拖动调整键盘栏位置，双击恢复默认位置", "Drag to move the keyboard bar, double-tap to reset position"))
    }

    private var imeButton: some View {
        let active = model.directIme && focused
        return Button {
            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
            pcKeyboardOpen = false
            model.setDirectIme(!active)
            focused = model.directIme
            if active { onReleaseFocus() }
        } label: {
            HStack(spacing: 3) {
                Text("Aa").bold()
                if isLandscape { Text(model.tr("输入法", "IME")) }
            }
        }
        .buttonStyle(ModePill(active: active, slim: slim))
        .disabled(isComposing)
        .accessibilityLabel(model.tr("直输输入法", "Direct IME"))
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    private var pcKeyboardButton: some View {
        Button(action: togglePcKeyboard) {
            HStack(spacing: 3) {
                Image(systemName: "keyboard")
                if isLandscape { Text(model.tr("全键盘", "PC")) }
            }
        }
        .buttonStyle(ModePill(active: pcKeyboardOpen, slim: slim))
        .accessibilityLabel(model.tr("电脑全键盘", "Full PC keyboard"))
        .accessibilityAddTraits(pcKeyboardOpen ? .isSelected : [])
    }

    private struct ModePill: ButtonStyle {
        let active: Bool
        let slim: Bool

        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .font(.system(size: slim ? 11 : 12, weight: .semibold))
                .lineLimit(1)
                .fixedSize()
                .foregroundStyle(active ? Theme.ControlCenter.inkDark : .white)
                .padding(.horizontal, slim ? 7 : 9)
                .frame(height: slim ? 26 : 32)
                .background(active ? MobileUiTokens.capsuleToggleActiveFill : .white.opacity(0x1C / 255), in: Capsule())
                .scaleEffect(configuration.isPressed ? 0.93 : 1)
        }
    }

    private var keyRow: some View {
        ScrollView(.horizontal) {
            HStack(spacing: gap) {
                let clusters = keyClusters
                ForEach(clusters.indices, id: \.self) { index in
                    if index > 0 {
                        clusterSeparator
                    }
                    HStack(spacing: gap) {
                        ForEach(clusters[index]) { key in
                            if key.mod {
                                KeyBarModifierCap(
                                    key: key,
                                    state: modifiers.state(key.scan),
                                    hapticLevel: model.feedbackPrefs.keyboardWheelHaptic,
                                    isLocked: { modifiers.state(key.scan) == .locked },
                                    onDown: { modifiers.modifierDown(key.scan) },
                                    onUp: { canceled, gesture in
                                        modifiers.modifierUp(key.scan, canceled: canceled, gesture: gesture)
                                    },
                                    onAccessibilityTap: {
                                        let wasLocked = modifiers.state(key.scan) == .locked
                                        playFeedbackHaptic(level: model.feedbackPrefs.keyboardWheelHaptic, style: .selection)
                                        modifiers.toggle(key.scan)
                                        if !wasLocked && modifiers.state(key.scan) == .locked {
                                            playFeedbackHaptic(level: model.feedbackPrefs.keyboardWheelHaptic, style: .medium)
                                        }
                                    },
                                    onLock: {
                                        playFeedbackHaptic(level: model.feedbackPrefs.keyboardWheelHaptic, style: .medium)
                                        modifiers.lock(key.scan)
                                    }
                                )
                            } else {
                                KeyCap(
                                    key: key,
                                    state: .off,
                                    action: { tap(key) }
                                )
                                .disabled(key.scan == Scan.backspace && isComposing)
                            }
                        }
                    }
                }
            }
            .padding(.trailing, 12)
        }
        .frame(height: pillH)
        .scrollIndicators(.hidden)
        .mask(
            LinearGradient(
                stops: [
                    .init(color: .black, location: 0.0),
                    .init(color: .black, location: 0.88),
                    .init(color: .clear, location: 1.0),
                ],
                startPoint: .leading,
                endPoint: .trailing
            )
        )
    }

    /// Hairline between key clusters.
    private var clusterSeparator: some View {
        Rectangle()
            .fill(Color.white.opacity(0x29 / 255))
            .frame(width: 0.5, height: slim ? 16 : 20)
            .accessibilityHidden(true)
    }

    // MARK: - Actions

    private func commitDrag(translation: CGSize) {
        let screen = UIScreen.main.bounds
        let maxX = max(screen.width * 0.42, 80)
        let minY: CGFloat = -24
        let maxY = max(screen.height - 180, 120)
        let rawX = persistedOffset.width + translation.width
        let rawY = persistedOffset.height + translation.height
        let clampedX = min(max(rawX, -maxX), maxX)
        let clampedY = min(max(rawY, minY), maxY)
        if isLandscape {
            landOffsetX = Double(clampedX)
            landOffsetY = Double(clampedY)
        } else {
            portOffsetX = Double(clampedX)
            portOffsetY = Double(clampedY)
        }
        floatingMode = abs(clampedX) > 2 || abs(clampedY) > 2
        withAnimation(Theme.Motion.quick) {
            dragDelta = .zero
            isDraggingBar = false
        }
    }

    private func resetBarPosition() {
        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .medium)
        withAnimation(Theme.Motion.quick) {
            if isLandscape {
                landOffsetX = 0
                landOffsetY = 0
            } else {
                portOffsetX = 0
                portOffsetY = 0
            }
            floatingMode = false
            dragDelta = .zero
            isDraggingBar = false
        }
    }

    private func togglePcKeyboard() {
        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
        pcKeyboardOpen.toggle()
        if pcKeyboardOpen {
            model.setDirectIme(false)
            focused = false
            // PC keyboard keys go out directly; the hardware keyboard goes back to the screen.
            onReleaseFocus()
        }
    }

    private func close() {
        playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
        if !model.directIme && isComposing {
            draftHandle.flushComposing?()
        }
        focused = false
        onClose()
    }

    private func tap(_ k: Key) {
        if k.scan == Scan.backspace && k.mods.isEmpty && k.chord == nil {
            guard !isComposing else { return }
            // With the PC keyboard open, Backspace targets the computer.
            if !model.directIme && !pcKeyboardOpen && !draft.isEmpty {
                playFeedbackHaptic(level: model.feedbackPrefs.keyboardWheelHaptic, style: .selection)
                // Delete at the caret through the field; without focus the caret is at the end.
                if draftHandle.deleteBackward?() != true { draft.removeLast() }
                return
            }
        }
        guard model.canSendSessionInput else { return }
        playFeedbackHaptic(level: model.feedbackPrefs.keyboardWheelHaptic, style: .selection)
        draftHandle.resetDirectShadow?()
        beforeRemoteInput()
        if !k.mods.isEmpty {
            modifiers.fireChord(k.mods, scan: k.scan)
        } else if let c = k.chord {
            modifiers.fireChord([c], scan: k.scan)
        } else {
            modifiers.fireKey(k.scan)
        }
    }

    /// One key wrapped with any armed modifiers; locked and hold-chord modifiers stay down.
    private func tapKey(_ scan: Int) {
        guard model.canSendSessionInput else { return }
        draftHandle.resetDirectShadow?()
        beforeRemoteInput()
        modifiers.fireKey(scan)
    }

    private func sendAsKeys(_ text: String) {
        guard model.canSendSessionInput, !text.isEmpty else { return }
        draftHandle.resetDirectShadow?()
        beforeRemoteInput()
        modifiers.fireModifierChordText(text)
    }

    private func sendTyped() {
        playFeedbackHaptic(level: model.feedbackPrefs.keyboardWheelHaptic, style: .selection)
        sendDraft()
    }

    /// Return on the system keyboard: send the draft, or a plain Enter when it is empty. The
    /// keyboard stays up for the next line.
    private func submitFromKeyboard() {
        if let editor = model.directEditor {
            draftHandle.resetDirectShadow?()
            beforeRemoteInput()
            model.bridge.imeReducerEvent(sessionToken: editor.token, kind: RC_IME_ENTER, generation: editor.generation)
        } else if draft.isEmpty {
            tapKey(Scan.enter)
        } else {
            sendDraft()
        }
        focused = true
    }

    private func sendDraft() {
        guard model.canSendSessionInput else { return }
        if isComposing { draftHandle.flushComposing?() }
        guard !draft.utf8.contains(0) else {
            draftSendErrorMessage = "草稿含有空字符，未发送。请删除空字符后重试。"
            showDraftSendError = true
            return
        }
        beforeRemoteInput()
        let restoreDirect = model.directIme
        model.retireDirectIme()
        defer { if restoreDirect { model.setDirectIme(true) } }
        guard let editor = ImeEditor(token: model.sessionGeneration, direct: false, transition: model.bridge.imeTransition),
              model.bridge.imeReducerEvent(sessionToken: editor.token, kind: RC_IME_SEND_DRAFT, generation: editor.generation, text: draft) else {
            draftSendErrorMessage = "草稿发送失败，请重试。"
            showDraftSendError = true
            return
        }
        modifiers.releaseArmed()
        draft = ""
    }
}

/// Modifier key cap on the horizontal key bar supporting short-tap arm, double-tap lock with
/// haptic, two-handed hold-to-chord, 380 ms long-hold cancel, and scroll-pan cancellation.
private struct KeyBarModifierCap: View {
    let key: KeyBar.Key
    let state: ModifierState
    let hapticLevel: HapticLevel
    let isLocked: () -> Bool
    let onDown: () -> Int64
    let onUp: (_ canceled: Bool, _ gesture: Int64) -> Void
    let onAccessibilityTap: () -> Void
    let onLock: () -> Void

    private static let dragCancelDistance: CGFloat = 8

    @State private var pressed = false
    @State private var canceledByDrag = false
    @State private var activeGesture: Int64?
    @GestureState private var touching = false

    var body: some View {
        KeyCap.Pill(key: key, state: state)
            .scaleEffect(pressed ? 0.93 : 1.0)
            .animation(.spring(response: 0.18, dampingFraction: 0.75), value: pressed)
            .simultaneousGesture(
                DragGesture(minimumDistance: 0)
                    .updating($touching) { _, s, _ in s = true }
                    .onChanged { value in
                        guard !canceledByDrag else { return }
                        if !pressed {
                            pressed = true
                            playFeedbackHaptic(level: hapticLevel, style: .selection)
                            activeGesture = onDown()
                        } else if hypot(value.translation.width, value.translation.height) > Self.dragCancelDistance {
                            canceledByDrag = true
                            release(canceled: true)
                        }
                    }
                    .onEnded { _ in
                        canceledByDrag = false
                        release(canceled: false)
                    }
            )
            .onChange(of: touching) { down in
                if !down {
                    canceledByDrag = false
                    release(canceled: true)
                }
            }
            .onDisappear {
                canceledByDrag = false
                release(canceled: true)
            }
            .accessibilityElement()
            .accessibilityLabel(key.spoken ?? key.label)
            .accessibilityHint(KeyCap.modifierHint)
            .accessibilityValue(KeyCap.stateName(state))
            .accessibilityAddTraits(state != .off ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { onAccessibilityTap() }
            .modifier(KeyCap.LockAction(enabled: state != .locked, lock: onLock))
    }

    private func release(canceled: Bool) {
        pressed = false
        guard let gesture = activeGesture else { return }
        activeGesture = nil
        let wasLocked = isLocked()
        onUp(canceled, gesture)
        if !wasLocked && isLocked() {
            playFeedbackHaptic(level: hapticLevel, style: .medium)
        }
    }
}
