package com.rc.android.ui

import androidx.compose.ui.geometry.Offset
import com.rc.android.model.TRACKPAD_SENSITIVITY_MAX
import com.rc.android.model.TRACKPAD_SENSITIVITY_MIN
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TouchGestureLogicTest {

    private fun List<Offset>.at(ms: Long) = mapIndexed { i, p -> TouchPoint(i.toLong(), p, ms) }

    private fun TrackpadGestureController.onPointerUpdate(pressed: List<Offset>, nowMs: Long) =
        onTouchPoints(pressed.at(nowMs), nowMs)

    private fun DirectGestureController.onPointerUpdate(pressed: List<Offset>, nowMs: Long) =
        onTouchPoints(pressed.at(nowMs), nowMs)

    private class FakeTrackpadHost {
        var cursorX = 0.5f
        var cursorY = 0.5f
        val events = mutableListOf<String>()
        var scheduledToken: Long? = null
        var scheduledDelayMs: Long? = null
        var buzzCount = 0
        var longPressArmed = false
        var tapHapticCount = 0
        var tapDragHapticCount = 0
        var pinchPanCount = 0
        var keyboardToggleCount = 0
        val wheels = mutableListOf<Pair<Int, Boolean>>()
        val flings = mutableListOf<Pair<Float, Float>>()
        val deltaDts = mutableListOf<Float>()

        var braking = false
        var probe = false
        val callbacks = object : TrackpadCallbacks {
            override fun confirmedTapUp(nx: Float, ny: Float) {
                if (probe) events.add("imeUp") else sendMouseButton(0, false)
            }
            override fun onCancelScrollFling() = braking
            override fun currentCursor(): Pair<Float, Float> = cursorX to cursorY
            override fun sendMouseMove(nx: Float, ny: Float) {
                events.add("move(%.2f,%.2f)".format(nx, ny))
            }
            override fun sendMouseButton(button: Int, down: Boolean) {
                val b = if (button == 0) "L" else "R"
                events.add("$b:${if (down) "down" else "up"}")
            }
            override fun applyTrackpadDelta(dx: Float, dy: Float, dtMs: Float, forceSend: Boolean) {
                cursorX = (cursorX + dx / 1000f).coerceIn(0f, 1f)
                cursorY = (cursorY + dy / 1000f).coerceIn(0f, 1f)
                deltaDts.add(dtMs)
                events.add("delta(%.1f,%.1f,force=$forceSend)".format(dx, dy))
            }
            override fun onLocalPinchPan(centroid: Offset, prevCentroid: Offset, span: Float, prevSpan: Float, recenterCursor: Boolean) {
                assertFalse(recenterCursor)
                pinchPanCount++
            }
            override fun sendWheel(delta: Int, horizontal: Boolean) {
                wheels.add(delta to horizontal)
            }
            override fun onTwoFingerScrollFling(velocity: Float, horizontal: Boolean, carry: WheelCarry) {
                flings.add(if (horizontal) velocity to 0f else 0f to velocity)
            }
            override fun onTapHaptic() {
                tapHapticCount++
            }
            override fun onTapDragArmedHaptic() {
                tapDragHapticCount++
            }
            override fun onLongPressRightBuzz() {
                buzzCount++
            }
            override fun onLongPressArmed() {
                longPressArmed = true
            }
            override fun onLongPressCleared() {
                longPressArmed = false
            }
            override fun onRightClickHaptic() {
                events.add("rHaptic")
            }
            override fun onThreeFingerHaptic() {}
            override fun onRippleAtCursor(isRight: Boolean) {
                events.add(if (isRight) "rippleR" else "rippleL")
            }
            override fun onReleaseModifiers() {
                events.add("relMod")
            }
            override fun onToggleKeyboard() {
                keyboardToggleCount++
            }
            override fun schedulePendingTapFlush(token: Long, delayMs: Long) {
                scheduledToken = token
                scheduledDelayMs = delayMs
            }
            override fun cancelPendingTapFlush() {
                scheduledToken = null
                scheduledDelayMs = null
            }
        }

        fun newController(
            touchSlop: Float = 24f,
            densityScale: Float = 1f,
            pinchSlopPx: Float = 0f,
        ): TrackpadGestureController = TrackpadGestureController(
            touchSlop = touchSlop,
            dragMicroSlopPx = 18f,
            doubleTapMaxDistPx = 120f,
            pinchSlopPx = pinchSlopPx,
            callbacks = callbacks,
            densityScale = densityScale,
        )
    }

    private class FakeDirectHost {
        val events = mutableListOf<String>()
        var holdArmed = false
        var dragActive = false
        var tapHapticCount = 0
        var tapDragHapticCount = 0
        var dragHapticCount = 0
        var buzzCount = 0
        var pinchPanCount = 0
        var keyboardToggleCount = 0
        val panDeltas = mutableListOf<Pair<Float, Float>>()
        val wheels = mutableListOf<Pair<Int, Boolean>>()
        val flings = mutableListOf<Pair<Float, Float>>()
        var scheduledToken: Long? = null
        var scheduledDelayMs: Long? = null

        var braking = false
        var probe = false
        var zoom = 1f
        var pinchEnds = 0
        val pinchSpans = mutableListOf<Pair<Float, Float>>()
        val panFlings = mutableListOf<Offset>()
        var flingCarry: WheelCarry? = null
        val callbacks = object : DirectCallbacks {
            override fun confirmedTapUp(pos: Offset) {
                if (probe) events.add("imeUp") else sendMouseButton(0, false)
            }
            override fun onCancelScrollFling() = braking
            override fun zoomScale() = zoom
            override fun onPanFling(velocity: Offset) { panFlings.add(velocity) }
            override fun onPinchEnded() { pinchEnds++ }
            override fun onMouseTo(pos: Offset) {
                events.add("to(${pos.x.toInt()},${pos.y.toInt()})")
            }
            override fun sendMouseButton(button: Int, down: Boolean) {
                val b = if (button == 0) "L" else "R"
                events.add("$b:${if (down) "down" else "up"}")
            }
            override fun onLocalPan(dx: Float, dy: Float) {
                panDeltas.add(dx to dy)
            }
            override fun onLocalPinchPan(centroid: Offset, prevCentroid: Offset, span: Float, prevSpan: Float, recenterCursor: Boolean) {
                assertFalse(recenterCursor)
                pinchPanCount++
                pinchSpans.add(prevSpan to span)
            }
            override fun sendWheel(delta: Int, horizontal: Boolean) {
                wheels.add(delta to horizontal)
                events.add("wheel($delta,${if (horizontal) "H" else "V"})")
            }
            override fun onTwoFingerScrollFling(velocity: Float, horizontal: Boolean, carry: WheelCarry) {
                flingCarry = carry
                flings.add(if (horizontal) velocity to 0f else 0f to velocity)
            }
            override fun onHoldArmed(pos: Offset) {
                holdArmed = true
            }
            override fun onHoldCleared() {
                holdArmed = false
            }
            override fun onTapHaptic() {
                tapHapticCount++
            }
            override fun onTapDragArmedHaptic() {
                tapDragHapticCount++
            }
            override fun onDragHaptic() {
                dragHapticCount++
            }
            override fun onDragStarted(pos: Offset) {
                dragActive = true
                events.add("dragStart")
            }
            override fun onDragMoved(pos: Offset) {
                events.add("dragMove")
            }
            override fun onDragEnded() {
                dragActive = false
                events.add("dragEnd")
            }
            override fun onHoldBuzz() {
                buzzCount++
            }
            override fun onThreeFingerHaptic() {}
            override fun onRipple(pos: Offset, isRight: Boolean) {
                events.add(if (isRight) "rippleR" else "rippleL")
            }
            override fun onReleaseModifiers() {
                events.add("relMod")
            }
            override fun onToggleKeyboard() {
                keyboardToggleCount++
            }
            override fun schedulePendingTapFlush(token: Long, delayMs: Long) {
                scheduledToken = token
                scheduledDelayMs = delayMs
            }
            override fun cancelPendingTapFlush() {
                scheduledToken = null
                scheduledDelayMs = null
            }
        }

        fun newController(
            touchSlop: Float = 24f,
            densityScale: Float = 1f,
            pinchSlopPx: Float = 0f,
            longPressTimeoutMs: Long = DIRECT_LONG_PRESS_MS,
        ): DirectGestureController = DirectGestureController(
            touchSlop = touchSlop,
            pinchSlopPx = pinchSlopPx,
            callbacks = callbacks,
            densityScale = densityScale,
            longPressTimeoutMs = longPressTimeoutMs,
        )
    }

    @Test
    fun trackpadMoveGainScalesLinearlyAndClampsSensitivity() {
        val baseline = trackpadMoveGain(0.3f, 1f)
        assertEquals(baseline * 1.5f, trackpadMoveGain(0.3f, 1.5f), 1e-5f)
        assertEquals(
            baseline * TRACKPAD_SENSITIVITY_MIN,
            trackpadMoveGain(0.3f, TRACKPAD_SENSITIVITY_MIN / 2f),
            1e-5f,
        )
        assertEquals(
            baseline * TRACKPAD_SENSITIVITY_MAX,
            trackpadMoveGain(0.3f, 99f),
            1e-5f,
        )
        val slow = trackpadMoveGain(0.2f, 1f)
        assertEquals(slow * 0.78f, trackpadMoveGain(0.2f, 1f, hoverAssist = true), 1e-5f)
        assertEquals(
            1.25f,
            trackpadMoveGain(0.05f, 1.25f, hoverAssist = true, fixedSensitivity = true),
            0f,
        )
        assertEquals(
            1.25f,
            trackpadMoveGain(2.5f, 1.25f, hoverAssist = true, fixedSensitivity = true),
            0f,
        )
    }

    @Test
    fun threeFingerTapTogglesKeyboardOnceInBothModes() {
        val points = listOf(Offset(50f, 40f), Offset(90f, 50f), Offset(140f, 40f))
        val pad = FakeTrackpadHost()
        val direct = FakeDirectHost()
        val trackpad = pad.newController()
        val touch = direct.newController()
        trackpad.onFirstDown(points.first(), 10L)
        touch.onFirstDown(points.first(), 10L)
        trackpad.onPointerUpdate(points, 40L)
        touch.onPointerUpdate(points, 40L)
        trackpad.onPointerUpdate(emptyList(), 90L)
        touch.onPointerUpdate(emptyList(), 90L)
        assertEquals(1, pad.keyboardToggleCount)
        assertEquals(1, direct.keyboardToggleCount)
        assertTrue(pad.wheels.isEmpty() && direct.wheels.isEmpty())
    }

    @Test
    fun confirmedSinglesReplaceOnlyTheirOwnLeftUp() {
        val pad = FakeTrackpadHost().apply { probe = true }
        val p = pad.newController()
        p.onFirstDown(Offset.Zero, 100)
        p.onPointerUpdate(emptyList(), 130)
        assertTrue(pad.events.isEmpty())
        p.onPendingTapTimeout(pad.scheduledToken!!)
        assertEquals(listOf("rippleL", "move(0.50,0.50)", "L:down", "imeUp", "relMod"), pad.events)

        val direct = FakeDirectHost().apply { probe = true }
        val d = direct.newController()
        d.onFirstDown(Offset.Zero, 100)
        d.onPointerUpdate(emptyList(), 130)
        d.onPendingTapTimeout(direct.scheduledToken!!)
        assertEquals(1, direct.events.count { it == "imeUp" })
        assertFalse("L:up" in direct.events)
        d.onFirstDown(Offset(120f, 120f), 1000)
        d.onLongPressTimeout()
        d.onPointerUpdate(emptyList(), 1600)
        assertTrue("R:up" in direct.events)
        d.onFirstDown(Offset.Zero, 2000)
        d.onLongPressTimeout()
        d.onPointerUpdate(listOf(Offset(50f, 0f)), 2500)
        d.onPointerUpdate(emptyList(), 2600)
        assertFalse("L:up" in direct.events)
        assertEquals(1, direct.events.count { it == "imeUp" })
    }

    @Test
    fun trackpadSingleTapFlushesAfter180msWithDeferredRipple() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 140L))
        // Not sent yet — waiting for potential tap-2 (no premature ripple)
        assertTrue(host.events.isEmpty())
        assertTrue(ctrl.hasPendingTap())
        assertEquals(180L, TRACKPAD_DOUBLE_TAP_WINDOW_MS)
        assertEquals(TRACKPAD_DOUBLE_TAP_WINDOW_MS, host.scheduledDelayMs)

        ctrl.onPendingTapTimeout(host.scheduledToken!!)
        assertFalse(ctrl.hasPendingTap())
        assertEquals(listOf("rippleL", "move(0.50,0.50)", "L:down", "L:up", "relMod"), host.events)
    }

    @Test
    fun trackpadCancelPendingTapSuppressesClickAndRipple() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 140L))
        val token = host.scheduledToken!!
        assertTrue(ctrl.hasPendingTap())

        ctrl.cancelPendingTap()
        assertFalse(ctrl.hasPendingTap())
        assertNull(host.scheduledToken)
        ctrl.onPendingTapTimeout(token)
        assertTrue(host.events.isEmpty())
        assertEquals(0, host.tapHapticCount)
    }

    @Test
    fun trackpadFarTouchImmediatelyFlushesPendingTap() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        ctrl.onPointerUpdate(emptyList(), 140L)
        assertTrue(ctrl.hasPendingTap())
        assertTrue(host.events.isEmpty())

        // Touch down 300px away within window: flushes tap-1 immediately and starts a fresh Pending
        ctrl.onFirstDown(Offset(800f, 500f), 200L)
        assertFalse(ctrl.hasPendingTap())
        assertEquals(PadGesture.Pending, ctrl.mode)
        assertFalse(ctrl.leftButtonDown)
        assertEquals(listOf("rippleL", "move(0.50,0.50)", "L:down", "L:up", "relMod"), host.events)
    }

    @Test
    fun trackpadDoubleTapLiftFiresCleanDoubleClickOnLift() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        // Tap 1: down & up (held back without premature ripple)
        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        ctrl.onPointerUpdate(emptyList(), 140L)
        assertTrue(host.events.isEmpty())

        // Tap 2 down within 180ms: sends ONLY the 1st LeftDown (no double-click yet)
        ctrl.onFirstDown(Offset(506f, 502f), 240L)
        assertEquals(PadGesture.TapDragArmed, ctrl.mode)
        assertTrue(ctrl.leftButtonDown)
        assertNull(ctrl.longPressRemainingMs(240L))
        assertEquals(1, host.tapDragHapticCount)
        assertEquals(listOf("move(0.50,0.50)", "L:down"), host.events)

        // Tap 2 lifts quickly without moving past dragMicroSlopPx -> completes double-click ON LIFT
        assertTrue(ctrl.onPointerUpdate(emptyList(), 310L))
        assertFalse(ctrl.leftButtonDown)
        assertEquals(
            listOf(
                "move(0.50,0.50)",
                "L:down",
                "L:up",
                "rippleL",
                "move(0.50,0.50)",
                "L:down",
                "L:up",
                "relMod",
            ),
            host.events,
        )
    }

    @Test
    fun doubleClickLiftIncludesLiftDisplacement() {
        fun run(lift: Offset): FakeTrackpadHost {
            val host = FakeTrackpadHost()
            val ctrl = host.newController()
            ctrl.onFirstDown(Offset.Zero, 100, 7)
            ctrl.onPointerUpdate(emptyList(), 140)
            ctrl.onFirstDown(Offset.Zero, 200, 7)
            ctrl.onFingerLift(7, lift)
            ctrl.onPointerUpdate(emptyList(), 230)
            return host
        }
        val stationary = run(Offset.Zero)
        assertEquals(listOf("L:down", "L:up", "L:down", "L:up"), stationary.events.filter { it.startsWith("L:") })
        val moved = run(Offset(90f, 0f))
        assertEquals(listOf("L:down", "L:up"), moved.events.filter { it.startsWith("L:") })
    }
    @Test
    fun trackpadDoubleTapAndHoldDragNeverSendsDoubleClick() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        // Tap 1
        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        ctrl.onPointerUpdate(emptyList(), 140L)

        // Tap 2 down -> immediately holds LeftDown (single press, NO click 1 was ever sent)
        ctrl.onFirstDown(Offset(504f, 502f), 250L)
        assertEquals(PadGesture.TapDragArmed, ctrl.mode)
        assertTrue(ctrl.leftButtonDown)

        // Small wobble inside dragMicroSlopPx (18px) stays TapDragArmed
        ctrl.onPointerUpdate(listOf(Offset(510f, 502f)), 270L)
        assertEquals(PadGesture.TapDragArmed, ctrl.mode)

        // Move past 18px -> enters Dragging smoothly
        ctrl.onPointerUpdate(listOf(Offset(540f, 502f)), 300L)
        assertEquals(PadGesture.Dragging, ctrl.mode)
        ctrl.onPointerUpdate(listOf(Offset(620f, 520f)), 350L)

        // Lift -> releases LeftUp only (ZERO double-click!)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 420L))
        assertFalse(ctrl.leftButtonDown)
        assertEquals(1, host.events.count { it == "L:down" })
        assertEquals(1, host.events.count { it == "L:up" })
        assertEquals(0, host.events.count { it.startsWith("R:") })
    }

    @Test
    fun trackpadDoubleTapLongStationaryHoldReleasesSinglePress() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        ctrl.onPointerUpdate(emptyList(), 140L)
        ctrl.onFirstDown(Offset(500f, 500f), 240L)

        // Held 400ms (> 260ms) without moving, then lifted -> single LeftUp only, no double-click
        assertTrue(ctrl.onPointerUpdate(emptyList(), 640L))
        assertEquals(1, host.events.count { it == "L:down" })
        assertEquals(1, host.events.count { it == "L:up" })
    }

    @Test
    fun trackpadLongPressArmsOnTimeoutAndFiresRightClickOnLift() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        assertEquals(380L, GESTURE_LONG_PRESS_MS)
        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        assertEquals(GESTURE_LONG_PRESS_MS, ctrl.longPressRemainingMs(100L))
        assertEquals(0L, ctrl.longPressRemainingMs(100L + GESTURE_LONG_PRESS_MS))
        ctrl.onLongPressTimeout()

        assertEquals(PadGesture.LongPressed, ctrl.mode)
        assertFalse(ctrl.leftButtonDown)
        assertEquals(1, host.buzzCount)
        assertTrue(host.longPressArmed)
        assertTrue(host.events.isEmpty())

        // Small wobble within touchSlop stays armed
        ctrl.onPointerUpdate(listOf(Offset(510f, 505f)), 500L)
        assertEquals(PadGesture.LongPressed, ctrl.mode)
        assertTrue(host.longPressArmed)
        assertTrue(host.events.isEmpty())

        // Lifting while armed fires right-click cleanly
        assertTrue(ctrl.onPointerUpdate(emptyList(), 550L))
        assertFalse(host.longPressArmed)
        assertEquals(
            listOf("rippleR", "move(0.50,0.50)", "R:down", "R:up", "relMod"),
            host.events,
        )
    }

    @Test
    fun trackpadLongPressMovePastSlopCancelsRightClickAndEntersMove() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        ctrl.onLongPressTimeout()
        assertEquals(PadGesture.LongPressed, ctrl.mode)
        assertTrue(host.longPressArmed)

        // Sliding past touchSlop cancels right-click and transitions to normal cursor move
        ctrl.onPointerUpdate(listOf(Offset(560f, 500f)), 520L)
        assertEquals(PadGesture.TrackpadMove, ctrl.mode)
        assertFalse(host.longPressArmed)
        assertFalse(ctrl.leftButtonDown)
        assertTrue(host.deltaDts.first() in 4f..32f)

        assertTrue(ctrl.onPointerUpdate(emptyList(), 560L))
        assertEquals(0, host.events.count { it.startsWith("R:") })
        assertEquals(0, host.events.count { it.startsWith("L:") })
    }

    @Test
    fun trackpadFirstMoveAfterPauseUsesClampedFrameDt() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        // Finger pauses 200ms before moving past touchSlop
        ctrl.onPointerUpdate(listOf(Offset(540f, 500f)), 300L)
        assertEquals(PadGesture.TrackpadMove, ctrl.mode)
        assertEquals(32f, host.deltaDts.single(), 1e-4f)
    }

    @Test
    fun trackpadLongPressCancelledBySecondFinger() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        // Second finger lands before long-press fires -> 2-finger scroll, NO right-click
        ctrl.onPointerUpdate(listOf(Offset(500f, 500f), Offset(600f, 500f)), 200L)
        assertEquals(PadGesture.TwoPending, ctrl.mode)
        assertNull(ctrl.longPressRemainingMs(200L))
        ctrl.onPointerUpdate(listOf(Offset(500f, 600f), Offset(600f, 600f)), 260L)
        assertEquals(PadGesture.TwoScroll, ctrl.mode)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 320L))
        assertEquals(0, host.events.count { it.startsWith("R:") })
        assertTrue(host.wheels.isNotEmpty())
        assertEquals(0, host.pinchPanCount)
    }

    @Test
    fun trackpadTwoFingerTapFiresRightClick() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(500f, 500f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(500f, 500f), Offset(600f, 500f)), 110L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 180L))

        assertEquals(
            listOf("rHaptic", "rippleR", "move(0.50,0.50)", "R:down", "R:up", "relMod"),
            host.events,
        )
        assertTrue(host.wheels.isEmpty())
    }

    @Test
    fun trackpadTwoFingerParallelSwipeUpScrollsDown() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController(touchSlop = 24f, densityScale = 3f)

        ctrl.onFirstDown(Offset(400f, 500f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(400f, 500f), Offset(520f, 500f)), 110L)
        assertEquals(PadGesture.TwoPending, ctrl.mode)

        // Parallel swipe UP by 60px (= 20dp)
        ctrl.onPointerUpdate(listOf(Offset(400f, 440f), Offset(520f, 440f)), 140L)
        assertEquals(PadGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(host.wheels.isNotEmpty())
        assertTrue(host.wheels.all { (delta, horizontal) -> delta < 0 && !horizontal })

        // Continue swiping UP
        val prevCount = host.wheels.size
        ctrl.onPointerUpdate(listOf(Offset(400f, 380f), Offset(520f, 380f)), 170L)
        assertTrue(host.wheels.size > prevCount)
        assertTrue(host.wheels.all { (delta, horizontal) -> delta < 0 && !horizontal })

        // One finger lifts -> Done cleanly
        assertFalse(ctrl.onPointerUpdate(listOf(Offset(400f, 380f)), 190L))
        assertEquals(PadGesture.Done, ctrl.mode)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 210L))
        assertEquals(0, host.pinchPanCount)
    }

    @Test
    fun trackpadTwoFingerParallelSwipeLeftScrollsRight() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController(touchSlop = 24f, densityScale = 3f)

        ctrl.onFirstDown(Offset(500f, 400f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(500f, 400f), Offset(500f, 520f)), 110L)
        ctrl.onPointerUpdate(listOf(Offset(440f, 400f), Offset(440f, 520f)), 140L)

        assertEquals(PadGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(host.wheels.isNotEmpty())
        assertTrue(host.wheels.all { (delta, horizontal) -> delta > 0 && horizontal })
        assertTrue(ctrl.onPointerUpdate(emptyList(), 180L))
    }

    @Test
    fun trackpadTwoFingerPinchSpreadEntersPinchWithoutWheel() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController(touchSlop = 24f, densityScale = 3f)

        ctrl.onFirstDown(Offset(400f, 500f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(400f, 500f), Offset(520f, 500f)), 110L)
        ctrl.onPointerUpdate(listOf(Offset(350f, 500f), Offset(570f, 500f)), 150L)

        assertEquals(PadGesture.TwoPinchLocal, ctrl.mode)
        assertTrue(host.pinchPanCount > 0)
        assertTrue(host.wheels.isEmpty())
        assertTrue(ctrl.onPointerUpdate(emptyList(), 200L))
    }

    @Test
    fun trackpadThumbAnchoredPinchEntersPinchWithoutWheel() {
        val host = FakeTrackpadHost()
        // 1px == 1dp, touchSlop = 8dp
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)

        ctrl.onFirstDown(Offset(100f, 100f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f)), 110L)
        assertEquals(PadGesture.TwoPending, ctrl.mode)

        // Finger 0 stationary (thumb), finger 1 slides out by +20dp (spanDiff = 20, moveDist = 10)
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(180f, 100f)), 150L)
        assertEquals(PadGesture.TwoPinchLocal, ctrl.mode)
        assertTrue(host.pinchPanCount > 0)
        assertTrue(host.wheels.isEmpty())

        // Once locked into TwoPinchLocal, moving in parallel must NOT switch to TwoScroll
        ctrl.onPointerUpdate(listOf(Offset(100f, 140f), Offset(180f, 140f)), 190L)
        assertEquals(PadGesture.TwoPinchLocal, ctrl.mode)
        assertTrue(host.wheels.isEmpty())
        assertTrue(ctrl.onPointerUpdate(emptyList(), 220L))
    }

    @Test
    fun trackpadSloppyParallelScrollEntersScrollWithoutPinch() {
        val host = FakeTrackpadHost()
        // 1px == 1dp, touchSlop = 8dp
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)

        ctrl.onFirstDown(Offset(100f, 100f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(100f, 160f)), 110L)
        assertEquals(PadGesture.TwoPending, ctrl.mode)

        // Sloppy parallel scroll: finger 0 moves +14dp, finger 1 moves +17dp (moveDist = 15.5, spanDiff = 3)
        ctrl.onPointerUpdate(listOf(Offset(100f, 114f), Offset(100f, 177f)), 150L)
        assertEquals(PadGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(host.wheels.isNotEmpty())
        assertTrue(host.wheels.all { (delta, horizontal) -> delta > 0 && !horizontal })

        // One finger returns to its origin: no opposing displacement, so keep scrolling
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(100f, 220f)), 190L)
        assertEquals(PadGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 220L))
    }

    @Test
    fun directTapFlushesDeferredLeftClickAtPressPosition() {
        val host = FakeDirectHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(320f, 440f), 100L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 160L))
        assertTrue(ctrl.hasPendingTap())
        assertTrue(host.events.isEmpty())
        assertEquals(DIRECT_DOUBLE_TAP_WINDOW_MS, host.scheduledDelayMs)
        val token = host.scheduledToken!!

        ctrl.onPendingTapTimeout(token)
        assertFalse(ctrl.hasPendingTap())
        assertEquals(listOf("rippleL", "to(320,440)", "L:down", "L:up", "relMod"), host.events)
    }

    @Test
    fun directSingleFingerSwipePansCanvasWithoutRemoteDrag() {
        val host = FakeDirectHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(300f, 400f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(340f, 410f)), 120L)
        assertEquals(DirectGesture.Pan, ctrl.mode)
        assertFalse(ctrl.leftButtonDown)
        assertTrue(host.events.isEmpty())
        assertEquals(listOf(40f to 10f), host.panDeltas)

        ctrl.onPointerUpdate(listOf(Offset(390f, 430f)), 150L)
        assertEquals(listOf(40f to 10f, 50f to 20f), host.panDeltas)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 180L))
        assertTrue(host.events.isEmpty())
    }

    @Test
    fun directDoubleTapAndHoldSecondFingerStartsLeftDrag() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)

        // First tap is held pending instead of clicking immediately.
        ctrl.onFirstDown(Offset(300f, 400f), 100L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 140L))
        assertTrue(ctrl.hasPendingTap())
        assertTrue(host.events.isEmpty())

        // Second tap lands quickly inside the double-tap window and starts holding left button.
        ctrl.onFirstDown(Offset(304f, 402f), 260L)
        assertEquals(DirectGesture.TapDragArmed, ctrl.mode)
        assertTrue(ctrl.leftButtonDown)
        assertFalse(ctrl.hasPendingTap())
        assertNull(host.scheduledToken)
        assertEquals(1, host.tapDragHapticCount)
        assertNull(ctrl.longPressRemainingMs(260L))
        assertEquals(listOf("to(304,402)", "L:down"), host.events)

        // Sub-slop wobble stays armed; crossing the micro-slop enters drag without another button-down.
        ctrl.onPointerUpdate(listOf(Offset(306f, 403f)), 280L)
        assertEquals(DirectGesture.TapDragArmed, ctrl.mode)
        ctrl.onLongPressTimeout()
        assertEquals(DirectGesture.TapDragArmed, ctrl.mode)
        ctrl.onPointerUpdate(listOf(Offset(330f, 410f)), 320L)
        assertEquals(DirectGesture.Drag, ctrl.mode)
        assertTrue(host.dragActive)

        ctrl.onPointerUpdate(listOf(Offset(390f, 430f)), 360L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 400L))
        assertFalse(ctrl.leftButtonDown)
        assertFalse(host.dragActive)
        assertEquals(1, host.events.count { it == "L:down" })
        assertEquals(1, host.events.count { it == "L:up" })
        assertEquals(
            listOf(
                "to(304,402)",
                "L:down",
                "to(330,410)",
                "dragStart",
                "to(390,430)",
                "dragMove",
                "to(390,430)",
                "L:up",
                "dragEnd",
                "relMod",
            ),
            host.events,
        )
    }

    @Test
    fun directDoubleTapWithoutMovementCompletesNativeDoubleClick() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)

        ctrl.onFirstDown(Offset(300f, 400f), 100L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 140L))
        ctrl.onFirstDown(Offset(304f, 402f), 260L)
        assertEquals(DirectGesture.TapDragArmed, ctrl.mode)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 300L))

        assertEquals(2, host.events.count { it == "L:down" })
        assertEquals(2, host.events.count { it == "L:up" })
        assertFalse(ctrl.leftButtonDown)
        assertFalse(host.dragActive)
    }

    @Test
    fun directLongPressLiftFiresRightClick() {
        val host = FakeDirectHost()
        val ctrl = host.newController(densityScale = 1f)

        assertEquals(300L, DIRECT_LONG_PRESS_MS)
        ctrl.onFirstDown(Offset(300f, 400f), 100L)
        assertEquals(DIRECT_LONG_PRESS_MS, ctrl.longPressRemainingMs(100L))
        ctrl.onLongPressTimeout()
        assertEquals(DirectGesture.Hold, ctrl.mode)
        assertEquals(1, host.buzzCount)
        assertTrue(host.holdArmed)
        assertFalse(ctrl.leftButtonDown)

        // Small thumb wobble stays inside touchSlop and still releases as right-click.
        ctrl.onPointerUpdate(listOf(Offset(306f, 404f)), 430L)
        assertEquals(DirectGesture.Hold, ctrl.mode)
        assertFalse(ctrl.leftButtonDown)

        // Lifting fires right-click cleanly at original press point
        assertTrue(ctrl.onPointerUpdate(emptyList(), 450L))
        assertFalse(host.holdArmed)
        assertEquals(listOf("rippleR", "to(300,400)", "R:down", "R:up", "relMod"), host.events)
    }

    @Test
    fun directLongPressMoveCancelsRightClickAndPansCanvas() {
        val host = FakeDirectHost()
        val ctrl = host.newController(densityScale = 1f)

        ctrl.onFirstDown(Offset(300f, 400f), 100L)
        ctrl.onLongPressTimeout()
        assertEquals(DirectGesture.Hold, ctrl.mode)
        assertTrue(host.holdArmed)

        // Moving past touchSlop cancels right-click and pans local canvas only.
        ctrl.onPointerUpdate(listOf(Offset(340f, 400f)), 430L)
        assertEquals(DirectGesture.Pan, ctrl.mode)
        assertFalse(host.holdArmed)
        assertFalse(ctrl.leftButtonDown)
        assertEquals(listOf(40f to 0f), host.panDeltas)

        ctrl.onPointerUpdate(listOf(Offset(380f, 410f)), 480L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 520L))
        assertEquals(listOf(40f to 0f, 40f to 10f), host.panDeltas)
        assertTrue(host.events.isEmpty())
    }

    @Test
    fun directLongPressUsesConfiguredRightClickDelay() {
        val host = FakeDirectHost()
        val ctrl = host.newController(densityScale = 1f, longPressTimeoutMs = 50L)

        ctrl.onFirstDown(Offset(300f, 400f), 1000L)
        assertEquals(50L, ctrl.longPressRemainingMs(1000L))
        assertEquals(0L, ctrl.longPressRemainingMs(1050L))
        ctrl.onLongPressTimeout()
        assertEquals(DirectGesture.Hold, ctrl.mode)

        assertTrue(ctrl.onPointerUpdate(emptyList(), 1070L))
        assertEquals(listOf("rippleR", "to(300,400)", "R:down", "R:up", "relMod"), host.events)
    }

    @Test
    fun directTwoFingerTapFiresRightClickAtMidpoint() {
        val host = FakeDirectHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(200f, 400f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 400f), Offset(400f, 400f)), 110L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 190L))
        assertEquals(1, host.buzzCount)
        assertEquals(listOf("rippleR", "to(300,400)", "R:down", "R:up", "relMod"), host.events)
        assertTrue(host.wheels.isEmpty())
    }

    @Test
    fun directTwoFingerPinchPansCanvasWithoutClicking() {
        val host = FakeDirectHost()
        val ctrl = host.newController()

        ctrl.onFirstDown(Offset(200f, 400f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 400f), Offset(400f, 400f)), 110L)
        ctrl.onPointerUpdate(listOf(Offset(150f, 400f), Offset(450f, 400f)), 150L)
        assertEquals(DirectGesture.TwoPinch, ctrl.mode)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 200L))
        assertTrue(host.pinchPanCount > 0)
        assertTrue(host.wheels.isEmpty())
        assertTrue(host.events.isEmpty())
    }

    @Test
    fun directTwoFingerParallelSwipeUpScrollsDownAndMovesCursorFirst() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 24f, densityScale = 3f)

        ctrl.onFirstDown(Offset(200f, 400f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 400f), Offset(400f, 400f)), 110L)
        assertEquals(DirectGesture.TwoPending, ctrl.mode)

        // Parallel swipe UP by 60px (= 20dp); midpoint was (300, 400)
        ctrl.onPointerUpdate(listOf(Offset(200f, 340f), Offset(400f, 340f)), 140L)
        assertEquals(DirectGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(host.wheels.isNotEmpty())
        assertTrue(host.wheels.all { (delta, horizontal) -> delta < 0 && !horizontal })
        // Cursor must be moved to initial midpoint ONCE, before the first wheel event
        assertEquals("to(300,400)", host.events.first())
        assertTrue(host.events[1].startsWith("wheel(-"))
        assertEquals(1, host.events.count { it.startsWith("to(") })
        assertEquals(0, host.events.count { it.startsWith("L:") || it.startsWith("R:") })

        // One finger lifts -> transitions cleanly to Done
        assertFalse(ctrl.onPointerUpdate(listOf(Offset(200f, 340f)), 170L))
        assertEquals(DirectGesture.Done, ctrl.mode)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 190L))
    }

    @Test
    fun directTwoFingerParallelSwipeLeftScrollsRight() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 24f, densityScale = 3f)

        ctrl.onFirstDown(Offset(400f, 300f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(400f, 300f), Offset(400f, 420f)), 110L)
        ctrl.onPointerUpdate(listOf(Offset(340f, 300f), Offset(340f, 420f)), 140L)

        assertEquals(DirectGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(host.wheels.isNotEmpty())
        assertTrue(host.wheels.all { (delta, horizontal) -> delta > 0 && horizontal })
        assertEquals("to(400,360)", host.events.first())
        assertTrue(ctrl.onPointerUpdate(emptyList(), 180L))
    }

    @Test
    fun directThumbAnchoredPinchEntersPinchWithoutWheel() {
        val host = FakeDirectHost()
        // 1px == 1dp, touchSlop = 8dp
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)

        ctrl.onFirstDown(Offset(100f, 100f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f)), 110L)
        assertEquals(DirectGesture.TwoPending, ctrl.mode)

        // Finger 0 stationary (thumb), finger 1 slides out by +20dp (spanDiff = 20, moveDist = 10)
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(180f, 100f)), 150L)
        assertEquals(DirectGesture.TwoPinch, ctrl.mode)
        assertTrue(host.pinchPanCount > 0)
        assertTrue(host.wheels.isEmpty())
        assertTrue(host.events.isEmpty())

        // Once locked into TwoPinch, moving in parallel must NOT switch to TwoScroll
        ctrl.onPointerUpdate(listOf(Offset(100f, 140f), Offset(180f, 140f)), 190L)
        assertEquals(DirectGesture.TwoPinch, ctrl.mode)
        assertTrue(host.wheels.isEmpty())
        assertTrue(ctrl.onPointerUpdate(emptyList(), 220L))
    }

    @Test
    fun directSloppyParallelScrollEntersScrollWithoutPinch() {
        val host = FakeDirectHost()
        // 1px == 1dp, touchSlop = 8dp
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)

        ctrl.onFirstDown(Offset(100f, 100f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(100f, 160f)), 110L)
        assertEquals(DirectGesture.TwoPending, ctrl.mode)

        // Sloppy parallel scroll: finger 0 moves +14dp, finger 1 moves +17dp (moveDist = 15.5, spanDiff = 3)
        ctrl.onPointerUpdate(listOf(Offset(100f, 114f), Offset(100f, 177f)), 150L)
        assertEquals(DirectGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(host.wheels.isNotEmpty())
        assertTrue(host.wheels.all { (delta, horizontal) -> delta > 0 && !horizontal })

        // One finger returns to its origin: no opposing displacement, so keep scrolling
        ctrl.onPointerUpdate(listOf(Offset(100f, 100f), Offset(100f, 220f)), 190L)
        assertEquals(DirectGesture.TwoScroll, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 220L))
    }

    @Test
    fun directTwoFingerFastScrollEmitsFlingInertia() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 24f, densityScale = 3f)

        ctrl.onFirstDown(Offset(200f, 500f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 500f), Offset(400f, 500f)), 110L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 430f), Offset(400f, 430f)), 130L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 340f), Offset(400f, 340f)), 150L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 165L))

        assertEquals(1, host.flings.size)
        assertTrue(host.flings.first().second < -160f)
    }

    @Test
    fun directTwoFingerPausedScrollDoesNotEmitFling() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 24f, densityScale = 3f)

        ctrl.onFirstDown(Offset(200f, 500f), 100L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 500f), Offset(400f, 500f)), 110L)
        ctrl.onPointerUpdate(listOf(Offset(200f, 430f), Offset(400f, 430f)), 130L)
        // Finger paused for 150ms (> 90ms idle threshold) before lifting
        assertTrue(ctrl.onPointerUpdate(emptyList(), 280L))

        assertTrue(host.flings.isEmpty())
    }

    @Test
    fun directSecondTapOutsideWindowFlushesFirstClickFirst() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)

        // First tap remains pending for the double-tap window.
        ctrl.onFirstDown(Offset(300f, 400f), 100L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 150L))
        assertTrue(ctrl.hasPendingTap())
        assertTrue(host.events.isEmpty())

        // A second touch outside the window flushes tap 1 and starts a fresh pending gesture.
        ctrl.onFirstDown(Offset(304f, 402f), 500L)
        assertFalse(ctrl.hasPendingTap())
        assertEquals(DirectGesture.Pending, ctrl.mode)
        assertEquals(listOf("rippleL", "to(300,400)", "L:down", "L:up", "relMod"), host.events)

        assertTrue(ctrl.onPointerUpdate(emptyList(), 540L))
        ctrl.onPendingTapTimeout(host.scheduledToken!!)
        assertEquals(
            listOf(
                "rippleL", "to(300,400)", "L:down", "L:up", "relMod",
                "rippleL", "to(304,402)", "L:down", "L:up", "relMod",
            ),
            host.events,
        )
    }

    @Test
    fun pinchSlopPxEnforcedInTrackpadAndDirect() {
        for (continuePinch in listOf(false, true)) {
            val padHost = FakeTrackpadHost()
            val pad = padHost.newController(touchSlop = 8f, densityScale = 1f, pinchSlopPx = 30f)
            val directHost = FakeDirectHost()
            val direct = directHost.newController(touchSlop = 8f, densityScale = 1f, pinchSlopPx = 30f)
            val thumb = Offset(100f, 100f)
            pad.onFirstDown(thumb, 100L)
            direct.onFirstDown(thumb, 100L)
            fun frame(span: Float, ms: Long) {
                val pts = listOf(thumb, thumb + Offset(span, 0f))
                pad.onPointerUpdate(pts, ms)
                direct.onPointerUpdate(pts, ms)
            }
            frame(60f, 110L)
            frame(80f, 140L)
            assertEquals(PadGesture.TwoPending, pad.mode)
            assertEquals(DirectGesture.TwoPending, direct.mode)
            assertEquals(0, padHost.pinchPanCount)
            assertEquals(0, directHost.pinchPanCount)
            if (continuePinch) {
                frame(91f, 160L)
                assertEquals(PadGesture.TwoPinchLocal, pad.mode)
                assertEquals(DirectGesture.TwoPinch, direct.mode)
                assertEquals(1, padHost.pinchPanCount)
                assertEquals(1, directHost.pinchPanCount)
            }
            assertTrue(pad.onPointerUpdate(emptyList(), 190L))
            assertTrue(direct.onPointerUpdate(emptyList(), 190L))
            assertTrue(padHost.wheels.isEmpty() && directHost.wheels.isEmpty())
            assertTrue(padHost.events.isEmpty() && directHost.events.isEmpty())
        }
    }

    @Test
    fun anchoredSlowPinchUsesOnlyLastFrameAndStableIds() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 8f)
        ctrl.onFirstDown(Offset.Zero, 0L, 91L)
        fun frame(span: Float, ms: Long, reverse: Boolean = false) {
            val pair = listOf(TouchPoint(91, Offset.Zero, ms), TouchPoint(12, Offset(span, 0f), ms))
            ctrl.onTouchPoints(if (reverse) pair.reversed() else pair, ms)
        }
        frame(60f, 10L)
        frame(74f, 30L, reverse = true)
        assertEquals(DirectGesture.TwoPending, ctrl.mode)
        assertEquals(0, host.pinchPanCount)
        frame(80f, 50L)
        assertEquals(DirectGesture.TwoPinch, ctrl.mode)
        assertEquals(74f to 80f, host.pinchSpans.single())
        assertTrue(host.events.isEmpty() && host.wheels.isEmpty())
        assertTrue(ctrl.onPointerUpdate(emptyList(), 60L))
        assertEquals(1, host.pinchEnds)
    }

    @Test
    fun oneStationaryCandidateRequiresConsecutiveEvidence() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController(8f)
        ctrl.onFirstDown(Offset.Zero, 0L)
        fun frame(span: Float, ms: Long) = ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(span, 0f)), ms)
        frame(60f, 10)
        frame(71f, 20)
        frame(68f, 30)
        frame(72f, 40)
        assertEquals(PadGesture.TwoPending, ctrl.mode)
        frame(73f, 50)
        assertEquals(PadGesture.TwoPinchLocal, ctrl.mode)
        assertEquals(1, host.pinchPanCount)
        assertTrue(host.wheels.isEmpty())
    }

    @Test
    fun sameDirectionTenAndTwentyEightScrollsDespiteLargeSpanChange() {
        val host = FakeDirectHost()
        val ctrl = host.newController(8f)
        ctrl.onFirstDown(Offset.Zero, 0L)
        ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(0f, 60f)), 10L)
        ctrl.onPointerUpdate(listOf(Offset(0f, 10f), Offset(0f, 88f)), 60L)
        assertEquals(DirectGesture.TwoScroll, ctrl.mode)
        assertEquals("to(0,30)", host.events.first())
        assertTrue(host.wheels.single().first > 0)
        assertFalse(host.wheels.single().second)
        assertEquals(0, host.pinchPanCount)
    }

    @Test
    fun onlyEarlyLowVolumeScrollCanReconsiderAndRebaseWithoutJump() {
        for ((elapsed, offset) in listOf(180L to 9f, 181L to 9f, 30L to 60f)) {
            val host = FakeDirectHost()
            val ctrl = host.newController(8f)
            ctrl.onFirstDown(Offset.Zero, 0L)
            ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
            ctrl.onPointerUpdate(listOf(Offset(0f, offset), Offset(60f, offset)), 40L)
            assertEquals(DirectGesture.TwoScroll, ctrl.mode)
            ctrl.onPointerUpdate(listOf(Offset(-9f, 0f), Offset(69f, 0f)), 40L + elapsed)
            assertEquals(0, host.pinchPanCount)
            if (elapsed == 180L) {
                assertEquals(DirectGesture.TwoPinch, ctrl.mode)
                ctrl.onPointerUpdate(listOf(Offset(-9f, 40f), Offset(69f, 40f)), 240L)
                assertEquals(78f to 78f, host.pinchSpans.single())
                assertEquals(1, host.wheels.size)
                ctrl.onPointerUpdate(emptyList(), 245L)
                assertTrue(host.flings.isEmpty())
            } else {
                assertEquals(DirectGesture.TwoScroll, ctrl.mode)
            }
        }
    }

    @Test
    fun warmStartUsesAccumulatedAxisButOnlyLastDeltaAndHardwareVelocity() {
        val host = FakeTrackpadHost()
        val ctrl = host.newController(24f)
        ctrl.onFirstDown(Offset.Zero, 0L)
        fun frame(x: Float, y: Float, ms: Long) {
            val p = Offset(x, y)
            ctrl.onPointerUpdate(listOf(p, p + Offset(60f, 0f)), ms)
        }
        frame(0f, 0f, 60L)
        frame(0f, 7f, 117L)
        frame(1f, 8f, 118L)
        assertEquals(PadGesture.TwoScroll, ctrl.mode)
        assertTrue(host.wheels.isEmpty())
        frame(2f, 11f, 142L)
        assertEquals(12 to false, host.wheels.single())
        for (i in 1..5) frame(2f + i * 5f, 11f + i * 6f, 142L + 16 * i)
        assertTrue(host.wheels.all { !it.second })
        frame(55f, 41f, 238L)
        assertTrue(host.wheels.last().second)
        assertEquals(1, host.wheels.count { it.second })
    }

    @Test
    fun slowScrollKeepsFractionalDebtForFling() {
        val carry = WheelCarry()
        assertEquals(0, carry.add(-11.5f))
        assertEquals(-12, carry.add(-1f))
        assertEquals(-12, carry.add(-11.5f))
        val host = FakeDirectHost()
        val ctrl = host.newController(24f)
        ctrl.onFirstDown(Offset.Zero, 0L)
        ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 61L)
        ctrl.onPointerUpdate(listOf(Offset(0f, 9f), Offset(60f, 9f)), 161L)
        assertEquals(DirectGesture.TwoPending, ctrl.mode)
        ctrl.onPointerUpdate(listOf(Offset(0f, 10f), Offset(60f, 10f)), 171L)
        assertEquals(DirectGesture.TwoScroll, ctrl.mode)
        assertTrue(host.wheels.isEmpty())
        ctrl.onPointerUpdate(emptyList(), 181L)
        assertEquals(0f, host.flings.single().first, 0f)
        assertEquals(12, host.flingCarry!!.add(9f))
    }

    @Test
    fun brakingTapNeverClicksButSwipeStillPans() {
        val padHost = FakeTrackpadHost().apply { braking = true }
        val touchHost = FakeDirectHost().apply { braking = true; zoom = 2f }
        val pad = padHost.newController(8f)
        val touch = touchHost.newController(8f)
        for (move in listOf(false, true)) {
            pad.onFirstDown(Offset.Zero, 0L)
            touch.onFirstDown(Offset.Zero, 0L)
            if (move) {
                pad.onPointerUpdate(listOf(Offset(20f, 0f)), 20L)
                touch.onPointerUpdate(listOf(Offset(20f, 0f)), 20L)
            }
            pad.onPointerUpdate(emptyList(), 40L)
            touch.onPointerUpdate(emptyList(), 40L)
            assertFalse(pad.hasPendingTap())
        }
        assertEquals(1, padHost.deltaDts.size)
        assertFalse(padHost.events.any { it.startsWith("L:") })
        assertTrue(touchHost.events.isEmpty())
        assertEquals(20f to 0f, touchHost.panDeltas.single())
        assertEquals(Offset(1000f, 0f), touchHost.panFlings.single())
    }

    @Test
    fun scrollRecontactRebasesAndDoesNotRetarget() {
        for (gap in listOf(160L, 161L)) {
            val host = FakeDirectHost()
            val touch = host.newController(8f)
            touch.onFirstDown(Offset.Zero, 0L)
            touch.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
            touch.onPointerUpdate(listOf(Offset(0f, 10f), Offset(60f, 10f)), 30L)
            touch.onPointerUpdate(listOf(Offset(0f, 10f)), 40L)
            fun pair(y: Float, ms: Long) = touch.onTouchPoints(
                listOf(TouchPoint(0, Offset(0f, y), ms), TouchPoint(42, Offset(300f, y), ms)), ms,
            )
            pair(200f, 40L + gap)
            assertEquals(1, host.wheels.size)
            pair(220f, 60L + gap)
            assertEquals(if (gap == 160L) 2 else 1, host.wheels.size)
            assertEquals(1, host.events.count { it.startsWith("to(") })
            assertEquals(0, host.pinchPanCount)
        }
    }

    @Test
    fun staggeredLiftDecaysFromLastMotion() {
        fun velocity(idle: Long): Float {
            val host = FakeTrackpadHost()
            val pad = host.newController(8f)
            pad.onFirstDown(Offset.Zero, 0L)
            pad.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
            pad.onPointerUpdate(listOf(Offset(0f, 20f), Offset(60f, 20f)), 50L)
            pad.onPointerUpdate(listOf(Offset(0f, 20f)), 55L)
            pad.onPointerUpdate(emptyList(), 50L + idle)
            return host.flings.singleOrNull()?.second ?: 0f
        }
        val speed = velocity(45)
        assertTrue(speed > 500f)
        assertEquals(speed, velocity(10), 0.001f)
        assertEquals(speed * 0.4f, velocity(90), 0.001f)
        assertEquals(0f, velocity(120), 0f)
        assertEquals(0f, velocity(121), 0f)
    }

    @Test
    fun pinchHandoffPansOnlyDirectAfterDeadZoneAndKeepsTrackpadQuiet() {
        val padHost = FakeTrackpadHost()
        val host = FakeDirectHost().apply { zoom = 2f }
        val pad = padHost.newController(8f)
        val touch = host.newController(8f)
        pad.onFirstDown(Offset.Zero, 0L)
        touch.onFirstDown(Offset.Zero, 0L)
        fun frame(ms: Long, points: List<Offset>) {
            pad.onPointerUpdate(points, ms)
            touch.onPointerUpdate(points, ms)
        }
        frame(10L, listOf(Offset.Zero, Offset(60f, 0f)))
        frame(30L, listOf(Offset.Zero, Offset(80f, 0f)))
        frame(40L, listOf(Offset.Zero))
        frame(50L, listOf(Offset(8f, 0f)))
        assertTrue(host.panDeltas.isEmpty())
        frame(60L, listOf(Offset(9f, 0f)))
        assertEquals(DirectGesture.Pan, touch.mode)
        frame(70L, listOf(Offset(11f, 3f)))
        assertEquals(2f to 3f, host.panDeltas.single())
        frame(80L, emptyList())
        assertTrue(host.events.isEmpty() && padHost.events.isEmpty())
    }

    @Test
    fun directPanRecontactStaysPinchUntilAllUp() {
        val host = FakeDirectHost().apply { zoom = 2f }
        val ctrl = host.newController(8f)
        ctrl.onFirstDown(Offset.Zero, 0L)
        ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
        ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(80f, 0f)), 30L)
        ctrl.onPointerUpdate(listOf(Offset.Zero), 40L)
        ctrl.onPointerUpdate(listOf(Offset(12f, 0f)), 60L)
        assertEquals(DirectGesture.Pan, ctrl.mode)
        ctrl.onPointerUpdate(listOf(Offset(12f, 0f), Offset(132f, 0f)), 70L)
        assertEquals(1, host.pinchPanCount)
        ctrl.onPointerUpdate(listOf(Offset(12f, 60f), Offset(132f, 60f)), 90L)
        assertEquals(DirectGesture.TwoPinch, ctrl.mode)
        assertEquals(120f to 120f, host.pinchSpans.last())
        ctrl.onPointerUpdate(emptyList(), 100L)
        assertEquals(1, host.pinchEnds)
        assertTrue(host.wheels.isEmpty() && host.events.isEmpty() && host.flings.isEmpty())
    }

    @Test
    fun pendingTapTracksPerIdThroughTravelReorderingReplacementAndLift() {
        for (scenario in 0..5) {
            val host = FakeDirectHost()
            val ctrl = host.newController(8f)
            ctrl.onFirstDown(Offset.Zero, 0L)
            ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
            when (scenario) {
                0 -> {
                    ctrl.onPointerUpdate(listOf(Offset.Zero), 20L)
                    ctrl.onPointerUpdate(listOf(Offset(8f, 0f)), 30L)
                    ctrl.onPointerUpdate(listOf(Offset.Zero), 40L)
                }
                1 -> ctrl.onTouchPoints(listOf(TouchPoint(1, Offset(60f, 0f), 20), TouchPoint(7, Offset.Zero, 20)), 20)
                2 -> ctrl.onFingerLift(TouchPoint(1, Offset(60f, 8f), 20))
                3 -> {
                    ctrl.onPointerUpdate(listOf(Offset(0f, 12f), Offset(60f, 12f)), 20)
                    ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f), Offset(20f, 0f)), 30)
                }
                4 -> {
                    ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f), Offset(20f, 0f)), 20)
                    ctrl.onPointerUpdate(listOf(Offset(0f, 8f), Offset(60f, -8f), Offset(20f, 0f)), 30)
                }
                5 -> ctrl.onGestureFinally()
            }
            ctrl.onPointerUpdate(emptyList(), 70L)
            assertTrue(host.events.none { it.startsWith("R:") || it.startsWith("L:") })
            assertEquals(0, host.keyboardToggleCount)
        }
    }

    @Test
    fun blackBarDownAllowsOnlyLocalPanAndZoom() {
        val host = FakeDirectHost().apply { zoom = 2f }
        val ctrl = host.newController(8f)
        ctrl.onFirstDown(Offset.Zero, 0L, onVideo = false)
        assertNull(ctrl.longPressRemainingMs(0))
        ctrl.onLongPressTimeout()
        ctrl.onPointerUpdate(listOf(Offset(0f, 14f)), 340L)
        assertEquals(DirectGesture.Pan, ctrl.mode)
        ctrl.onPointerUpdate(emptyList(), 350L)
        assertEquals(0f to 14f, host.panDeltas.single())
        for (span in listOf(60f, 100f)) {
            ctrl.onFirstDown(Offset.Zero, 410L, onVideo = false)
            ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 420L)
            ctrl.onPointerUpdate(listOf(Offset(0f, 12f), Offset(span, 12f)), 440L)
            ctrl.onPointerUpdate(emptyList(), 450L)
        }
        assertEquals(listOf(60f to 60f, 60f to 100f), host.pinchSpans)
        assertTrue(host.events.isEmpty() && host.wheels.isEmpty() && host.flings.isEmpty())
    }

    @Test
    fun twoFingerTapIneligibleAfterMoveOrLateSecondFinger() {
        // Trackpad: 2nd finger lands after already moving -> NOT a 2-finger right-click
        val padHost = FakeTrackpadHost()
        val pad = padHost.newController()
        pad.onFirstDown(Offset(300f, 300f), 100L)
        pad.onPointerUpdate(listOf(Offset(350f, 300f)), 120L)
        assertEquals(PadGesture.TrackpadMove, pad.mode)
        pad.onPointerUpdate(listOf(Offset(350f, 300f), Offset(450f, 300f)), 140L)
        assertTrue(pad.onPointerUpdate(emptyList(), 180L))
        assertEquals(0, padHost.events.count { it.startsWith("R:") })

        // Direct: 2nd finger lands after already panning -> NOT a 2-finger right-click
        val directHost = FakeDirectHost()
        val direct = directHost.newController()
        direct.onFirstDown(Offset(300f, 300f), 100L)
        direct.onPointerUpdate(listOf(Offset(350f, 300f)), 120L)
        assertEquals(DirectGesture.Pan, direct.mode)
        direct.onPointerUpdate(listOf(Offset(350f, 300f), Offset(450f, 300f)), 140L)
        assertTrue(direct.onPointerUpdate(emptyList(), 180L))
        assertEquals(0, directHost.events.count { it.startsWith("R:") })
    }

    @Test
    fun twoFingerScrollStaggeredLiftWithin120msEmitsFlingAndFirstFrameIgnoresDwell() {
        val padHost = FakeTrackpadHost()
        val pad = padHost.newController(touchSlop = 24f, densityScale = 3f)
        pad.onFirstDown(Offset(200f, 500f), 100L)
        pad.onPointerUpdate(listOf(Offset(200f, 500f), Offset(400f, 500f)), 110L)
        // A 200ms gap before moving must not inflate the first frame speed.
        pad.onPointerUpdate(listOf(Offset(200f, 430f), Offset(400f, 430f)), 310L)
        assertEquals(PadGesture.TwoScroll, pad.mode)
        // Staggered 2 -> 1 -> 0 lift with 80ms gap (<= 120ms grace)
        assertFalse(pad.onPointerUpdate(listOf(Offset(200f, 430f)), 325L))
        assertEquals(PadGesture.Done, pad.mode)
        assertTrue(padHost.flings.isEmpty())
        assertTrue(pad.onPointerUpdate(emptyList(), 405L))
        assertEquals(1, padHost.flings.size)
        assertTrue(padHost.flings.first().second < -160f)

        val directHost = FakeDirectHost()
        val direct = directHost.newController(touchSlop = 24f, densityScale = 3f)
        direct.onFirstDown(Offset(200f, 500f), 100L)
        direct.onPointerUpdate(listOf(Offset(200f, 500f), Offset(400f, 500f)), 110L)
        direct.onPointerUpdate(listOf(Offset(200f, 430f), Offset(400f, 430f)), 310L)
        assertEquals(DirectGesture.TwoScroll, direct.mode)
        // Staggered 2 -> 1 -> 0 lift with 150ms gap (> 120ms grace) should NOT fling
        assertFalse(direct.onPointerUpdate(listOf(Offset(200f, 430f)), 325L))
        assertTrue(direct.onPointerUpdate(emptyList(), 475L))
        assertTrue(directHost.flings.isEmpty())
    }

    @Test
    fun brakingTwoFingerTapNeverRightClicks() {
        val padHost = FakeTrackpadHost().apply { braking = true }
        val directHost = FakeDirectHost().apply { braking = true }
        val pad = padHost.newController(8f)
        val direct = directHost.newController(8f)

        pad.onFirstDown(Offset(100f, 100f), 0L)
        direct.onFirstDown(Offset(100f, 100f), 0L)
        pad.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f)), 10L)
        direct.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f)), 10L)
        pad.onPointerUpdate(emptyList(), 50L)
        direct.onPointerUpdate(emptyList(), 50L)

        assertTrue(padHost.events.none { it.startsWith("R:") })
        assertTrue(directHost.events.none { it.startsWith("R:") })
    }

    @Test
    fun scrollAxisLockRequiresHorizontalToExceedVerticalBy20Percent() {
        // dx = 11, dy = 10 -> |dx| <= 1.2 * |dy| -> locks vertical
        val vHost = FakeDirectHost()
        val vCtrl = vHost.newController(touchSlop = 8f, densityScale = 1f)
        vCtrl.onFirstDown(Offset.Zero, 0L)
        vCtrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
        vCtrl.onPointerUpdate(listOf(Offset(11f, 10f), Offset(71f, 10f)), 40L)
        assertEquals(DirectGesture.TwoScroll, vCtrl.mode)
        assertTrue(vHost.wheels.isNotEmpty())
        assertTrue(vHost.wheels.all { !it.second })

        // dx = 15, dy = 10 -> |dx| > 1.2 * |dy| -> locks horizontal
        val hHost = FakeDirectHost()
        val hCtrl = hHost.newController(touchSlop = 8f, densityScale = 1f)
        hCtrl.onFirstDown(Offset.Zero, 0L)
        hCtrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
        hCtrl.onPointerUpdate(listOf(Offset(15f, 10f), Offset(75f, 10f)), 40L)
        assertEquals(DirectGesture.TwoScroll, hCtrl.mode)
        assertTrue(hHost.wheels.isNotEmpty())
        assertTrue(hHost.wheels.all { it.second })
    }

    @Test
    fun pinchInterruptedByThirdFingerStillCallsOnPinchEnded() {
        val host = FakeDirectHost()
        val ctrl = host.newController(touchSlop = 8f, densityScale = 1f)
        ctrl.onFirstDown(Offset.Zero, 0L)
        ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(60f, 0f)), 10L)
        ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(90f, 0f)), 30L)
        assertEquals(DirectGesture.TwoPinch, ctrl.mode)
        // 3rd finger transitions arbitrator to Ended
        ctrl.onPointerUpdate(listOf(Offset.Zero, Offset(90f, 0f), Offset(40f, 40f)), 50L)
        assertTrue(ctrl.onPointerUpdate(emptyList(), 80L))
        assertEquals(1, host.pinchEnds)
    }

    @Test
    fun lateThirdFingerAfterTwoFingerHoldDoesNotToggleKeyboard() {
        val padHost = FakeTrackpadHost()
        val directHost = FakeDirectHost()
        val pad = padHost.newController(8f)
        val direct = directHost.newController(8f)

        pad.onFirstDown(Offset(100f, 100f), 0L)
        direct.onFirstDown(Offset(100f, 100f), 0L)
        pad.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f)), 10L)
        direct.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f)), 10L)
        // 3rd finger arrives at 300ms (> 260ms threeTapMs)
        pad.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f), Offset(220f, 100f)), 300L)
        direct.onPointerUpdate(listOf(Offset(100f, 100f), Offset(160f, 100f), Offset(220f, 100f)), 300L)
        pad.onPointerUpdate(emptyList(), 330L)
        direct.onPointerUpdate(emptyList(), 330L)

        assertEquals(0, padHost.keyboardToggleCount)
        assertEquals(0, directHost.keyboardToggleCount)
    }

    @Test
    fun fourFingerTapTogglesKeyboardOnceInBothModes() {
        val points = listOf(Offset(50f, 40f), Offset(90f, 50f), Offset(140f, 40f), Offset(190f, 50f))
        val pad = FakeTrackpadHost()
        val direct = FakeDirectHost()
        val trackpad = pad.newController()
        val touch = direct.newController()
        trackpad.onFirstDown(points.first(), 10L)
        touch.onFirstDown(points.first(), 10L)
        trackpad.onPointerUpdate(points, 40L)
        touch.onPointerUpdate(points, 40L)
        trackpad.onPointerUpdate(emptyList(), 90L)
        touch.onPointerUpdate(emptyList(), 90L)
        assertEquals(1, pad.keyboardToggleCount)
        assertEquals(1, direct.keyboardToggleCount)
        assertTrue(pad.wheels.isEmpty() && direct.wheels.isEmpty())
    }

    @Test
    fun staggeredFourFingerTapTogglesKeyboardOnceInBothModes() {
        val p1 = Offset(50f, 40f)
        val p2 = Offset(90f, 50f)
        val p3 = Offset(140f, 40f)
        val p4 = Offset(190f, 50f)
        val pad = FakeTrackpadHost()
        val direct = FakeDirectHost()
        val trackpad = pad.newController()
        val touch = direct.newController()

        trackpad.onFirstDown(p1, 10L)
        touch.onFirstDown(p1, 10L)
        trackpad.onPointerUpdate(listOf(p1, p2), 25L)
        touch.onPointerUpdate(listOf(p1, p2), 25L)
        trackpad.onPointerUpdate(listOf(p1, p2, p3), 40L)
        touch.onPointerUpdate(listOf(p1, p2, p3), 40L)
        trackpad.onPointerUpdate(listOf(p1, p2, p3, p4), 55L)
        touch.onPointerUpdate(listOf(p1, p2, p3, p4), 55L)
        trackpad.onPointerUpdate(listOf(p1, p2, p3), 75L)
        touch.onPointerUpdate(listOf(p1, p2, p3), 75L)
        trackpad.onPointerUpdate(listOf(p1, p2), 90L)
        touch.onPointerUpdate(listOf(p1, p2), 90L)
        trackpad.onPointerUpdate(listOf(p1), 105L)
        touch.onPointerUpdate(listOf(p1), 105L)
        trackpad.onPointerUpdate(emptyList(), 120L)
        touch.onPointerUpdate(emptyList(), 120L)

        assertEquals(1, pad.keyboardToggleCount)
        assertEquals(1, direct.keyboardToggleCount)
    }

    @Test
    fun fiveFingerTapDoesNotToggleKeyboard() {
        val points = listOf(
            Offset(50f, 40f),
            Offset(90f, 50f),
            Offset(140f, 40f),
            Offset(190f, 50f),
            Offset(240f, 40f),
        )
        val pad = FakeTrackpadHost()
        val direct = FakeDirectHost()
        val trackpad = pad.newController()
        val touch = direct.newController()
        trackpad.onFirstDown(points.first(), 10L)
        touch.onFirstDown(points.first(), 10L)
        trackpad.onPointerUpdate(points, 40L)
        touch.onPointerUpdate(points, 40L)
        trackpad.onPointerUpdate(emptyList(), 90L)
        touch.onPointerUpdate(emptyList(), 90L)
        assertEquals(0, pad.keyboardToggleCount)
        assertEquals(0, direct.keyboardToggleCount)
    }

    @Test
    fun fourFingerRecontactAfterLiftDoesNotToggleKeyboard() {
        val p1 = Offset(50f, 40f)
        val p2 = Offset(90f, 50f)
        val p3 = Offset(140f, 40f)
        val p4 = Offset(190f, 50f)
        val pad = FakeTrackpadHost()
        val direct = FakeDirectHost()
        val trackpad = pad.newController()
        val touch = direct.newController()

        trackpad.onFirstDown(p1, 10L)
        touch.onFirstDown(p1, 10L)
        trackpad.onPointerUpdate(listOf(p1, p2, p3, p4), 30L)
        touch.onPointerUpdate(listOf(p1, p2, p3, p4), 30L)
        trackpad.onPointerUpdate(listOf(p1, p2, p3), 50L)
        touch.onPointerUpdate(listOf(p1, p2, p3), 50L)
        trackpad.onPointerUpdate(listOf(p1, p2, p3, p4), 70L)
        touch.onPointerUpdate(listOf(p1, p2, p3, p4), 70L)
        trackpad.onPointerUpdate(emptyList(), 100L)
        touch.onPointerUpdate(emptyList(), 100L)

        assertEquals(0, pad.keyboardToggleCount)
        assertEquals(0, direct.keyboardToggleCount)
    }

    @Test
    fun abortedDragReleasesModifiersInTrackpadAndDirect() {
        val padHost = FakeTrackpadHost()
        val pad = padHost.newController(touchSlop = 8f, densityScale = 1f)
        pad.onFirstDown(Offset(100f, 100f), 0L)
        pad.onPointerUpdate(emptyList(), 30L)
        pad.onFirstDown(Offset(100f, 100f), 80L)
        pad.onPointerUpdate(listOf(Offset(140f, 100f)), 100L)
        assertEquals(PadGesture.Dragging, pad.mode)
        pad.onGestureFinally()
        assertTrue("L:up" in padHost.events)
        assertTrue("relMod" in padHost.events)

        val directHost = FakeDirectHost()
        val direct = directHost.newController(touchSlop = 8f, densityScale = 1f)
        direct.onFirstDown(Offset(100f, 100f), 0L)
        direct.onPointerUpdate(emptyList(), 30L)
        direct.onFirstDown(Offset(102f, 102f), 100L)
        direct.onPointerUpdate(listOf(Offset(140f, 100f)), 140L)
        assertEquals(DirectGesture.Drag, direct.mode)
        direct.onGestureFinally()
        assertTrue("L:up" in directHost.events)
        assertTrue("dragEnd" in directHost.events)
        assertTrue("relMod" in directHost.events)
    }

    @Test
    fun trackpadTapHapticFiresOnceOnConfirmedTapAndNotOnCancelDragOrSuppress() {
        // Confirmed tap flushes on timeout -> fires once
        val tapHost = FakeTrackpadHost()
        val tapCtrl = tapHost.newController()
        tapCtrl.onFirstDown(Offset(500f, 500f), 100L)
        assertTrue(tapCtrl.onPointerUpdate(emptyList(), 140L))
        assertEquals(0, tapHost.tapHapticCount)
        tapCtrl.onPendingTapTimeout(tapHost.scheduledToken!!)
        assertEquals(1, tapHost.tapHapticCount)

        // Cancelled pending tap -> zero
        val cancelHost = FakeTrackpadHost()
        val cancelCtrl = cancelHost.newController()
        cancelCtrl.onFirstDown(Offset(500f, 500f), 100L)
        assertTrue(cancelCtrl.onPointerUpdate(emptyList(), 140L))
        cancelCtrl.cancelPendingTap()
        assertEquals(0, cancelHost.tapHapticCount)

        // Double-tap-and-drag -> zero tap haptics
        val dragHost = FakeTrackpadHost()
        val dragCtrl = dragHost.newController()
        dragCtrl.onFirstDown(Offset(500f, 500f), 100L)
        dragCtrl.onPointerUpdate(emptyList(), 140L)
        dragCtrl.onFirstDown(Offset(504f, 502f), 220L)
        dragCtrl.onPointerUpdate(listOf(Offset(540f, 502f)), 260L)
        assertTrue(dragCtrl.onPointerUpdate(emptyList(), 320L))
        assertEquals(0, dragHost.tapHapticCount)
        assertEquals(1, dragHost.tapDragHapticCount)

        // Suppressed tap (braking scroll fling) -> zero
        val suppressHost = FakeTrackpadHost().apply { braking = true }
        val suppressCtrl = suppressHost.newController()
        suppressCtrl.onFirstDown(Offset(500f, 500f), 100L)
        assertTrue(suppressCtrl.onPointerUpdate(emptyList(), 140L))
        assertEquals(0, suppressHost.tapHapticCount)
    }

    @Test
    fun directTapHapticFiresOnceOnConfirmedTapAndNotOnPanZoomCancelOrSuppress() {
        // Confirmed short tap on video -> fires once
        val tapHost = FakeDirectHost()
        val tapCtrl = tapHost.newController()
        tapCtrl.onFirstDown(Offset(320f, 440f), 100L)
        assertTrue(tapCtrl.onPointerUpdate(emptyList(), 150L))
        assertEquals(0, tapHost.tapHapticCount)
        tapCtrl.onPendingTapTimeout(tapHost.scheduledToken!!)
        assertEquals(1, tapHost.tapHapticCount)

        // Single-finger pan -> zero
        val panHost = FakeDirectHost()
        val panCtrl = panHost.newController()
        panCtrl.onFirstDown(Offset(300f, 400f), 100L)
        panCtrl.onPointerUpdate(listOf(Offset(360f, 410f)), 130L)
        assertTrue(panCtrl.onPointerUpdate(emptyList(), 170L))
        assertEquals(0, panHost.tapHapticCount)

        // Two-finger pinch/zoom -> zero
        val zoomHost = FakeDirectHost()
        val zoomCtrl = zoomHost.newController()
        zoomCtrl.onFirstDown(Offset(200f, 400f), 100L)
        zoomCtrl.onPointerUpdate(listOf(Offset(200f, 400f), Offset(400f, 400f)), 110L)
        zoomCtrl.onPointerUpdate(listOf(Offset(140f, 400f), Offset(460f, 400f)), 150L)
        assertTrue(zoomCtrl.onPointerUpdate(emptyList(), 190L))
        assertEquals(0, zoomHost.tapHapticCount)

        // Suppressed tap (braking fling and off-video black bar) -> zero
        val brakeHost = FakeDirectHost().apply { braking = true }
        val brakeCtrl = brakeHost.newController()
        brakeCtrl.onFirstDown(Offset(320f, 440f), 100L)
        assertTrue(brakeCtrl.onPointerUpdate(emptyList(), 140L))
        assertEquals(0, brakeHost.tapHapticCount)

        val offVideoHost = FakeDirectHost()
        val offVideoCtrl = offVideoHost.newController()
        offVideoCtrl.onFirstDown(Offset(10f, 10f), 100L, onVideo = false)
        assertTrue(offVideoCtrl.onPointerUpdate(emptyList(), 140L))
        assertEquals(0, offVideoHost.tapHapticCount)

        // Cancelled/aborted gesture -> zero
        val cancelHost = FakeDirectHost()
        val cancelCtrl = cancelHost.newController()
        cancelCtrl.onFirstDown(Offset(320f, 440f), 100L)
        cancelCtrl.onGestureFinally()
        assertEquals(0, cancelHost.tapHapticCount)
    }

    @Test
    fun nativeTapTrackerEmitsOnlyCleanSingleFingerShortTap() {
        val tracker = NativeTapTracker(touchSlopPx = 24f, maxDurationMs = 300L)

        // Clean single-finger tap within slop and < 300ms -> emits NativeTap
        tracker.onDown(100f, 200f, 1000L, 1, isFinger = true, hasModifiers = false, norm = 0.25f to 0.5f, gesture = 7L)
        tracker.onMove(110f, 210f, 1)
        val tap = tracker.onUp(112f, 212f, 1180L, 1, norm = 0.26f to 0.51f)
        assertEquals(NativeTap(7L, Offset(0.26f, 0.51f)), tap)

        // Exceeds touch slop on move -> null
        tracker.onDown(100f, 200f, 2000L, 1, isFinger = true, hasModifiers = false, norm = 0.25f to 0.5f, gesture = 8L)
        tracker.onMove(130f, 200f, 1)
        assertNull(tracker.onUp(100f, 200f, 2100L, 1, norm = 0.25f to 0.5f))

        // Second finger joins -> null
        tracker.onDown(100f, 200f, 3000L, 1, isFinger = true, hasModifiers = false, norm = 0.25f to 0.5f, gesture = 9L)
        tracker.onMove(100f, 200f, 2)
        assertNull(tracker.onUp(100f, 200f, 3100L, 1, norm = 0.25f to 0.5f))

        // Duration >= 300ms -> null
        tracker.onDown(100f, 200f, 4000L, 1, isFinger = true, hasModifiers = false, norm = 0.25f to 0.5f, gesture = 10L)
        assertNull(tracker.onUp(100f, 200f, 4300L, 1, norm = 0.25f to 0.5f))

        // Canceled / off-video / non-finger / modifiers -> null
        tracker.onDown(100f, 200f, 5000L, 1, isFinger = true, hasModifiers = false, norm = 0.25f to 0.5f, gesture = 11L)
        tracker.cancel()
        assertNull(tracker.onUp(100f, 200f, 5050L, 1, norm = 0.25f to 0.5f))

        tracker.onDown(100f, 200f, 6000L, 1, isFinger = true, hasModifiers = false, norm = null, gesture = 12L)
        assertNull(tracker.onUp(100f, 200f, 6050L, 1, norm = 0.25f to 0.5f))

        tracker.onDown(100f, 200f, 7000L, 1, isFinger = false, hasModifiers = false, norm = 0.25f to 0.5f, gesture = 13L)
        assertNull(tracker.onUp(100f, 200f, 7050L, 1, norm = 0.25f to 0.5f))

        tracker.onDown(100f, 200f, 8000L, 1, isFinger = true, hasModifiers = true, norm = 0.25f to 0.5f, gesture = 14L)
        assertNull(tracker.onUp(100f, 200f, 8050L, 1, norm = 0.25f to 0.5f))
    }
}
