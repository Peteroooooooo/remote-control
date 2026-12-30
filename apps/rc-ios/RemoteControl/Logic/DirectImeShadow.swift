import Foundation

/// Bounded local tail of text already forwarded to the remote host in Direct IME (`Aa`) mode.
/// Keeping recent committed text in the hidden `UITextView` lets third-party iOS keyboards
/// (such as WeChat Input's AI voice revision) inspect `documentContextBeforeInput` and delete/replace
/// prior text, while LCP diffing translates each change into minimal remote Backspace + text events.
struct DirectImeShadow: Equatable {
    static let maxLength = 256
    static let trimmedLength = 128

    struct Delta: Equatable {
        let deleteCount: Int
        let insertText: String

        var isEmpty: Bool { deleteCount == 0 && insertText.isEmpty }
    }

    private(set) var text: String = ""

    static func diff(from old: String, to new: String) -> Delta {
        var oldIndex = old.startIndex
        var newIndex = new.startIndex
        while oldIndex < old.endIndex, newIndex < new.endIndex, old[oldIndex] == new[newIndex] {
            oldIndex = old.index(after: oldIndex)
            newIndex = new.index(after: newIndex)
        }
        let deleteCount = old.distance(from: oldIndex, to: old.endIndex)
        let insertText = String(new[newIndex...])
        return Delta(deleteCount: deleteCount, insertText: insertText)
    }

    /// Commits containing CR, LF, or Tab may move focus or submit/break lines on the host,
    /// so the local shadow is no longer a reliable mirror of the remote caret context.
    static func shouldResetAfterCommit(_ inserted: String) -> Bool {
        inserted.unicodeScalars.contains { $0 == "\r" || $0 == "\n" || $0 == "\t" }
    }

    /// Updates the shadow to `newText`. When `canTrim` is true and the shadow exceeds `maxLength`,
    /// drops the oldest prefix down to `trimmedLength` characters and returns the trimmed string
    /// so the caller can sync `UITextView.text` without emitting remote deletes.
    @discardableResult
    mutating func commit(_ newText: String, canTrim: Bool) -> String? {
        text = newText
        guard canTrim, text.count > Self.maxLength else { return nil }
        text = String(text.suffix(Self.trimmedLength))
        return text
    }

    mutating func reset() {
        text = ""
    }
}
