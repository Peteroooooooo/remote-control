/// Decoder-side recovery state. A keyframe can be accepted by the decoder queue before
/// it reaches the display queue; a display-side drop from an older chain must not undo it.
struct VideoRecoveryGate {
    private(set) var keyEpoch: UInt64 = 0
    private(set) var waitingForKeyframe = true
    private(set) var lastRequestAt: Double?

    mutating func acceptKeyframe() {
        keyEpoch &+= 1
        waitingForKeyframe = false
        lastRequestAt = nil
    }

    /// Starts the retry clock even when the host has not sent any frames yet.
    mutating func ensureRequested(now: Double) -> Bool {
        guard waitingForKeyframe, lastRequestAt == nil else { return false }
        lastRequestAt = now
        return true
    }

    /// Returns true when this broken chain needs an immediate request.
    mutating func loseFrame(after epoch: UInt64? = nil, now: Double) -> Bool {
        if let epoch, epoch != keyEpoch { return false }
        waitingForKeyframe = true
        return ensureRequested(now: now)
    }

    mutating func retryIfDue(now: Double, interval: Double) -> Bool {
        guard waitingForKeyframe, let lastRequestAt, now - lastRequestAt >= interval else { return false }
        self.lastRequestAt = now
        return true
    }
}
