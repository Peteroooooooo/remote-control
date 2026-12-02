import CoreGraphics
import Foundation

let gestureLongPressMs: Int64 = 350
let trackpadDoubleTapWindowMs: Int64 = 190
let trackpadDoubleTapLiftMaxMs: Int64 = 260
let twoFingerTapMaxMs: Int64 = 270
let threeFingerTapMaxMs: Int64 = 280

enum PadGesture {
    case pending, trackpadMove, tapDragArmed, dragging, longPressed
    case twoPending, twoPinchLocal, twoScroll, threePending, done
}

enum DirectGesture {
    case pending, drag, hold, twoPending, twoPinch, twoScroll, three, done
}

protocol TrackpadCallbacks: AnyObject {
    func currentCursor() -> CGPoint
    func syncCursorForGestureStart()
    func sendMouseMove(nx: CGFloat, ny: CGFloat)
    func sendMouseButton(button: Int, down: Bool)
    func applyTrackpadDelta(dx: CGFloat, dy: CGFloat, dtMs: CGFloat, forceSend: Bool)
    func onLocalPinchPan(centroid: CGPoint, prevCentroid: CGPoint?, span: CGFloat, prevSpan: CGFloat)
    func sendWheel(delta: Int, horizontal: Bool)
    func onTapDragArmedHaptic()
    func onLongPressRightBuzz()
    func onRightClickHaptic()
    func onThreeFingerHaptic()
    func onRippleAtCursor(isRight: Bool)
    func onReleaseModifiers()
    func onToggleKeyboard()
    func schedulePendingTapFlush(token: Int64, delayMs: Int64)
    func cancelPendingTapFlush()
}

/// Pure laptop Precision Touchpad state machine.
/// - A single tap waits for `doubleTapWindowMs` so a quick second tap-and-hold starts a
///   single-button drag without sending WM_LBUTTONDBLCLK (which can maximize a window or open a file).
/// - Lifting the second tap quickly within `dragMicroSlopPx` completes a double-click on lift.
/// - A single-finger long press (`longPressTimeoutMs`) right-clicks on lift and never starts a drag.
/// - A two-finger tap also right-clicks. The cursor stays in place on lift.
/// - A parallel two-finger drag scrolls naturally on both axes, even when zoomed in.
/// - A two-finger pinch zooms and pans the canvas, including on virtual displays.
/// - A three-finger tap toggles the keyboard bar.
final class TrackpadGestureController {
    private let touchSlop: CGFloat
    private let dragMicroSlopPx: CGFloat
    private let doubleTapMaxDistPx: CGFloat
    private unowned let callbacks: TrackpadCallbacks
    private let densityScale: CGFloat
    private let longPressTimeoutMs: Int64
    private let doubleTapWindowMs: Int64
    private let doubleTapLiftMaxMs: Int64
    private let twoFingerTapLimitMs: Int64
    private let threeFingerTapLimitMs: Int64

    private struct PendingTap {
        let token: Int64
        let upMs: Int64
        let upPos: CGPoint
        let cursor: CGPoint
    }

    private var nextTapToken: Int64 = 0
    private var pendingTap: PendingTap?
    private(set) var mode: PadGesture = .done
    private(set) var leftButtonDown = false

    private var startPos = CGPoint.zero
    private var downTime: Int64 = 0
    private var prevSinglePos = CGPoint.zero
    private var prevMoveMs: Int64 = 0

    private var multiDownMs: Int64 = 0
    private var multiStartCentroid = CGPoint.zero
    private var multiStartSpan: CGFloat = 0
    private var prevCentroid: CGPoint?
    private var prevPinchSpan: CGFloat = 0
    private let scrollEmitter: TwoFingerScrollEmitter

    init(
        touchSlop: CGFloat,
        dragMicroSlopPx: CGFloat,
        doubleTapMaxDistPx: CGFloat,
        pinchSlopPx _: CGFloat,
        callbacks: TrackpadCallbacks,
        densityScale: CGFloat = 1,
        longPressTimeoutMs: Int64 = gestureLongPressMs,
        doubleTapWindowMs: Int64 = trackpadDoubleTapWindowMs,
        doubleTapLiftMaxMs: Int64 = trackpadDoubleTapLiftMaxMs,
        twoFingerTapMaxMs twoFingerTapLimitMs: Int64 = twoFingerTapMaxMs,
        threeFingerTapMaxMs threeFingerTapLimitMs: Int64 = threeFingerTapMaxMs
    ) {
        self.touchSlop = touchSlop
        self.dragMicroSlopPx = dragMicroSlopPx
        self.doubleTapMaxDistPx = doubleTapMaxDistPx
        self.callbacks = callbacks
        self.densityScale = densityScale
        self.longPressTimeoutMs = longPressTimeoutMs
        self.doubleTapWindowMs = doubleTapWindowMs
        self.doubleTapLiftMaxMs = doubleTapLiftMaxMs
        self.twoFingerTapLimitMs = twoFingerTapLimitMs
        self.threeFingerTapLimitMs = threeFingerTapLimitMs
        scrollEmitter = TwoFingerScrollEmitter(densityScale: densityScale)
    }

    func hasPendingTap() -> Bool {
        pendingTap != nil
    }

    /// Remaining milliseconds until the single-finger long press fires, or nil if no timer applies.
    func longPressRemainingMs(nowMs: Int64) -> Int64? {
        guard mode == .pending else { return nil }
        return max(longPressTimeoutMs &- (nowMs &- downTime), 1)
    }

    func flushPendingTap() {
        guard let tap = pendingTap else { return }
        pendingTap = nil
        callbacks.cancelPendingTapFlush()
        callbacks.sendMouseMove(nx: tap.cursor.x, ny: tap.cursor.y)
        callbacks.sendMouseButton(button: 0, down: true)
        callbacks.sendMouseButton(button: 0, down: false)
        callbacks.onReleaseModifiers()
    }

    func cancelPendingTap() {
        if pendingTap != nil {
            pendingTap = nil
            callbacks.cancelPendingTapFlush()
        }
    }

    func onPendingTapTimeout(token: Int64) {
        if pendingTap?.token == token {
            flushPendingTap()
        }
    }

    func onFirstDown(pos: CGPoint, nowMs: Int64) {
        startPos = pos
        downTime = nowMs
        prevSinglePos = pos
        prevMoveMs = nowMs
        leftButtonDown = false
        prevCentroid = nil
        prevPinchSpan = 0
        scrollEmitter.reset()

        if let tap = pendingTap {
            let withinTime = (nowMs &- tap.upMs) <= doubleTapWindowMs
            let withinDist = distance(pos, tap.upPos) <= doubleTapMaxDistPx
            if withinTime && withinDist {
                // Consume the first tap and hold the button until the second tap drags or lifts.
                pendingTap = nil
                callbacks.cancelPendingTapFlush()
                callbacks.syncCursorForGestureStart()
                let cursor = callbacks.currentCursor()
                callbacks.sendMouseMove(nx: cursor.x, ny: cursor.y)
                callbacks.sendMouseButton(button: 0, down: true)
                leftButtonDown = true
                callbacks.onTapDragArmedHaptic()
                mode = .tapDragArmed
                return
            }
            flushPendingTap()
        }
        callbacks.syncCursorForGestureStart()
        mode = .pending
    }

    func onLongPressTimeout() {
        guard mode == .pending else { return }
        mode = .longPressed
        callbacks.onLongPressRightBuzz()
        callbacks.onRippleAtCursor(isRight: true)
    }

    /// Handles a pointer update with the positions of the fingers that are currently pressed.
    /// Returns `true` once all fingers have lifted and the gesture has finished.
    @discardableResult
    func onPointerUpdate(pressed: [CGPoint], nowMs: Int64) -> Bool {
        if pressed.isEmpty {
            finishOnAllUp(upMs: nowMs)
            return true
        }

        if pressed.count >= 3 {
            releaseLeftIfHeld()
            let centroid = centroidOf(pressed)
            if mode != .threePending && mode != .done {
                mode = .threePending
                multiDownMs = nowMs
                multiStartCentroid = centroid
            } else if mode == .threePending &&
                distance(centroid, multiStartCentroid) > CGFloat(Float(touchSlop) * 1.2) {
                mode = .done
            }
            return false
        }

        if pressed.count == 2 {
            releaseLeftIfHeld()
            let centroid = midpoint(pressed[0], pressed[1])
            let span = distance(pressed[0], pressed[1])
            switch mode {
            case .pending, .trackpadMove, .tapDragArmed, .dragging, .longPressed:
                mode = .twoPending
                multiDownMs = nowMs
                multiStartCentroid = centroid
                multiStartSpan = span
                prevCentroid = centroid
                prevPinchSpan = span
            case .twoPending:
                let spanDiff = abs(Float(span) - Float(multiStartSpan))
                let moveDist = Float(distance(centroid, multiStartCentroid))
                let twoDecisionSlop = max(Float(touchSlop), 12 * Float(densityScale))
                if spanDiff > twoDecisionSlop || moveDist > twoDecisionSlop {
                    let isPinch = spanDiff >= moveDist * 0.65 && spanDiff > Float(touchSlop)
                    if isPinch {
                        mode = .twoPinchLocal
                        callbacks.onLocalPinchPan(
                            centroid: centroid, prevCentroid: prevCentroid, span: span, prevSpan: prevPinchSpan
                        )
                    } else {
                        mode = .twoScroll
                        scrollEmitter.reset()
                        let delta = displacement(from: multiStartCentroid, to: centroid)
                        scrollEmitter.feed(dx: delta.x, dy: delta.y, sendWheel: { delta, horizontal in self.callbacks.sendWheel(delta: delta, horizontal: horizontal) })
                    }
                    prevCentroid = centroid
                    prevPinchSpan = span
                }
            case .twoPinchLocal:
                callbacks.onLocalPinchPan(
                    centroid: centroid, prevCentroid: prevCentroid, span: span, prevSpan: prevPinchSpan
                )
                prevCentroid = centroid
                prevPinchSpan = span
            case .twoScroll:
                if let prev = prevCentroid {
                    let delta = displacement(from: prev, to: centroid)
                    scrollEmitter.feed(dx: delta.x, dy: delta.y, sendWheel: { delta, horizontal in self.callbacks.sendWheel(delta: delta, horizontal: horizontal) })
                }
                prevCentroid = centroid
                prevPinchSpan = span
            case .threePending, .done:
                break
            }
            return false
        }

        let pos = pressed[0]
        switch mode {
        case .twoPending, .threePending:
            // Wait for the remaining finger to lift so the tap completes.
            break
        case .twoPinchLocal, .twoScroll:
            mode = .done
        case .done, .longPressed:
            break
        case .pending, .tapDragArmed:
            let armed = mode == .tapDragArmed
            let slop = armed ? dragMicroSlopPx : touchSlop
            if distance(pos, startPos) > slop {
                mode = armed ? .dragging : .trackpadMove
                prevSinglePos = pos
                prevMoveMs = nowMs
                let delta = displacement(from: startPos, to: pos)
                let dt = CGFloat(Float(max(nowMs &- downTime, 1)))
                callbacks.applyTrackpadDelta(dx: delta.x, dy: delta.y, dtMs: dt, forceSend: armed)
            }
        case .trackpadMove, .dragging:
            let delta = displacement(from: prevSinglePos, to: pos)
            let dt = CGFloat(Float(max(nowMs &- prevMoveMs, 1)))
            prevSinglePos = pos
            prevMoveMs = nowMs
            callbacks.applyTrackpadDelta(dx: delta.x, dy: delta.y, dtMs: dt, forceSend: false)
        }
        return false
    }

    private func finishOnAllUp(upMs: Int64) {
        switch mode {
        case .pending:
            let cursor = callbacks.currentCursor()
            nextTapToken &+= 1
            let token = nextTapToken
            pendingTap = PendingTap(token: token, upMs: upMs, upPos: startPos, cursor: cursor)
            callbacks.onRippleAtCursor(isRight: false)
            callbacks.schedulePendingTapFlush(token: token, delayMs: doubleTapWindowMs)
        case .trackpadMove:
            let cursor = callbacks.currentCursor()
            callbacks.sendMouseMove(nx: cursor.x, ny: cursor.y)
        case .tapDragArmed:
            releaseLeftIfHeld()
            if (upMs &- downTime) <= doubleTapLiftMaxMs {
                let cursor = callbacks.currentCursor()
                callbacks.onRippleAtCursor(isRight: false)
                callbacks.sendMouseMove(nx: cursor.x, ny: cursor.y)
                callbacks.sendMouseButton(button: 0, down: true)
                callbacks.sendMouseButton(button: 0, down: false)
            }
            callbacks.onReleaseModifiers()
        case .dragging:
            if leftButtonDown {
                let cursor = callbacks.currentCursor()
                callbacks.sendMouseMove(nx: cursor.x, ny: cursor.y)
                callbacks.sendMouseButton(button: 0, down: false)
                leftButtonDown = false
                callbacks.onReleaseModifiers()
            }
        case .longPressed:
            let cursor = callbacks.currentCursor()
            callbacks.sendMouseMove(nx: cursor.x, ny: cursor.y)
            callbacks.sendMouseButton(button: 1, down: true)
            callbacks.sendMouseButton(button: 1, down: false)
            callbacks.onReleaseModifiers()
        case .twoPending:
            if (upMs &- multiDownMs) <= twoFingerTapLimitMs {
                callbacks.onRightClickHaptic()
                callbacks.onRippleAtCursor(isRight: true)
                let cursor = callbacks.currentCursor()
                callbacks.sendMouseMove(nx: cursor.x, ny: cursor.y)
                callbacks.sendMouseButton(button: 1, down: true)
                callbacks.sendMouseButton(button: 1, down: false)
                callbacks.onReleaseModifiers()
            }
        case .threePending:
            if (upMs &- multiDownMs) <= threeFingerTapLimitMs {
                callbacks.onThreeFingerHaptic()
                callbacks.onToggleKeyboard()
            }
        case .twoPinchLocal, .twoScroll, .done:
            break
        }
        mode = .done
    }

    /// Called during cleanup (the Kotlin coroutine's `finally`) if a gesture is cancelled mid-gesture.
    func onGestureFinally() {
        releaseLeftIfHeld()
        mode = .done
    }

    private func releaseLeftIfHeld() {
        if leftButtonDown {
            callbacks.sendMouseButton(button: 0, down: false)
            leftButtonDown = false
        }
    }
}

protocol DirectCallbacks: AnyObject {
    func onMouseTo(pos: CGPoint)
    func sendMouseButton(button: Int, down: Bool)
    func onLocalPinchPan(centroid: CGPoint, prevCentroid: CGPoint?, span: CGFloat, prevSpan: CGFloat)
    func sendWheel(delta: Int, horizontal: Bool)
    func onDragStarted(pos: CGPoint)
    func onDragMoved(pos: CGPoint)
    func onDragEnded()
    func onHoldBuzz()
    func onThreeFingerHaptic()
    func onRipple(pos: CGPoint, isRight: Bool)
    func onReleaseModifiers()
    func onToggleKeyboard()
}

/// Pure Direct Touch state machine using mouse and wheel on any display.
/// - A single-finger tap (lift before 350 ms) left-clicks at the finger position.
/// - Moving past `touchSlop` immediately starts a left-button drag.
/// - Holding still for 350 ms right-clicks on lift and never switches to a drag.
/// - A two-finger tap right-clicks at the midpoint.
/// - A parallel two-finger drag scrolls naturally on both axes, even when zoomed in. On entry
///   the cursor moves once to the initial midpoint so Windows scrolls the pane under the fingers.
/// - A two-finger pinch zooms and pans the canvas.
/// - A three-finger tap toggles the keyboard bar.
final class DirectGestureController {
    private let touchSlop: CGFloat
    private unowned let callbacks: DirectCallbacks
    private let densityScale: CGFloat
    private let longPressTimeoutMs: Int64
    private let twoFingerTapLimitMs: Int64
    private let threeFingerTapLimitMs: Int64

    private(set) var mode: DirectGesture = .done
    private(set) var leftButtonDown = false

    private var startPos = CGPoint.zero
    private var downMs: Int64 = 0
    private var lastDragPos = CGPoint.zero
    private var multiDownMs: Int64 = 0
    private var multiStartCentroid = CGPoint.zero
    private var multiStartSpan: CGFloat = 0
    private var prevCentroid: CGPoint?
    private var prevSpan: CGFloat = 0
    private let scrollEmitter: TwoFingerScrollEmitter

    init(
        touchSlop: CGFloat,
        pinchSlopPx _: CGFloat,
        callbacks: DirectCallbacks,
        densityScale: CGFloat = 1,
        longPressTimeoutMs: Int64 = gestureLongPressMs,
        twoFingerTapMaxMs twoFingerTapLimitMs: Int64 = twoFingerTapMaxMs,
        threeFingerTapMaxMs threeFingerTapLimitMs: Int64 = threeFingerTapMaxMs
    ) {
        self.touchSlop = touchSlop
        self.callbacks = callbacks
        self.densityScale = densityScale
        self.longPressTimeoutMs = longPressTimeoutMs
        self.twoFingerTapLimitMs = twoFingerTapLimitMs
        self.threeFingerTapLimitMs = threeFingerTapLimitMs
        scrollEmitter = TwoFingerScrollEmitter(densityScale: densityScale)
    }

    func longPressRemainingMs(nowMs: Int64) -> Int64? {
        guard mode == .pending else { return nil }
        return max(longPressTimeoutMs &- (nowMs &- downMs), 1)
    }

    func onFirstDown(pos: CGPoint, nowMs: Int64) {
        startPos = pos
        downMs = nowMs
        lastDragPos = pos
        leftButtonDown = false
        prevCentroid = nil
        prevSpan = 0
        scrollEmitter.reset()
        mode = .pending
    }

    func onLongPressTimeout() {
        guard mode == .pending else { return }
        mode = .hold
        callbacks.onHoldBuzz()
        callbacks.onRipple(pos: startPos, isRight: true)
    }

    @discardableResult
    func onPointerUpdate(pressed: [CGPoint], nowMs: Int64) -> Bool {
        if pressed.isEmpty {
            finishOnAllUp(upMs: nowMs)
            return true
        }

        if pressed.count >= 3 {
            releaseDragIfHeld()
            let centroid = centroidOf(pressed)
            if mode != .three && mode != .done {
                mode = .three
                multiDownMs = nowMs
                multiStartCentroid = centroid
            } else if mode == .three &&
                distance(centroid, multiStartCentroid) > CGFloat(Float(touchSlop) * 1.2) {
                mode = .done
            }
            return false
        }

        if pressed.count == 2 {
            releaseDragIfHeld()
            let centroid = midpoint(pressed[0], pressed[1])
            let span = distance(pressed[0], pressed[1])
            switch mode {
            case .pending, .drag, .hold:
                mode = .twoPending
                multiDownMs = nowMs
                multiStartCentroid = centroid
                multiStartSpan = span
                prevCentroid = centroid
                prevSpan = span
            case .twoPending:
                let spanDiff = abs(Float(span) - Float(multiStartSpan))
                let moveDist = Float(distance(centroid, multiStartCentroid))
                let twoDecisionSlop = max(Float(touchSlop), 12 * Float(densityScale))
                if spanDiff > twoDecisionSlop || moveDist > twoDecisionSlop {
                    let isPinch = spanDiff >= moveDist * 0.65 && spanDiff > Float(touchSlop)
                    if isPinch {
                        mode = .twoPinch
                        callbacks.onLocalPinchPan(
                            centroid: centroid, prevCentroid: prevCentroid, span: span, prevSpan: prevSpan
                        )
                    } else {
                        mode = .twoScroll
                        scrollEmitter.reset()
                        callbacks.onMouseTo(pos: multiStartCentroid)
                        let delta = displacement(from: multiStartCentroid, to: centroid)
                        scrollEmitter.feed(dx: delta.x, dy: delta.y, sendWheel: { delta, horizontal in self.callbacks.sendWheel(delta: delta, horizontal: horizontal) })
                    }
                    prevCentroid = centroid
                    prevSpan = span
                }
            case .twoPinch:
                callbacks.onLocalPinchPan(
                    centroid: centroid, prevCentroid: prevCentroid, span: span, prevSpan: prevSpan
                )
                prevCentroid = centroid
                prevSpan = span
            case .twoScroll:
                if let prev = prevCentroid {
                    let delta = displacement(from: prev, to: centroid)
                    scrollEmitter.feed(dx: delta.x, dy: delta.y, sendWheel: { delta, horizontal in self.callbacks.sendWheel(delta: delta, horizontal: horizontal) })
                }
                prevCentroid = centroid
                prevSpan = span
            case .three, .done:
                break
            }
            return false
        }

        let pos = pressed[0]
        switch mode {
        case .pending:
            if distance(pos, startPos) > touchSlop {
                mode = .drag
                callbacks.onMouseTo(pos: startPos)
                callbacks.sendMouseButton(button: 0, down: true)
                leftButtonDown = true
                lastDragPos = pos
                callbacks.onMouseTo(pos: pos)
                callbacks.onDragStarted(pos: pos)
            }
        case .drag:
            if pos != lastDragPos {
                lastDragPos = pos
                callbacks.onMouseTo(pos: pos)
                callbacks.onDragMoved(pos: pos)
            }
        case .hold, .twoPending, .three, .done:
            break
        case .twoPinch, .twoScroll:
            mode = .done
        }
        return false
    }

    private func finishOnAllUp(upMs: Int64) {
        switch mode {
        case .pending:
            callbacks.onRipple(pos: startPos, isRight: false)
            callbacks.onMouseTo(pos: startPos)
            callbacks.sendMouseButton(button: 0, down: true)
            callbacks.sendMouseButton(button: 0, down: false)
            callbacks.onReleaseModifiers()
        case .drag:
            if leftButtonDown {
                callbacks.onMouseTo(pos: lastDragPos)
                callbacks.sendMouseButton(button: 0, down: false)
                leftButtonDown = false
                callbacks.onDragEnded()
                callbacks.onReleaseModifiers()
            }
        case .hold:
            callbacks.onMouseTo(pos: startPos)
            callbacks.sendMouseButton(button: 1, down: true)
            callbacks.sendMouseButton(button: 1, down: false)
            callbacks.onReleaseModifiers()
        case .twoPending:
            if (upMs &- multiDownMs) <= twoFingerTapLimitMs {
                callbacks.onHoldBuzz()
                callbacks.onRipple(pos: multiStartCentroid, isRight: true)
                callbacks.onMouseTo(pos: multiStartCentroid)
                callbacks.sendMouseButton(button: 1, down: true)
                callbacks.sendMouseButton(button: 1, down: false)
                callbacks.onReleaseModifiers()
            }
        case .three:
            if (upMs &- multiDownMs) <= threeFingerTapLimitMs {
                callbacks.onThreeFingerHaptic()
                callbacks.onToggleKeyboard()
            }
        case .twoPinch, .twoScroll, .done:
            break
        }
        mode = .done
    }

    func onGestureFinally() {
        releaseDragIfHeld()
        mode = .done
    }

    private func releaseDragIfHeld() {
        if leftButtonDown {
            callbacks.sendMouseButton(button: 0, down: false)
            leftButtonDown = false
            callbacks.onDragEnded()
        }
    }
}

// Keep Kotlin's single-precision intermediate results at gesture and integer emission thresholds.
private final class TwoFingerScrollEmitter {
    private let densityScale: CGFloat
    private var scrollAccumX: CGFloat = 0
    private var scrollAccumY: CGFloat = 0

    init(densityScale: CGFloat) {
        self.densityScale = densityScale
    }

    func reset() {
        scrollAccumX = 0
        scrollAccumY = 0
    }

    func feed(dx: CGFloat, dy: CGFloat, sendWheel: (Int, Bool) -> Void) {
        var effDx = Float(dx)
        var effDy = Float(dy)
        if abs(effDy) >= abs(effDx) * 1.5 {
            effDx = 0
        } else if abs(effDx) >= abs(effDy) * 1.5 {
            effDy = 0
        }
        let scale = max(Float(densityScale), 0.01)
        let unitsPerDp: Float = 4.5
        let unitsY = (effDy / scale) * unitsPerDp
        let unitsX = (-effDx / scale) * unitsPerDp
        scrollAccumY = CGFloat(Float(scrollAccumY) + unitsY)
        scrollAccumX = CGFloat(Float(scrollAccumX) + unitsX)
        if abs(scrollAccumY) >= 20 {
            let step = truncatedInt(Float(scrollAccumY))
            scrollAccumY = CGFloat(Float(scrollAccumY) - Float(step))
            sendWheel(step, false)
        }
        if abs(scrollAccumX) >= 20 {
            let step = truncatedInt(Float(scrollAccumX))
            scrollAccumX = CGFloat(Float(scrollAccumX) - Float(step))
            sendWheel(step, true)
        }
    }
}

// Float.toInt() truncates toward zero and saturates at Kotlin's 32-bit Int limits.
private func truncatedInt(_ value: Float) -> Int {
    if value.isNaN { return 0 }
    let bounded = min(max(Double(value), Double(Int32.min)), Double(Int32.max))
    return Int(bounded)
}

private func displacement(from start: CGPoint, to end: CGPoint) -> CGPoint {
    let dx = Float(end.x) - Float(start.x)
    let dy = Float(end.y) - Float(start.y)
    return CGPoint(x: CGFloat(dx), y: CGFloat(dy))
}

private func distance(_ a: CGPoint, _ b: CGPoint) -> CGFloat {
    let delta = displacement(from: b, to: a)
    return CGFloat(Float(hypot(delta.x, delta.y)))
}

private func midpoint(_ a: CGPoint, _ b: CGPoint) -> CGPoint {
    let x = (Float(a.x) + Float(b.x)) * 0.5
    let y = (Float(a.y) + Float(b.y)) * 0.5
    return CGPoint(x: CGFloat(x), y: CGFloat(y))
}

private func centroidOf(_ points: [CGPoint]) -> CGPoint {
    var x: Float = 0
    var y: Float = 0
    for point in points {
        x += Float(point.x)
        y += Float(point.y)
    }
    let count = Float(points.count)
    return CGPoint(x: CGFloat(x / count), y: CGFloat(y / count))
}
