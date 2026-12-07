/// Pure, unit-testable policy for iPadOS automatic relative mouse lock.
struct AutoMouseLockPolicy: Sendable {
    private(set) var isAutoLocked = false
    private(set) var isAutoSuppressed = false

    enum Action: Equatable, Sendable {
        case none
        case engageAuto
        case releaseAuto
    }

    mutating func onCursorVisibilityChanged(cursorVisible: Bool, isLocked: Bool) -> Action {
        if cursorVisible {
            isAutoSuppressed = false
            if isAutoLocked && isLocked {
                isAutoLocked = false
                return .releaseAuto
            }
            return .none
        }
        if !isAutoSuppressed && !isLocked {
            return .engageAuto
        }
        return .none
    }

    mutating func noteLockStarted(automatic: Bool) {
        if !automatic {
            isAutoSuppressed = false
        }
        isAutoLocked = automatic
    }

    mutating func noteLockFinished(userInitiated: Bool, cursorVisible: Bool) {
        isAutoLocked = false
        if userInitiated && !cursorVisible {
            isAutoSuppressed = true
        }
    }

    mutating func resetForNewSession() {
        isAutoLocked = false
        isAutoSuppressed = false
    }
}
