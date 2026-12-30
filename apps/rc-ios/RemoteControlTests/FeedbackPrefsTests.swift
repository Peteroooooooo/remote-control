import Foundation
import XCTest

final class FeedbackPrefsTests: XCTestCase {
    func testDefaultsMatchExpectedValues() {
        let prefs = FeedbackPrefs()
        XCTAssertTrue(prefs.isDefault)
        XCTAssertTrue(prefs.trackpadRipple)
        XCTAssertTrue(prefs.trackpadHoldRing)
        XCTAssertEqual(prefs.trackpadHaptic, .light)
        XCTAssertTrue(prefs.directRipple)
        XCTAssertTrue(prefs.directHoldRing)
        XCTAssertEqual(prefs.nativeTouchHaptic, .light)
        XCTAssertFalse(prefs.hasHoldCueWarning())
        XCTAssertEqual(prefs.directHaptic, .light)
        XCTAssertEqual(prefs.keyboardWheelHaptic, .light)
        XCTAssertEqual(prefs.uiHaptic, .light)
        XCTAssertTrue(prefs.showScrollWheel)
        XCTAssertTrue(prefs.showPanWheel)
        XCTAssertTrue(prefs.threeFingerAutoIme)
        XCTAssertTrue(prefs.tapTextAutoIme)
    }

    func testHapticLevelCyclesLinearly() {
        XCTAssertEqual(HapticLevel.off.next(), .light)
        XCTAssertEqual(HapticLevel.light.next(), .medium)
        XCTAssertEqual(HapticLevel.medium.next(), .strong)
        XCTAssertEqual(HapticLevel.strong.next(), .off)
    }

    func testCodableRoundTripAndIsDefault() throws {
        var prefs = FeedbackPrefs()
        prefs.trackpadRipple = false
        prefs.trackpadHaptic = .strong
        prefs.directHaptic = .off
        prefs.keyboardWheelHaptic = .medium
        prefs.uiHaptic = .strong
        prefs.showScrollWheel = false
        prefs.showPanWheel = false
        prefs.threeFingerAutoIme = false
        prefs.trackpadHoldRing = false
        prefs.directHoldRing = false
        prefs.nativeTouchHaptic = .strong
        prefs.tapTextAutoIme = false
        XCTAssertFalse(prefs.isDefault)

        let data = try JSONEncoder().encode(prefs)
        let decoded = try JSONDecoder().decode(FeedbackPrefs.self, from: data)
        XCTAssertEqual(decoded, prefs)
        XCTAssertFalse(decoded.isDefault)
    }

    func testWarningRequiresBothHoldCuesOffInTheSameMode() {
        var prefs = FeedbackPrefs(trackpadHoldRing: false, directHaptic: .off)
        XCTAssertFalse(prefs.hasHoldCueWarning())
        prefs.trackpadHaptic = .off
        XCTAssertTrue(prefs.hasHoldCueWarning())
        prefs.trackpadHoldRing = true
        XCTAssertFalse(prefs.hasHoldCueWarning())
        prefs.directHoldRing = false
        XCTAssertTrue(prefs.hasHoldCueWarning())
    }

    func testLegacyExplicitFalseThreeFingerSettingSurvivesNewDefaults() throws {
        let prefs = try JSONDecoder().decode(FeedbackPrefs.self, from: Data(#"{"threeFingerAutoIme":false}"#.utf8))
        XCTAssertFalse(prefs.threeFingerAutoIme)
        XCTAssertTrue(prefs.trackpadHoldRing)
        XCTAssertTrue(prefs.directHoldRing)
        XCTAssertEqual(prefs.nativeTouchHaptic, .light)
    }

    // Inheritance, persistence and device isolation run against the real Store in
    // rc_mobile::store::mobile_prefs::tests::ios_upgrade_keeps_sparse_overrides_and_reset_never_reimports.
    func testDeviceOverridesAndGlobalDefaultsReachMigrationWithoutLeakingAcrossComputers() throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let a = String(repeating: "a", count: 64), b = String(repeating: "b", count: 64)
        defaults.set(60, forKey: "quality_fps")
        defaults.set(true, forKey: "relay_only")
        defaults.set(true, forKey: "relay_tcp")
        defaults.set(true, forKey: "quality_yuv444")
        defaults.set(90, forKey: "device.\(a).quality_fps")
        defaults.set(true, forKey: "device.\(a).quality_yuv444")
        defaults.set(false, forKey: "device.\(a).relay_only")
        defaults.set(false, forKey: "device.\(a).relay_tcp")
        defaults.set(0, forKey: "device.\(b).quality_mbps")
        defaults.set("private", forKey: "device.\(a).unrelated")
        let req = LegacyMobilePrefs.request(defaults)
        XCTAssertEqual(req["source"] as? String, "ios")
        XCTAssertEqual(req["peers"] as? [String], [a, b])
        let buckets = try XCTUnwrap(req["values"] as? [String: [String: Any]])
        let v = try XCTUnwrap(buckets["UserDefaults"])
        XCTAssertEqual(v.count, 7)
        XCTAssertNil(v["quality_yuv444"])
        XCTAssertEqual(v["quality_fps"] as? Int, 60)
        XCTAssertEqual(v["relay_only"] as? Bool, true)
        XCTAssertEqual(v["relay_tcp"] as? Bool, true)
        XCTAssertEqual(v["device.\(a).relay_only"] as? Bool, false)
        XCTAssertEqual(v["device.\(a).relay_tcp"] as? Bool, false)
        XCTAssertEqual(v["device.\(b).quality_mbps"] as? Int, 0)
        XCTAssertNil(v["device.\(b).quality_fps"])
        XCTAssertNil(v["device.\(b).relay_only"])
        XCTAssertNil(v["device.\(b).relay_tcp"])
        XCTAssertNil(v["device.\(a).unrelated"])
        XCTAssertNil(v["device.\(a).quality_yuv444"])
        let q = QualityPrefs(fpsPreset: try XCTUnwrap(v["device.\(a).quality_fps"] as? Int))
        XCTAssertEqual(q, QualityPrefs(fpsPreset: 90))
        XCTAssertEqual(q.hostRequest.fps, 90)
    }

    func testDecodeEmptyJsonFallsBackToDefaults() throws {
        let decoded = try JSONDecoder().decode(FeedbackPrefs.self, from: Data("{}".utf8))
        XCTAssertEqual(decoded, .defaults)
        XCTAssertTrue(decoded.isDefault)
    }
}
