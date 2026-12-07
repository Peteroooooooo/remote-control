import XCTest

final class RelativeMouseMotionTests: XCTestCase {
    func testPreservesSubUnitDeltas() {
        var motion = RelativeMouseMotion()
        XCTAssertEqual(motion.consume(dx: 0.4, dy: 0.4).x, 0)
        XCTAssertEqual(motion.consume(dx: 0.6, dy: 0.6).x, 1)
        XCTAssertEqual(motion.consume(dx: 0, dy: 0.2).y, 0)
        XCTAssertEqual(motion.consume(dx: 0, dy: 0.8).y, -1)
    }

    func testInvertsMouseYAxisForWindows() {
        var motion = RelativeMouseMotion()
        XCTAssertEqual(motion.consume(dx: 2, dy: -3).x, 2)
        XCTAssertEqual(motion.consume(dx: 0, dy: -3).y, 3)
    }

    func testWheelUsesIPadAxesAndWindowsNotches() {
        var wheel = RelativeMouseMotion()
        let up = wheel.wheel(first: -1, second: 0)
        XCTAssertEqual(up.horizontal, 0)
        XCTAssertEqual(up.vertical, 120)
        let right = wheel.wheel(first: 0, second: 1)
        XCTAssertEqual(right.horizontal, 120)
        XCTAssertEqual(right.vertical, 0)
    }

    func testClampsToWireRange() {
        var motion = RelativeMouseMotion()
        let step = motion.consume(dx: .greatestFiniteMagnitude, dy: .greatestFiniteMagnitude)
        XCTAssertEqual(step.x, Int(Int16.max))
        XCTAssertEqual(step.y, Int(Int16.min))
    }

    func testRejectsNonFiniteDeltasAndPreservesRemainder() {
        var motion = RelativeMouseMotion()
        XCTAssertEqual(motion.consume(dx: 0.6, dy: -0.6).x, 0)
        XCTAssertEqual(motion.consume(dx: .nan, dy: .infinity).x, 0)
        let next = motion.consume(dx: 0.5, dy: -0.5)
        XCTAssertEqual(next.x, 1)
        XCTAssertEqual(next.y, 1)
    }

    func testNegativeSubUnitAccumulationAndWheelClamping() {
        var motion = RelativeMouseMotion()
        XCTAssertEqual(motion.consume(dx: -0.4, dy: 0).x, 0)
        XCTAssertEqual(motion.consume(dx: -0.6, dy: 0).x, -1)

        var wheel = RelativeMouseMotion()
        let extreme = wheel.wheel(first: -.greatestFiniteMagnitude, second: .greatestFiniteMagnitude)
        XCTAssertEqual(extreme.horizontal, Int(Int16.max))
        XCTAssertEqual(extreme.vertical, Int(Int16.max))
        let invalid = wheel.wheel(first: .nan, second: .infinity)
        XCTAssertEqual(invalid.horizontal, 0)
        XCTAssertEqual(invalid.vertical, 0)
    }
}
