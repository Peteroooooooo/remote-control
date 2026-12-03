import CoreGraphics
import Foundation
import XCTest

final class SessionIsolationRegressionTests: XCTestCase {
    private func monitor(_ id: String, index: Int) throws -> MonitorInfo {
        let data = try JSONSerialization.data(withJSONObject: ["id": id, "index": index])
        return try JSONDecoder().decode(MonitorInfo.self, from: data)
    }

    func testMonitorConfirmationFollowsIdentityNotReusedIndex() throws {
        var gate = MonitorSwitchGate()
        let requested = try monitor("screen-B", index: 1)
        gate.requestFreshConnection(requested)
        XCTAssertFalse(gate.awaitsFreshPicture)
        XCTAssertFalse(gate.confirmFreshDisplay(nil))
        XCTAssertFalse(gate.confirmFreshDisplay(try monitor("", index: 1)))
        XCTAssertFalse(gate.confirmFreshDisplay(try monitor("screen-A", index: 1)))
        XCTAssertTrue(gate.isPending)
        let renumbered = try monitor("screen-B", index: 2)
        XCTAssertTrue(gate.confirmFreshDisplay(renumbered))
        XCTAssertTrue(gate.awaitsFreshPicture)
        XCTAssertTrue(gate.isPending)
        gate.reset()
        XCTAssertFalse(gate.isPending)
        XCTAssertFalse(gate.awaitsFreshPicture)
    }

    func testFocusReportCanOnlyStartFreshConnection() throws {
        var gate = MonitorSwitchGate()
        let target = try monitor("screen-B", index: 1)
        gate.requestFocus(target)
        XCTAssertFalse(gate.canReconnectAfterFocus(try monitor("screen-A", index: 1)))
        XCTAssertTrue(gate.canReconnectAfterFocus(target))
        XCTAssertFalse(gate.confirmFreshDisplay(target))
        XCTAssertFalse(gate.awaitsFreshPicture)
        gate.requestFreshConnection(target)
        XCTAssertFalse(gate.canReconnectAfterFocus(target))
        XCTAssertTrue(gate.confirmFreshDisplay(target))
        XCTAssertTrue(gate.awaitsFreshPicture)
    }

    func testMuteCommandIsZeroAndLateSnapshotDoesNotUnmute() {
        var owner = LocalAudioVolume()
        var snapshot = SessionAudioState()
        snapshot.applyLocalVolume(43)
        let mute = owner.set(0, commit: true, in: snapshot)
        XCTAssertEqual(mute.commandVolume, 0)
        snapshot.hostVolume = 16
        let merged = owner.merge(snapshot, with: mute.state)
        XCTAssertFalse(merged.isAudible)
        XCTAssertEqual(merged.lastNonzeroVol, 43)
        XCTAssertEqual(merged.hostVolume, 16)
        XCTAssertTrue(LocalAudioVolume().merge(snapshot, with: merged).isAudible)
    }

    func testHardwareCtrlStaysDownWhenOneShotCtrlIsConsumed() {
        var keys = ModifierOwnership()
        XCTAssertEqual(keys.setHardwareModifier(Scan.ctrl, down: true), [.init(scan: Scan.ctrl, down: true)])
        XCTAssertTrue(keys.toggle(Scan.ctrl, nowMs: 1).isEmpty)
        XCTAssertTrue(keys.releaseArmed().isEmpty)
        XCTAssertTrue(keys.isHeld(Scan.ctrl))
        XCTAssertEqual(keys.setHardwareModifier(Scan.ctrl, down: false), [.init(scan: Scan.ctrl, down: false)])
    }

    func testDraftChunksPreserveUnicodeAtWireLimit() throws {
        let prefix = String(repeating: "中", count: Int(UInt16.max) / 3)
        XCTAssertEqual(try XCTUnwrap(DraftWireChunks.splitRun(prefix + "🙂")), [prefix, "🙂"])
        XCTAssertEqual(DraftWireChunks.segments("a\r\nb\tc"), [.text("a"), .key(Scan.enter), .text("b"), .key(Scan.tab), .text("c")])
    }

    func testMovingPinchCentroidMaintainsAnchor() {
        let size = CGSize(width: 1000, height: 800)
        let pan = ViewMapping.pinchPan(currentPan: .zero, scale: 2, newScale: 2.5,
                                       centroid: CGPoint(x: 600, y: 400), prevCentroid: CGPoint(x: 500, y: 400),
                                       container: size, stream: size)
        XCTAssertEqual(pan, CGPoint(x: 100, y: 0))
    }
}
