import SwiftUI
import UIKit

/// Lets the key bar act on the draft field, where UIKit owns the caret and IME composition.
final class DraftFieldHandle {
    /// Handles Backspace at the active caret or selection, even if the caret is at the start.
    /// False lets the key bar fall back to its unfocused draft.
    var deleteBackward: (() -> Bool)?
    /// Clears both committed text and any active IME marked text.
    var clear: (() -> Void)?
    /// Commits any active IME marked text into the binding immediately.
    var flushComposing: (() -> Void)?
    /// Drops the local Direct IME shadow buffer when a remote key or submit invalidates caret context.
    var resetDirectShadow: (() -> Void)?
    weak var owner: UIView?
}

/// Multi-line auto-expanding UIKit text editor for the remote key bar. Unlike SwiftUI `TextField`,
/// overriding `deleteBackward()` lets an empty draft forward Backspace directly to the remote PC
/// while keeping Chinese IME marked text composition intact, wrapping up to `maxLines` before scrolling.
struct DraftTextField: UIViewRepresentable {
    let placeholder: String
    let directGeneration: UInt64?
    let currentDirectGeneration: () -> UInt64?
    let onDirectPreedit: (UInt64, String) -> Void
    let onDirectCancelComposition: (UInt64) -> Void
    let onDirectBackspace: (UInt64, Int) -> Bool
    let onDirectFinalize: (UInt64, String) -> Bool
    var onDirectInvalidText: () -> Void = {}
    @Binding var text: String
    @Binding var isFocused: Bool
    @Binding var isComposing: Bool
    /// True while a sticky modifier (Ctrl / Alt / Shift / Win) is held.
    let modifierActive: () -> Bool
    /// Invoked with newly typed ASCII text while a modifier is active.
    let onModifierText: (String) -> Void
    /// Invoked when Backspace is pressed on an empty draft (no marked text).
    let onEmptyBackspace: () -> Void
    /// Invoked when the system keyboard's Return/Send key is pressed.
    let onSubmit: () -> Void
    /// Invoked with Esc, Tab, or Delete on an empty draft from a hardware keyboard: these go
    /// straight to the computer, as in Android's RemoteDraftEditText.onKeyDown.
    var onForwardKey: (Int) -> Void = { _ in }
    /// Invoked after the field gave up focus, so the remote screen can take the hardware
    /// keyboard back.
    var onFocusReleased: () -> Void = {}
    /// Lets the key bar delete at the caret or clear the field.
    var handle: DraftFieldHandle?
    /// Maximum visible lines in draft mode before vertical scrolling takes over.
    var maxLines: Int = 4

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> BackspaceTextView {
        let view = BackspaceTextView()
        view.delegate = context.coordinator
        view.onEmptyBackspace = { [weak coord = context.coordinator] in
            coord?.handleEmptyBackspace()
        }
        view.onLocalDeletion = { [weak coord = context.coordinator] tv in
            coord?.textViewDidChange(tv)
        }
        view.onFlushOnResign = { [weak coord = context.coordinator] tv in
            coord?.flushDraftText(from: tv)
        }
        view.onDirectResign = { [weak coord = context.coordinator] in
            coord?.clearDirectShadowState()
        }
        view.onForwardKey = { [weak coord = context.coordinator] scan in
            guard let coord, coord.current else { return }
            coord.parent.onForwardKey(scan)
        }
        handle?.owner = view
        handle?.deleteBackward = Self.deleteAction(view: view)
        handle?.clear = Self.clearAction(view: view, coordinator: context.coordinator)
        handle?.flushComposing = Self.flushAction(view: view, coordinator: context.coordinator)
        handle?.resetDirectShadow = Self.resetDirectShadowAction(view: view, coordinator: context.coordinator)
        view.direct = directGeneration != nil
        view.placeholderText = placeholder
        view.textColor = .label
        view.tintColor = .tintColor
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.autocorrectionType = .no
        view.autocapitalizationType = .none
        view.spellCheckingType = .no
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.returnKeyType = .default
        view.enablesReturnKeyAutomatically = false
        view.backgroundColor = .clear
        view.textContainerInset = UIEdgeInsets(top: 6, left: 0, bottom: 6, right: 0)
        view.textContainer.lineFragmentPadding = 0
        view.isScrollEnabled = false
        view.showsHorizontalScrollIndicator = false
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentHuggingPriority(.defaultHigh, for: .vertical)
        view.setContentCompressionResistancePriority(.required, for: .vertical)
        context.coordinator.syncText(to: view)
        view.updatePlaceholderVisibility()
        return view
    }

    func updateUIView(_ view: BackspaceTextView, context: Context) {
        let coordinator = context.coordinator
        coordinator.parent = self
        view.direct = directGeneration != nil
        if view.placeholderText != placeholder {
            view.placeholderText = placeholder
        }
        coordinator.syncText(to: view)
        view.updatePlaceholderVisibility()
        if isFocused != view.isFirstResponder {
            DispatchQueue.main.async { [weak view, weak coordinator] in
                guard let view, let coordinator, coordinator.current, view.window != nil, view.delegate === coordinator else { return }
                let wantsFocus = coordinator.parent.isFocused
                guard wantsFocus != view.isFirstResponder else { return }
                if wantsFocus {
                    view.becomeFirstResponder()
                } else {
                    _ = view.resignFirstResponder()
                }
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: BackspaceTextView, context: Context) -> CGSize? {
        let proposedWidth = proposal.width.flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
        let width = proposedWidth ?? (uiView.bounds.width > 0 ? uiView.bounds.width : 200)
        let lineHeight = uiView.font?.lineHeight ?? 20
        let verticalInsets = uiView.textContainerInset.top + uiView.textContainerInset.bottom
        let effectiveMaxLines = directGeneration != nil ? 1 : max(1, maxLines)
        let minHeight = ceil(lineHeight + verticalInsets)
        if directGeneration != nil {
            if !uiView.isScrollEnabled {
                uiView.isScrollEnabled = true
            }
            return CGSize(width: width, height: minHeight)
        }
        let maxHeight = ceil(lineHeight * CGFloat(effectiveMaxLines) + verticalInsets)
        let fitting = uiView.sizeThatFits(CGSize(width: max(width, 1), height: .greatestFiniteMagnitude))
        let clampedHeight = min(max(ceil(fitting.height), minHeight), maxHeight)
        let needsScroll = fitting.height > maxHeight + 1
        if uiView.isScrollEnabled != needsScroll {
            uiView.isScrollEnabled = needsScroll
        }
        return CGSize(width: width, height: clampedHeight)
    }

    static func dismantleUIView(_ view: BackspaceTextView, coordinator: Coordinator) {
        if !view.direct, (view.markedTextRange != nil || coordinator.parent.isComposing) {
            view.unmarkText()
            coordinator.flushDraftText(from: view)
        }
        coordinator.clearDirectShadowState()
        view.delegate = nil
        view.onEmptyBackspace = {}
        view.onForwardKey = { _ in }
        view.onLocalDeletion = { _ in }
        view.onFlushOnResign = { _ in }
        view.onDirectResign = {}
        if let handle = coordinator.parent.handle, handle.owner === view {
            handle.owner = nil
            handle.deleteBackward = nil
            handle.clear = nil
            handle.flushComposing = nil
            handle.resetDirectShadow = nil
        }
        _ = view.resignFirstResponder()
    }

    /// The key bar's ⌫ while the draft shows: deletes like the keyboard's own Delete, before
    /// the caret or the selection.
    @MainActor
    private static func deleteAction(view: BackspaceTextView) -> () -> Bool {
        return { [weak view] in
            guard let view, view.isFirstResponder else { return false }
            guard view.markedTextRange == nil, !(view.text ?? "").isEmpty else { return true }
            view.deleteDraftLocally(forward: false)
            return true
        }
    }

    @MainActor
    private static func clearAction(view: BackspaceTextView, coordinator: Coordinator) -> () -> Void {
        return { [weak view, weak coordinator] in
            guard let view, let coordinator else { return }
            coordinator.clearDraft(in: view)
        }
    }

    @MainActor
    private static func flushAction(view: BackspaceTextView, coordinator: Coordinator) -> () -> Void {
        return { [weak view, weak coordinator] in
            guard let view, let coordinator else { return }
            if !view.direct, view.markedTextRange != nil {
                view.unmarkText()
            }
            coordinator.flushDraftText(from: view)
        }
    }

    @MainActor
    private static func resetDirectShadowAction(view: BackspaceTextView, coordinator: Coordinator) -> () -> Void {
        return { [weak view, weak coordinator] in
            guard let view, let coordinator else { return }
            coordinator.resetDirectShadow(in: view)
        }
    }

    final class BackspaceTextView: UITextView {
        var direct = false
        private(set) var retiring = false
        var onEmptyBackspace: () -> Void = {}
        var onForwardKey: (Int) -> Void = { _ in }
        var onLocalDeletion: (UITextView) -> Void = { _ in }
        var onFlushOnResign: (UITextView) -> Void = { _ in }
        var onDirectResign: () -> Void = {}
        /// Hardware presses handled here instead of passed to UIKit.
        private var consumedPresses = Set<UIPress>()
        /// A hardware Backspace that began in the draft stays local for its entire hold.
        private var localBackspaces = Set<UIPress>()

        private let placeholderLabel: UILabel = {
            let label = UILabel()
            label.textColor = .secondaryLabel
            label.numberOfLines = 1
            label.lineBreakMode = .byTruncatingTail
            label.adjustsFontForContentSizeCategory = true
            label.isUserInteractionEnabled = false
            return label
        }()

        var placeholderText: String = "" {
            didSet {
                placeholderLabel.text = placeholderText
                setNeedsLayout()
            }
        }

        override var font: UIFont? {
            didSet {
                placeholderLabel.font = font
                setNeedsLayout()
            }
        }

        override var text: String! {
            didSet {
                updatePlaceholderVisibility()
            }
        }

        override init(frame: CGRect, textContainer: NSTextContainer?) {
            super.init(frame: frame, textContainer: textContainer)
            addSubview(placeholderLabel)
        }

        required init?(coder: NSCoder) {
            super.init(coder: coder)
            addSubview(placeholderLabel)
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            let inset = textContainerInset
            let pad = textContainer.lineFragmentPadding
            let maxW = max(bounds.width - inset.left - inset.right - pad * 2, 0)
            let lineH = font?.lineHeight ?? 20
            placeholderLabel.frame = CGRect(x: inset.left + pad, y: inset.top, width: maxW, height: ceil(lineH))
        }

        func updatePlaceholderVisibility() {
            let empty = (text ?? "").isEmpty && markedTextRange == nil
            placeholderLabel.isHidden = !empty
        }

        // No three-finger undo / copy / paste gestures while typing: three fingers on the
        // remote screen toggle the key bar.
        override var editingInteractionConfiguration: UIEditingInteractionConfiguration { .none }

        // Prevent shake-to-undo or Cmd+Z on the hidden direct-IME view from replaying shadow edits.
        override var undoManager: UndoManager? { direct ? nil : super.undoManager }

        override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
            if direct {
                switch action {
                case #selector(UIResponderStandardEditActions.cut(_:)),
                     #selector(UIResponderStandardEditActions.copy(_:)),
                     #selector(UIResponderStandardEditActions.select(_:)),
                     #selector(UIResponderStandardEditActions.selectAll(_:)):
                    return false
                default:
                    break
                }
            }
            return super.canPerformAction(action, withSender: sender)
        }

        override func resignFirstResponder() -> Bool {
            if direct {
                retiring = true
            } else if markedTextRange != nil {
                // Commit active IME composition so uncommitted pinyin/kana isn't lost on resign.
                unmarkText()
            }
            let resigned = super.resignFirstResponder()
            if direct && resigned {
                text = ""
                onDirectResign()
            } else if !direct && resigned {
                onFlushOnResign(self)
            }
            retiring = false
            updatePlaceholderVisibility()
            return resigned
        }

        override func deleteBackward() {
            if markedTextRange != nil {
                super.deleteBackward()
            } else if (text ?? "").isEmpty {
                if localBackspaces.isEmpty { onEmptyBackspace() }
            } else {
                deleteDraftLocally(forward: false)
            }
            updatePlaceholderVisibility()
        }

        func deleteDraftLocally(forward: Bool) {
            let current = text ?? ""
            let utf16 = current as NSString
            let length = utf16.length
            guard length > 0 else { return }
            let start = selectedTextRange.map { offset(from: beginningOfDocument, to: $0.start) } ?? -1
            let end = selectedTextRange.map { offset(from: beginningOfDocument, to: $0.end) } ?? -1
            let span: NSRange
            if (0...length).contains(start), (0...length).contains(end), start != end {
                span = utf16.rangeOfComposedCharacterSequences(for: NSRange(location: min(start, end), length: abs(end - start)))
            } else {
                let caret = (0...length).contains(start) && start == end ? start : (forward ? 0 : length)
                let index = forward ? caret : caret - 1
                guard (0..<length).contains(index) else {
                    if direct && !forward && localBackspaces.isEmpty {
                        onEmptyBackspace()
                    }
                    return
                }
                span = utf16.rangeOfComposedCharacterSequence(at: index)
            }
            guard let from = position(from: beginningOfDocument, offset: span.location),
                  let to = position(from: from, offset: span.length),
                  let range = textRange(from: from, to: to) else { return }
            replace(range, withText: "")
            updatePlaceholderVisibility()
            // UIKit does not always deliver textViewDidChange for a programmatic replacement.
            onLocalDeletion(self)
        }

        private func forwardScan(_ press: UIPress) -> Int? {
            guard markedTextRange == nil, let key = press.key else { return nil }
            if direct {
                switch key.keyCode {
                case .keyboardLeftArrow: return Scan.left
                case .keyboardRightArrow: return Scan.right
                case .keyboardUpArrow: return Scan.up
                case .keyboardDownArrow: return Scan.down
                default: break
                }
            }
            switch key.keyCode {
            case .keyboardEscape: return Scan.esc
            case .keyboardTab: return Scan.tab
            case .keyboardDeleteForward: return (direct || (text ?? "").isEmpty) ? Scan.delete : nil
            default: return nil
            }
        }

        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            var rest = Set<UIPress>()
            for p in presses {
                if p.key?.keyCode == .keyboardDeleteOrBackspace,
                   (markedTextRange != nil || (!direct && !(text ?? "").isEmpty)) {
                    localBackspaces.insert(p)
                }
                if consumedPresses.contains(p) { continue }
                if let scan = forwardScan(p) {
                    consumedPresses.insert(p)
                    onForwardKey(scan)
                } else if markedTextRange == nil, p.key?.keyCode == .keyboardDeleteForward {
                    consumedPresses.insert(p)
                    deleteDraftLocally(forward: true)
                } else {
                    rest.insert(p)
                }
            }
            if !rest.isEmpty { super.pressesBegan(rest, with: event) }
        }

        override func pressesChanged(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            let rest = presses.subtracting(consumedPresses)
            if !rest.isEmpty { super.pressesChanged(rest, with: event) }
        }

        override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            let rest = takeConsumed(presses)
            if !rest.isEmpty { super.pressesEnded(rest, with: event) }
        }

        override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            let rest = takeConsumed(presses)
            if !rest.isEmpty { super.pressesCancelled(rest, with: event) }
        }

        /// Forgets the consumed presses among `presses`; returns the others.
        private func takeConsumed(_ presses: Set<UIPress>) -> Set<UIPress> {
            localBackspaces.subtract(presses)
            let mine = presses.intersection(consumedPresses)
            consumedPresses.subtract(mine)
            return presses.subtracting(mine)
        }
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: DraftTextField
        /// True while the coordinator rewrites the editor itself; those changes are not typing.
        private var rewriting = false
        /// Bounded local tail of already-forwarded direct-IME text for LCP diffing.
        private var directShadow = DirectImeShadow()

        init(_ parent: DraftTextField) {
            self.parent = parent
        }

        var current: Bool { parent.directGeneration == nil || parent.directGeneration == parent.currentDirectGeneration() }

        func clearDirectShadowState() {
            directShadow.reset()
        }

        func resetDirectShadow(in textView: UITextView) {
            guard parent.directGeneration != nil else { return }
            directShadow.reset()
            guard textView.markedTextRange == nil, !(textView.text ?? "").isEmpty else { return }
            rewriting = true
            textView.text = ""
            rewriting = false
            (textView as? BackspaceTextView)?.updatePlaceholderVisibility()
        }

        private static func appended(old: String, new: String) -> String? {
            guard new.count > old.count, new.hasPrefix(old) else { return nil }
            return String(new.dropFirst(old.count))
        }

        // MARK: - UITextView support

        func syncText(to textView: UITextView) {
            guard parent.directGeneration == nil else { return }
            guard !parent.isComposing, textView.markedTextRange == nil, textView.text != parent.text else { return }
            rewriting = true
            textView.text = parent.text
            rewriting = false
            (textView as? BackspaceTextView)?.updatePlaceholderVisibility()
        }

        func clearDraft(in textView: BackspaceTextView) {
            guard parent.directGeneration == nil else { return }
            rewriting = true
            if textView.markedTextRange != nil {
                textView.unmarkText()
            }
            textView.text = ""
            rewriting = false
            textView.updatePlaceholderVisibility()
            if parent.isComposing { parent.isComposing = false }
            if !parent.text.isEmpty { parent.text = "" }
        }

        func flushDraftText(from textView: UITextView) {
            guard parent.directGeneration == nil else { return }
            let committed = textView.text ?? ""
            if parent.isComposing { parent.isComposing = false }
            if parent.text != committed { parent.text = committed }
            (textView as? BackspaceTextView)?.updatePlaceholderVisibility()
        }

        func handleEmptyBackspace() {
            guard current, !parent.isComposing, parent.text.isEmpty else { return }
            parent.onEmptyBackspace()
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            if !parent.isFocused { parent.isFocused = true }
        }

        func textViewDidChange(_ textView: UITextView) {
            (textView as? BackspaceTextView)?.updatePlaceholderVisibility()
            guard !rewriting, current else { return }
            if parent.directGeneration != nil {
                guard textView.isFirstResponder, (textView as? BackspaceTextView)?.retiring != true else { return }
            }
            let next = textView.text ?? ""
            if let marked = textView.markedTextRange {
                if !parent.isComposing { parent.isComposing = true }
                if let gen = parent.directGeneration {
                    parent.onDirectPreedit(gen, textView.text(in: marked) ?? next)
                }
                return
            }
            let wasComposing = parent.isComposing
            if wasComposing {
                parent.isComposing = false
                if let gen = parent.directGeneration, next == directShadow.text {
                    parent.onDirectCancelComposition(gen)
                    return
                }
            } else if parent.modifierActive(),
                      let typed = Self.appended(old: parent.directGeneration != nil ? directShadow.text : parent.text, new: next),
                      typed.utf8.allSatisfy({ $0 < 128 }) {
                if parent.directGeneration != nil {
                    resetDirectShadow(in: textView)
                } else {
                    rewriting = true
                    textView.text = parent.text
                    rewriting = false
                    (textView as? BackspaceTextView)?.updatePlaceholderVisibility()
                }
                parent.onModifierText(typed)
                return
            }
            if let gen = parent.directGeneration {
                let delta = DirectImeShadow.diff(from: directShadow.text, to: next)
                guard !delta.isEmpty else { return }
                if !delta.insertText.isEmpty, delta.insertText.utf8.contains(0) {
                    parent.onDirectInvalidText()
                    resetDirectShadow(in: textView)
                    return
                }
                if wasComposing && delta.deleteCount > 0 {
                    parent.onDirectCancelComposition(gen)
                }
                if delta.deleteCount > 0 {
                    guard parent.onDirectBackspace(gen, delta.deleteCount) else {
                        resetDirectShadow(in: textView)
                        return
                    }
                }
                if !delta.insertText.isEmpty {
                    guard parent.onDirectFinalize(gen, delta.insertText) else {
                        resetDirectShadow(in: textView)
                        return
                    }
                }
                if parent.modifierActive() || DirectImeShadow.shouldResetAfterCommit(delta.insertText) {
                    resetDirectShadow(in: textView)
                    return
                }
                let atEnd: Bool = {
                    guard let range = textView.selectedTextRange, range.isEmpty else { return false }
                    return textView.offset(from: range.end, to: textView.endOfDocument) == 0
                }()
                if let trimmed = directShadow.commit(next, canTrim: atEnd) {
                    rewriting = true
                    textView.text = trimmed
                    let end = textView.endOfDocument
                    textView.selectedTextRange = textView.textRange(from: end, to: end)
                    rewriting = false
                    (textView as? BackspaceTextView)?.updatePlaceholderVisibility()
                }
            } else if parent.text != next {
                parent.text = next
            }
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            // A candidate can finish composition without changing the visible text.
            if parent.isComposing && textView.markedTextRange == nil {
                textViewDidChange(textView)
            }
        }

        func textViewDidEndEditing(_ textView: UITextView) {
            guard current else { return }
            if let gen = parent.directGeneration {
                if parent.isComposing { parent.onDirectCancelComposition(gen) }
                directShadow.reset()
                rewriting = true
                textView.text = ""
                rewriting = false
                parent.isComposing = false
                (textView as? BackspaceTextView)?.updatePlaceholderVisibility()
            } else {
                if textView.markedTextRange != nil {
                    textView.unmarkText()
                }
                flushDraftText(from: textView)
            }
            if parent.isFocused { parent.isFocused = false }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.current, !self.parent.isFocused else { return }
                self.parent.onFocusReleased()
            }
        }

        func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            guard current else { return false }
            if text == "\n", textView.markedTextRange == nil {
                if parent.directGeneration != nil {
                    if parent.isComposing { textViewDidChange(textView) }
                    parent.onSubmit()
                    return false
                }
                // Empty draft + Return sends a remote Enter; non-empty draft inserts a newline for multi-line editing.
                if (textView.text ?? "").isEmpty {
                    parent.onSubmit()
                    return false
                }
            }
            return true
        }
    }
}
