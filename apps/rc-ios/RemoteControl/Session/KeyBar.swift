import SwiftUI

/// Shortcut keys plus a draft box under the session toolbar. Text is typed into the draft (so
/// Chinese input methods can finish composing) and sent on 发送 or Return; keys go out right
/// away. Ctrl / Alt / Shift / Win are one-shot: tap one, then a key or a typed letter, and the
/// chord is sent with the modifier released afterwards.
///
/// The panel is one Liquid Glass surface (material before iOS 26). Everything on it uses
/// fills, never glass, so there is no glass on glass.
struct KeyBar: View {
    @ObservedObject var model: AppModel
    let onClose: () -> Void

    @State private var draft = ""
    @State private var armed: [Int] = []
    @FocusState private var focused: Bool

    struct Key: Identifiable {
        let label: String
        let scan: Int
        var chord: Int? = nil
        var mod = false
        /// SF Symbol drawn instead of `label` where the symbol is clearer.
        var symbol: String? = nil
        /// What VoiceOver reads when `label` alone is unclear (symbols, abbreviations).
        var spoken: String? = nil
        var id: String { label }
    }

    // Key clusters, left to right. Each cluster is its own literal so the type checker
    // never sees one long chain.
    private static let escapeKeys: [Key] = [
        Key(label: "Esc", scan: Scan.esc, spoken: "Esc 键"),
        Key(label: "Tab", scan: Scan.tab, symbol: "arrow.right.to.line", spoken: "Tab 键"),
    ]

    private static let modifierKeys: [Key] = [
        Key(label: "Ctrl", scan: Scan.ctrl, mod: true),
        Key(label: "Alt", scan: Scan.alt, mod: true),
        Key(label: "Shift", scan: Scan.shift, mod: true, symbol: "shift", spoken: "Shift"),
        Key(label: "Win", scan: Scan.win, mod: true, spoken: "Win 键"),
    ]

    private static let arrowKeys: [Key] = [
        Key(label: "←", scan: Scan.left, symbol: "arrow.left", spoken: "左方向键"),
        Key(label: "↑", scan: Scan.up, symbol: "arrow.up", spoken: "上方向键"),
        Key(label: "↓", scan: Scan.down, symbol: "arrow.down", spoken: "下方向键"),
        Key(label: "→", scan: Scan.right, symbol: "arrow.right", spoken: "右方向键"),
    ]

    private static let pageKeys: [Key] = [
        Key(label: "Home", scan: Scan.home),
        Key(label: "End", scan: Scan.end),
        Key(label: "PgUp", scan: Scan.pgUp, spoken: "向上翻页"),
        Key(label: "PgDn", scan: Scan.pgDn, spoken: "向下翻页"),
    ]

    private static let editKeys: [Key] = [
        Key(label: "⌫", scan: Scan.backspace, symbol: "delete.left", spoken: "退格"),
        Key(label: "Del", scan: Scan.delete, spoken: "Delete 删除"),
        Key(label: "Enter", scan: Scan.enter, symbol: "return", spoken: "回车"),
    ]

    private static let shortcutKeys: [Key] = [
        Key(label: "复制", scan: 0x2E, chord: Scan.ctrl),
        Key(label: "粘贴", scan: 0x2F, chord: Scan.ctrl),
        Key(label: "撤销", scan: 0x2C, chord: Scan.ctrl),
        Key(label: "全选", scan: 0x1E, chord: Scan.ctrl),
    ]

    private static let functionKeys: [Key] = (1...12).map { n in
        Key(label: "F\(n)", scan: Scan.f(n))
    }

    private static let clusters: [[Key]] = [
        escapeKeys, modifierKeys, arrowKeys, pageKeys, editKeys, shortcutKeys, functionKeys,
    ]

    /// Panel padding: panel radius minus inner radius, so the field and keys read concentric.
    private static let panelPadding: CGFloat = Theme.Radius.panel - Theme.Radius.inner

    /// Label height inside the bordered 发送 button; with the style's own insets the
    /// button comes out about 44 pt tall, level with the draft field.
    private static let sendLabelMinHeight: CGFloat = 30

    /// Height of the hairline between key clusters, a little shorter than a key cap.
    private static let separatorHeight: CGFloat = 24

    var body: some View {
        VStack(spacing: Theme.Spacing.s) {
            draftRow
            keyRow
        }
        .padding(Self.panelPadding)
        .frame(maxWidth: Theme.Size.panelMaxWidth)
        .floatingGlass(in: RoundedRectangle(cornerRadius: Theme.Radius.panel, style: .continuous))
        .environment(\.colorScheme, .dark)
        .onAppear { focused = true }
    }

    private var draftRow: some View {
        HStack(spacing: Theme.Spacing.s) {
            TextField("输入文字，回车发送并换行", text: $draft)
                .textFieldStyle(.plain)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .focused($focused)
                .submitLabel(.send)
                .onSubmit { sendDraft(withEnter: true) }
                .padding(.horizontal, Theme.Spacing.m)
                .frame(minHeight: Theme.Size.hit)
                .background(
                    Theme.Colors.onGlassFill,
                    in: RoundedRectangle(cornerRadius: Theme.Radius.inner, style: .continuous)
                )

            Button(action: sendTyped) {
                Text("发送")
                    .bold()
                    .frame(minHeight: Self.sendLabelMinHeight)
            }
            .buttonStyle(.borderedProminent)
            .buttonBorderShape(.roundedRectangle(radius: Theme.Radius.inner))
            .disabled(draft.isEmpty)

            Button(action: onClose) {
                Label("收起键盘", systemImage: "xmark")
                    .labelStyle(.iconOnly)
                    .font(Font.body.bold())
                    .frame(width: Theme.Size.hit, height: Theme.Size.hit)
                    .background(Theme.Colors.onGlassFill, in: Circle())
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
        }
    }

    private var keyRow: some View {
        ScrollView(.horizontal) {
            HStack(spacing: Theme.Spacing.s) {
                ForEach(Self.clusters.indices, id: \.self) { index in
                    if index > 0 {
                        clusterSeparator
                    }
                    HStack(spacing: Theme.Spacing.xs) {
                        ForEach(Self.clusters[index]) { key in
                            KeyCap(key: key, armed: isArmed(key)) { tap(key) }
                        }
                    }
                }
            }
        }
        .scrollIndicators(.hidden)
    }

    /// Hairline between key clusters.
    private var clusterSeparator: some View {
        Rectangle()
            .fill(Color.primary.opacity(0.22))
            .frame(width: 1, height: Self.separatorHeight)
            .accessibilityHidden(true)
    }

    private func isArmed(_ k: Key) -> Bool {
        k.mod && armed.contains(k.scan)
    }

    private func tap(_ k: Key) {
        if k.mod {
            if let i = armed.firstIndex(of: k.scan) { armed.remove(at: i) } else { armed.append(k.scan) }
            return
        }
        if k.scan == Scan.backspace && !draft.isEmpty {
            draft.removeLast()
            return
        }
        var mods = armed
        if let c = k.chord, !mods.contains(c) { mods.insert(c, at: 0) }
        if mods.isEmpty { model.tapKey(k.scan) } else { model.chord(mods, k.scan) }
        armed = []
    }

    private func sendTyped() {
        sendDraft(withEnter: false)
    }

    private func sendDraft(withEnter: Bool) {
        let text = draft
        draft = ""
        if !armed.isEmpty {
            // Ctrl + "c" from the soft keyboard means the real Ctrl+C.
            for ch in text {
                let s = Scan.forChar(ch)
                if s != 0 { model.chord(armed, s) } else { model.sendText(String(ch)) }
            }
            armed = []
        } else {
            // Newlines and tabs go as real Enter / Tab keys, everything else as text.
            var run = ""
            for ch in text {
                let key = ch == "\n" ? Scan.enter : ch == "\t" ? Scan.tab : 0
                if key == 0 {
                    run.append(ch)
                } else {
                    model.sendText(run)
                    run = ""
                    model.tapKey(key)
                }
            }
            model.sendText(run)
        }
        if withEnter { model.tapKey(Scan.enter) }
        focused = true
    }
}
