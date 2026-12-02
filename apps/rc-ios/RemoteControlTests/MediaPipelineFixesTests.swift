import XCTest

final class MediaPipelineFixesTests: XCTestCase {
    func testStreamInfoStartsKeyframeRetryWithoutAnyFrames() {
        var recovery = VideoRecoveryGate()
        XCTAssertFalse(recovery.retryIfDue(now: 10, interval: 1.5))
        XCTAssertTrue(recovery.ensureRequested(now: 10))
        XCTAssertFalse(recovery.ensureRequested(now: 11))
        XCTAssertEqual(recovery.lastRequestAt, 10)
        XCTAssertFalse(recovery.retryIfDue(now: 11.49, interval: 1.5))
        XCTAssertTrue(recovery.retryIfDue(now: 11.5, interval: 1.5))
        XCTAssertTrue(recovery.retryIfDue(now: 13, interval: 1.5))
    }

    func testStreamInfoDoesNotRestartRetryAfterKeyframe() {
        var recovery = VideoRecoveryGate()
        XCTAssertTrue(recovery.ensureRequested(now: 10))
        recovery.acceptKeyframe()
        XCTAssertFalse(recovery.ensureRequested(now: 11))
        XCTAssertNil(recovery.lastRequestAt)
        XCTAssertFalse(recovery.retryIfDue(now: 20, interval: 1.5))
    }

    func testStreamInfoKeepsAnExistingLossRecoveryRequest() {
        var recovery = VideoRecoveryGate()
        XCTAssertTrue(recovery.loseFrame(now: 10))
        XCTAssertFalse(recovery.ensureRequested(now: 10.5))
        XCTAssertTrue(recovery.retryIfDue(now: 11.5, interval: 1.5))
    }
}
