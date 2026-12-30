import SwiftUI
import UIKit
import XCTest

final class DirectImeShadowTests: XCTestCase {
    func testWeChatVoiceRevisionDeletesOldSuffixAndInsertsRevisedTail() {
        var shadow = DirectImeShadow()
        let first = "这是一条文字转语音，不对，语音转文字撤测试"
        let d1 = DirectImeShadow.diff(from: shadow.text, to: first)
        XCTAssertEqual(d1, .init(deleteCount: 0, insertText: first))
        XCTAssertNil(shadow.commit(first, canTrim: true))

        let revised = "这是一条语音转文字测试"
        let d2 = DirectImeShadow.diff(from: shadow.text, to: revised)
        XCTAssertEqual(d2, .init(deleteCount: 17, insertText: "语音转文字测试"))
        XCTAssertNil(shadow.commit(revised, canTrim: true))
        XCTAssertEqual(shadow.text, revised)
    }

    func testIncrementalAppendAndDuplicateNotification() {
        var shadow = DirectImeShadow()
        XCTAssertEqual(DirectImeShadow.diff(from: shadow.text, to: "你好"), .init(deleteCount: 0, insertText: "你好"))
        shadow.commit("你好", canTrim: true)

        // Duplicate textViewDidChange notification with unchanged text is a no-op.
        XCTAssertTrue(DirectImeShadow.diff(from: shadow.text, to: "你好").isEmpty)

        // Appending more text only emits the suffix.
        XCTAssertEqual(DirectImeShadow.diff(from: shadow.text, to: "你好世界"), .init(deleteCount: 0, insertText: "世界"))
        shadow.commit("你好世界", canTrim: true)
    }

    func testDeleteToEmptyAndStepwiseBackspace() {
        var shadow = DirectImeShadow()
        shadow.commit("测试", canTrim: true)

        XCTAssertEqual(DirectImeShadow.diff(from: shadow.text, to: "测"), .init(deleteCount: 1, insertText: ""))
        shadow.commit("测", canTrim: true)

        XCTAssertEqual(DirectImeShadow.diff(from: shadow.text, to: ""), .init(deleteCount: 1, insertText: ""))
        shadow.commit("", canTrim: true)
        XCTAssertEqual(shadow.text, "")
    }

    func testGraphemeClusterCountsSingleBackspaceForEmoji() {
        let old = "你好😀世界"
        let new = "你好🚀世界"
        // Common prefix "你好" (2), old suffix "😀世界" (3 grapheme clusters)
        let delta = DirectImeShadow.diff(from: old, to: new)
        XCTAssertEqual(delta, .init(deleteCount: 3, insertText: "🚀世界"))
    }

    func testTrimOnlyWhenExceedingMaxLengthAndCanTrim() {
        var shadow = DirectImeShadow()
        let atLimit = String(repeating: "a", count: DirectImeShadow.maxLength)
        XCTAssertNil(shadow.commit(atLimit, canTrim: true))
        XCTAssertEqual(shadow.text.count, DirectImeShadow.maxLength)

        let overLimit = atLimit + "Z"
        // Caret not at end: defer trim.
        XCTAssertNil(shadow.commit(overLimit, canTrim: false))
        XCTAssertEqual(shadow.text.count, DirectImeShadow.maxLength + 1)

        // Caret at end: trim head down to trimmedLength, preserving newest tail.
        let trimmed = shadow.commit(overLimit, canTrim: true)
        XCTAssertEqual(trimmed?.count, DirectImeShadow.trimmedLength)
        XCTAssertEqual(trimmed?.last, "Z")
        XCTAssertEqual(shadow.text, trimmed)
    }

    func testShouldResetAfterCommitDetectsNewlineCarriageReturnAndTab() {
        XCTAssertFalse(DirectImeShadow.shouldResetAfterCommit("普通文本 Hello 123"))
        XCTAssertTrue(DirectImeShadow.shouldResetAfterCommit("line1\nline2"))
        XCTAssertTrue(DirectImeShadow.shouldResetAfterCommit("line1\r\nline2"))
        XCTAssertTrue(DirectImeShadow.shouldResetAfterCommit("line1\r"))
        XCTAssertTrue(DirectImeShadow.shouldResetAfterCommit("col1\tcol2"))
    }

    func testResetClearsShadow() {
        var shadow = DirectImeShadow()
        shadow.commit("abc", canTrim: true)
        shadow.reset()
        XCTAssertEqual(shadow.text, "")
    }

    // MARK: - Real UIKit BackspaceTextView + Coordinator tests (iOS Simulator)

    private enum RemoteEvent: Equatable {
        case preedit(String)
        case cancelComposition
        case backspace(Int)
        case finalize(String)
        case emptyBackspace
        case modifierText(String)
    }

    @MainActor
    private func makeDirectHarness(
        modifierActive: @escaping () -> Bool = { false }
    ) -> (
        window: UIWindow,
        view: DraftTextField.BackspaceTextView,
        coordinator: DraftTextField.Coordinator,
        handle: DraftFieldHandle,
        events: () -> [RemoteEvent],
        clearEvents: () -> Void
    ) {
        var recorded: [RemoteEvent] = []
        var textStorage = ""
        var focused = true
        var composing = false
        let handle = DraftFieldHandle()
        let gen: UInt64 = 1

        let field = DraftTextField(
            placeholder: "Draft",
            directGeneration: gen,
            currentDirectGeneration: { gen },
            onDirectPreedit: { _, s in recorded.append(.preedit(s)) },
            onDirectCancelComposition: { _ in recorded.append(.cancelComposition) },
            onDirectBackspace: { _, n in
                recorded.append(.backspace(n))
                return true
            },
            onDirectFinalize: { _, s in
                recorded.append(.finalize(s))
                return true
            },
            text: Binding(get: { textStorage }, set: { textStorage = $0 }),
            isFocused: Binding(get: { focused }, set: { focused = $0 }),
            isComposing: Binding(get: { composing }, set: { composing = $0 }),
            modifierActive: modifierActive,
            onModifierText: { recorded.append(.modifierText($0)) },
            onEmptyBackspace: { recorded.append(.emptyBackspace) },
            onSubmit: {},
            handle: handle
        )

        let coordinator = field.makeCoordinator()
        let view = DraftTextField.BackspaceTextView(frame: CGRect(x: 0, y: 0, width: 200, height: 32))
        view.direct = true
        view.delegate = coordinator
        view.onEmptyBackspace = { [weak coordinator] in coordinator?.handleEmptyBackspace() }
        view.onLocalDeletion = { [weak coordinator] tv in coordinator?.textViewDidChange(tv) }
        view.onDirectResign = { [weak coordinator] in coordinator?.clearDirectShadowState() }
        handle.owner = view
        handle.resetDirectShadow = { [weak view, weak coordinator] in
            guard let view, let coordinator else { return }
            coordinator.resetDirectShadow(in: view)
        }

        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        window.addSubview(view)
        window.makeKeyAndVisible()
        _ = view.becomeFirstResponder()

        return (window, view, coordinator, handle, { recorded }, { recorded.removeAll() })
    }

    @MainActor
    func testUIKitWeChatVoiceRevisionPreservesContextAndEmitsMinimalRemoteEdits() {
        let h = makeDirectHarness()
        defer { _ = h.view.resignFirstResponder() }
        XCTAssertTrue(h.view.isFirstResponder)

        // 1. WeChat Input commits initial voice recognition text.
        let initial = "这是一条文字转语音，不对，语音转文字撤测试"
        h.view.insertText(initial)
        // Shadow stays in UITextView so UITextDocumentProxy.documentContextBeforeInput sees it.
        XCTAssertEqual(h.view.text, initial)
        XCTAssertEqual(h.events(), [.finalize(initial)])

        // 2. WeChat Input AI revision deletes 17 chars and inserts revised tail.
        h.clearEvents()
        for _ in 0..<17 {
            h.view.deleteBackward()
        }
        h.view.insertText("语音转文字测试")

        let backspaces = h.events().reduce(0) { acc, e in
            if case .backspace(let n) = e { return acc + n }
            return acc
        }
        let finalized = h.events().compactMap { e -> String? in
            if case .finalize(let s) = e { return s }
            return nil
        }.joined()

        XCTAssertEqual(backspaces, 17)
        XCTAssertEqual(finalized, "语音转文字测试")
        XCTAssertEqual(h.view.text, "这是一条语音转文字测试")

        // 3. Replaying the remote events on a simulated remote text buffer yields the exact revised text.
        var remote = initial
        remote.removeLast(backspaces)
        remote.append(finalized)
        XCTAssertEqual(remote, "这是一条语音转文字测试")
    }

    @MainActor
    func testUIKitDirectModeDisablesUndoAndSelectionEditActions() {
        let h = makeDirectHarness()
        defer { _ = h.view.resignFirstResponder() }

        XCTAssertNil(h.view.undoManager)
        XCTAssertFalse(h.view.canPerformAction(#selector(UIResponderStandardEditActions.cut(_:)), withSender: nil))
        XCTAssertFalse(h.view.canPerformAction(#selector(UIResponderStandardEditActions.copy(_:)), withSender: nil))
        XCTAssertFalse(h.view.canPerformAction(#selector(UIResponderStandardEditActions.select(_:)), withSender: nil))
        XCTAssertFalse(h.view.canPerformAction(#selector(UIResponderStandardEditActions.selectAll(_:)), withSender: nil))
    }

    @MainActor
    func testUIKitResetDirectShadowClearsLocalTextWithoutSendingRemoteBackspaces() {
        let h = makeDirectHarness()
        defer { _ = h.view.resignFirstResponder() }

        h.view.insertText("你好世界")
        h.clearEvents()

        h.handle.resetDirectShadow?()
        XCTAssertEqual(h.view.text, "")
        XCTAssertEqual(h.events(), [])

        // Subsequent backspace on now-empty view still forwards empty backspace to remote host.
        h.view.deleteBackward()
        XCTAssertEqual(h.events(), [.emptyBackspace])
    }

    @MainActor
    func testUIKitPinyinCompositionCancelOnNonEmptyShadowEmitsCancelComposition() {
        let h = makeDirectHarness()
        defer { _ = h.view.resignFirstResponder() }

        h.view.insertText("前缀")
        h.clearEvents()

        // Start Pinyin marked text at end of non-empty shadow.
        h.view.setMarkedText("nihao", selectedRange: NSRange(location: 5, length: 0))
        XCTAssertEqual(h.events(), [.preedit("nihao")])
        h.clearEvents()

        // Cancel marked text back to the existing shadow.
        h.view.setMarkedText("", selectedRange: NSRange(location: 0, length: 0))
        h.view.unmarkText()
        XCTAssertTrue(h.events().contains(.cancelComposition))
        XCTAssertFalse(h.events().contains { if case .backspace = $0 { return true }; return false })
        XCTAssertEqual(h.view.text, "前缀")
    }
}
