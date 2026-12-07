import XCTest

final class AutoMouseLockPolicyTests: XCTestCase {
    func testEngagesWhenCursorHidesAndReleasesWhenVisible() {
        var policy = AutoMouseLockPolicy()
        XCTAssertEqual(policy.onCursorVisibilityChanged(cursorVisible: false, isLocked: false), .engageAuto)
        policy.noteLockStarted(automatic: true)
        XCTAssertTrue(policy.isAutoLocked)
        XCTAssertEqual(policy.onCursorVisibilityChanged(cursorVisible: true, isLocked: true), .releaseAuto)
        XCTAssertFalse(policy.isAutoLocked)
    }

    func testUserUnlockSuppressesUntilCursorReappears() {
        var policy = AutoMouseLockPolicy()
        policy.noteLockStarted(automatic: true)
        policy.noteLockFinished(userInitiated: true, cursorVisible: false)
        XCTAssertTrue(policy.isAutoSuppressed)
        XCTAssertEqual(policy.onCursorVisibilityChanged(cursorVisible: false, isLocked: false), .none)
        XCTAssertEqual(policy.onCursorVisibilityChanged(cursorVisible: true, isLocked: false), .none)
        XCTAssertFalse(policy.isAutoSuppressed)
        XCTAssertEqual(policy.onCursorVisibilityChanged(cursorVisible: false, isLocked: false), .engageAuto)
    }

    func testSystemInterruptionDoesNotSuppressAutoLock() {
        var policy = AutoMouseLockPolicy()
        policy.noteLockStarted(automatic: true)
        policy.noteLockFinished(userInitiated: false, cursorVisible: false)
        XCTAssertFalse(policy.isAutoSuppressed)
        XCTAssertEqual(policy.onCursorVisibilityChanged(cursorVisible: false, isLocked: false), .engageAuto)
    }

    func testManualLockIsNotAutoReleasedWhenCursorBecomesVisible() {
        var policy = AutoMouseLockPolicy()
        policy.noteLockStarted(automatic: false)
        XCTAssertEqual(policy.onCursorVisibilityChanged(cursorVisible: true, isLocked: true), .none)
    }

    func testResetClearsSuppressionForNewSession() {
        var policy = AutoMouseLockPolicy()
        policy.noteLockFinished(userInitiated: true, cursorVisible: false)
        XCTAssertTrue(policy.isAutoSuppressed)
        policy.resetForNewSession()
        XCTAssertFalse(policy.isAutoSuppressed)
        XCTAssertFalse(policy.isAutoLocked)
    }
}
