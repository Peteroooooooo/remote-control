package com.rc.android.input

import android.view.InputDevice
import android.view.MotionEvent
import com.rc.android.model.HostCursor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ExternalMouseControllerTest {

    private class SynthTrace {
        val wheel = SyntheticTouchWheelRecognizer()
        val sent = mutableListOf<Pair<Int, Boolean>>()
        var canForward = true
        var device = 0
        var pointers = 1
        var source = InputDevice.SOURCE_TOUCHSCREEN
        var tool = MotionEvent.TOOL_TYPE_UNKNOWN
        var buttons = 0
        var flags = 0
        var x = 50f
        var density = 1f
        private var y = 0f
        fun down(): Boolean {
            y = 0f
            return wheel.onDown(canForward, device, pointers, source, tool, buttons, flags, x, y)
        }
        fun move(dy: Float): Boolean {
            y += dy
            return wheel.onMoveSample(canForward, device, pointers, source, tool, buttons, flags, x, y, density) { d, h ->
                sent += d to h
            }
        }
    }

    @Test
    fun syntheticWheelPairsTwoHalvesPerNotchInEitherDirection() {
        for (sign in listOf(-1, 1)) with(SynthTrace()) {
            repeat(10) { notch ->
                assertTrue(down())
                assertTrue(move(sign * 32f))
                assertTrue(move(0f))
                assertEquals(notch, sent.size)
                assertTrue(move(sign * 32f))
                assertTrue(move(0f))
                assertTrue(wheel.onUpOrCancel())
                assertEquals(List(notch + 1) { sign * 120 to false }, sent)
            }
        }
    }

    @Test
    fun syntheticWheelReplaysContinuousTabletBurstUsingRoundedPhysicalSteps() {
        for (sign in listOf(-1, 1)) with(SynthTrace()) {
            density = 2.98f // SCMR-W09: half = round(32 * 2.98) = 95px
            assertTrue(down())
            x += 1f
            for (step in listOf(93f, 97f, 190f, 188f, 192f, 0f)) assertTrue(move(sign * step))
            assertTrue(wheel.onUpOrCancel())
            assertEquals(List(4) { sign * 120 to false }, sent)
        }
    }

    @Test
    fun syntheticWheelRequiresTwoMatchingHalvesBeforeAnyOutput() {
        for (steps in listOf(listOf(32f), listOf(64f, 32f, 32f), listOf(32f, -32f, -32f),
            listOf(32f, 35f, 32f, 32f))) with(SynthTrace()) {
            assertTrue(down())
            steps.forEach { assertTrue(move(it)) }
            assertTrue(wheel.onUpOrCancel())
            assertFalse(move(32f))
            assertFalse(wheel.onUpOrCancel())
            assertTrue(sent.isEmpty())
        }
    }

    @Test
    fun syntheticWheelRejectsOtherInputsAndConsumesInvalidatedContactsUntilEnd() {
        val changes = listOf<SynthTrace.() -> Unit>({ device = 1 }, { pointers = 2 },
            { source = InputDevice.SOURCE_MOUSE }, { tool = MotionEvent.TOOL_TYPE_FINGER },
            { buttons = MotionEvent.BUTTON_PRIMARY }, { flags = 0x800 }, { canForward = false })
        for (change in changes) {
            with(SynthTrace()) {
                change()
                assertFalse(down())
                assertFalse(move(32f))
                assertFalse(wheel.onUpOrCancel())
            }
            with(SynthTrace()) {
                assertTrue(down())
                assertTrue(move(32f))
                assertTrue(move(32f))
                change()
                assertTrue(move(64f))
                canForward = true; device = 0; pointers = 1; source = InputDevice.SOURCE_TOUCHSCREEN
                tool = MotionEvent.TOOL_TYPE_UNKNOWN; buttons = 0; flags = 0
                assertTrue(move(64f))
                assertTrue(wheel.onUpOrCancel())
                assertEquals(listOf(120 to false), sent)
            }
        }
    }

    @Test
    fun syntheticWheelDiscardsDriftAndNeverCarriesHalfStepsAcrossContacts() = with(SynthTrace()) {
        assertTrue(down())
        assertTrue(move(32f))
        x += 1.5f
        assertTrue(move(32f))
        x -= 1.5f
        assertTrue(move(32f))
        assertTrue(sent.isEmpty())
        assertTrue(down()) // fresh DOWN replaces an aborted contact, even without its UP
        assertTrue(move(32f))
        assertTrue(down())
        assertTrue(move(-32f))
        assertTrue(sent.isEmpty())
        assertTrue(move(-32f))
        wheel.reset()
        assertFalse(move(-64f))
        assertEquals(listOf(-120 to false), sent)
    }

    @Test
    fun confirmedSyntheticWheelPairsNewDirectionAndFullStepsClearAnyPendingHalf() = with(SynthTrace()) {
        assertTrue(down())
        listOf(32f, 32f, 32f, -32f, -32f, 32f, -64f, 32f).forEach { assertTrue(move(it)) }
        assertTrue(wheel.onUpOrCancel())
        assertEquals(listOf(120 to false, -120 to false, -120 to false), sent)
    }

    @Test
    fun wheelSourceChecksTheMouseBitsWithoutBroadeningPointerAdmission() {
        for (source in listOf(InputDevice.SOURCE_MOUSE, InputDevice.SOURCE_MOUSE_RELATIVE,
            InputDevice.SOURCE_MOUSE or InputDevice.SOURCE_TOUCHPAD)) {
            assertTrue(isMouseWheelSource(source))
            assertEquals(false, isExternalPointerSource(source, MotionEvent.TOOL_TYPE_UNKNOWN))
        }
        for (source in listOf(0, InputDevice.SOURCE_TOUCHSCREEN, InputDevice.SOURCE_TOUCHPAD,
            InputDevice.SOURCE_ROTARY_ENCODER, InputDevice.SOURCE_JOYSTICK)) {
            assertEquals(false, isMouseWheelSource(source))
        }
    }

    @Test
    fun wheelAddsFractionsIndependentlyAndDropsOnlyTheReversingRemainder() {
        val wheel = WheelAxisAccumulator()
        val sent = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { d, h -> sent += d to h }
        val step = 0.75f / 120f
        assertTrue(wheel.add(step, -step, send))
        assertTrue(sent.isEmpty())
        assertTrue(wheel.add(-step, -step, send))
        assertEquals(listOf(-1 to false), sent)
        assertTrue(wheel.add(-step, step, send))
        assertTrue(wheel.add(0f, step, send))
        assertEquals(listOf(-1 to false, -1 to true, 1 to false), sent)
        wheel.reset()
        assertTrue(wheel.add(-step, step, send))
        assertEquals(3, sent.size)
    }

    @Test
    fun wheelIgnoresInvalidAxesWithoutLosingTheOtherAxisOrItsCarry() {
        val wheel = WheelAxisAccumulator()
        val sent = mutableListOf<Pair<Int, Boolean>>()
        fun add(h: Float, v: Float) = wheel.add(h, v) { d, horizontal -> sent += d to horizontal }
        assertEquals(false, add(0f, -0f))
        assertEquals(false, add(Float.NaN, Float.POSITIVE_INFINITY))
        assertTrue(add(0.5f / 120f, -1f))
        assertTrue(add(Float.NEGATIVE_INFINITY, 2f))
        assertTrue(add(0.5f / 120f, Float.NaN))
        assertEquals(listOf(-120 to false, 240 to false, 1 to true), sent)
        sent.clear()
        assertTrue(add(Float.MAX_VALUE, -Float.MAX_VALUE))
        assertTrue(add(1f, -1f))
        assertEquals(listOf(Int.MAX_VALUE to true, Int.MIN_VALUE to false, 120 to true, -120 to false), sent)
    }

    @Test
    fun externalPointerSourcesKeepTouchscreensAndPensOnTheirOwnPath() {
        val mouse = InputDevice.SOURCE_MOUSE
        val pad = mouse or InputDevice.SOURCE_TOUCHPAD
        val screen = InputDevice.SOURCE_TOUCHSCREEN
        for (source in listOf(mouse, pad, screen, InputDevice.SOURCE_TOUCHPAD)) {
            for (tool in listOf(MotionEvent.TOOL_TYPE_MOUSE, MotionEvent.TOOL_TYPE_FINGER,
                MotionEvent.TOOL_TYPE_STYLUS, MotionEvent.TOOL_TYPE_ERASER, MotionEvent.TOOL_TYPE_UNKNOWN)) {
                val expected = (source == mouse || source == pad) &&
                    (tool == MotionEvent.TOOL_TYPE_MOUSE || tool == MotionEvent.TOOL_TYPE_FINGER)
                assertEquals("source=$source tool=$tool", expected, isExternalPointerSource(source, tool))
            }
        }
    }

    @Test
    fun buttonlessFingerContactNeverCreatesLeftButPhysicalClickStillWorks() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }
        state.onPress(emptySet(), 1L, send, allowEmptyPrimaryFallback = false)
        state.onRelease(false, emptySet(), 2L, send)
        assertTrue(events.isEmpty())
        state.onPress(setOf(ExternalMouseButtons.HOST_LEFT), 3L, send, allowEmptyPrimaryFallback = false)
        state.onRelease(false, emptySet(), 4L, send)
        assertEquals(listOf(0 to true, 0 to false), events)
    }

    @Test
    fun touchpadScrollUsesSeparateFactorsSignedRemaindersAndGestureReset() {
        val scroll = TouchpadScrollAccumulator()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { d, h -> events += d to h }
        fun add(x: Float, y: Float) = scroll.add(x, y, 120f, 240f, send)
        add(.75f, 1.5f)
        assertTrue(events.isEmpty())
        add(.75f, 1.5f)
        assertEquals(listOf(1), events.filter { it.second }.map { it.first })
        assertEquals(listOf(-1), events.filterNot { it.second }.map { it.first })
        add(-2f, -4f)
        scroll.reset()
        add(-.75f, -1.5f)
        assertEquals(listOf(1, -1), events.filter { it.second }.map { it.first })
        assertEquals(listOf(-1, 1), events.filterNot { it.second }.map { it.first })
    }

    @Test
    fun relativeBatchesKeepSubpixelMotionSplitAtWireLimitAndResetOnRelease() {
        val sent = mutableListOf<Pair<Int, Int>>()
        val delta = MouseDeltas { x, y -> sent += x to y }
        delta.add(0.5f, -0.75f)
        delta.add(0.75f, -0.75f)
        delta.reset()
        delta.add(0.75f, -0.5f)
        delta.add(40_000f, -40_000f)
        assertEquals(listOf(1 to -1, 32767 to -32768, 7233 to -7232), sent)
        sent.clear()
        delta.add(Float.MAX_VALUE, -Float.MAX_VALUE)
        assertEquals(List(4) { 32767 to -32768 }, sent)
    }

    @Test
    fun buttonFlagsPreserveAllMasksAndReuseTheEmptySet() {
        for (mask in 0..31) {
            fun bit(index: Int) = (mask and (1 shl index)) != 0
            val buttons = ExternalMouseButtons.fromFlags(bit(0), bit(1), bit(2), bit(3), bit(4))
            assertEquals((0..4).filter { bit(it) }, buttons.toList())
            if (mask == 0) assertSame(emptySet<Int>(), buttons)
        }
    }

    @Test
    fun rightClickPressDragReleaseSendsWindowsRightButton() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }

        val right = ExternalMouseButtons.fromFlags(
            primary = false,
            secondary = true,
            tertiary = false,
            back = false,
            forward = false,
        )
        state.onPress(right, nowMs = 1000L, sendMouseButton = send)
        state.onMove(pressed = true, buttons = right, nowMs = 1016L, sendMouseButton = send)
        state.onRelease(stillPressed = false, buttons = emptySet(), nowMs = 1050L, sendMouseButton = send)

        assertEquals(
            listOf(
                ExternalMouseButtons.HOST_RIGHT to true,
                ExternalMouseButtons.HOST_RIGHT to false,
            ),
            events,
        )
        assertTrue(state.currentHeldButtons().isEmpty())
    }

    @Test
    fun chordedLeftAndRightButtonsSyncCleanly() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }

        state.onPress(setOf(ExternalMouseButtons.HOST_LEFT), nowMs = 100L, sendMouseButton = send)
        state.onMove(
            pressed = true,
            buttons = setOf(ExternalMouseButtons.HOST_LEFT, ExternalMouseButtons.HOST_RIGHT),
            nowMs = 120L,
            sendMouseButton = send,
        )
        state.onMove(
            pressed = true,
            buttons = setOf(ExternalMouseButtons.HOST_RIGHT),
            nowMs = 140L,
            sendMouseButton = send,
        )
        state.onRelease(stillPressed = false, buttons = emptySet(), nowMs = 160L, sendMouseButton = send)

        assertEquals(
            listOf(
                ExternalMouseButtons.HOST_LEFT to true,
                ExternalMouseButtons.HOST_RIGHT to true,
                ExternalMouseButtons.HOST_LEFT to false,
                ExternalMouseButtons.HOST_RIGHT to false,
            ),
            events,
        )
    }

    @Test
    fun middleAndSideButtonsMapToCorrectHostCodes() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }

        val middle = ExternalMouseButtons.fromFlags(false, false, true, false, false)
        val x1 = ExternalMouseButtons.fromFlags(false, false, false, true, false)
        val x2 = ExternalMouseButtons.fromFlags(false, false, false, false, true)

        state.onPress(middle, 100L, send)
        state.onRelease(false, emptySet(), 120L, send)
        state.onPress(x1, 200L, send)
        state.onRelease(false, emptySet(), 220L, send)
        state.onPress(x2, 300L, send)
        state.onRelease(false, emptySet(), 320L, send)

        assertEquals(
            listOf(
                ExternalMouseButtons.HOST_MIDDLE to true,
                ExternalMouseButtons.HOST_MIDDLE to false,
                ExternalMouseButtons.HOST_X1 to true,
                ExternalMouseButtons.HOST_X1 to false,
                ExternalMouseButtons.HOST_X2 to true,
                ExternalMouseButtons.HOST_X2 to false,
            ),
            events,
        )
    }

    @Test
    fun emptyButtonMaskOnPressFallsBackToLeftClick() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }

        state.onPress(emptySet(), 100L, send)
        state.onRelease(false, emptySet(), 120L, send)

        assertEquals(
            listOf(
                ExternalMouseButtons.HOST_LEFT to true,
                ExternalMouseButtons.HOST_LEFT to false,
            ),
            events,
        )
    }

    @Test
    fun systemSynthesizedBackKeyAfterRightClickMotionIsSwallowedWithoutDoubleClick() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }

        state.onPress(setOf(ExternalMouseButtons.HOST_RIGHT), nowMs = 1000L, sendMouseButton = send)
        state.onRelease(stillPressed = false, buttons = emptySet(), nowMs = 1030L, sendMouseButton = send)

        // Android ViewRootImpl synthesizes KEYCODE_BACK right after BUTTON_SECONDARY release
        assertTrue(state.handleMouseBackKey(isDown = true, isRepeat = false, nowMs = 1040L, sendMouseButton = send))
        assertTrue(state.handleMouseBackKey(isDown = false, isRepeat = false, nowMs = 1045L, sendMouseButton = send))

        assertEquals(
            listOf(
                ExternalMouseButtons.HOST_RIGHT to true,
                ExternalMouseButtons.HOST_RIGHT to false,
            ),
            events,
        )
    }

    @Test
    fun romBackKeyOnlyMouseRightClickTranslatesToWindowsRightClick() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }

        // Some Android ROMs emit only KEYCODE_BACK from SOURCE_MOUSE for right-click
        assertTrue(state.handleMouseBackKey(isDown = true, isRepeat = false, nowMs = 5000L, sendMouseButton = send))
        assertTrue(state.handleMouseBackKey(isDown = true, isRepeat = true, nowMs = 5100L, sendMouseButton = send))
        assertTrue(state.handleMouseBackKey(isDown = false, isRepeat = false, nowMs = 5150L, sendMouseButton = send))

        assertEquals(
            listOf(
                ExternalMouseButtons.HOST_RIGHT to true,
                ExternalMouseButtons.HOST_RIGHT to false,
            ),
            events,
        )
    }

    @Test
    fun releaseAllReleasesHeldAndSyntheticButtons() {
        val state = ExternalMouseState()
        val events = mutableListOf<Pair<Int, Boolean>>()
        val send: (Int, Boolean) -> Unit = { b, d -> events += b to d }

        state.onPress(setOf(ExternalMouseButtons.HOST_RIGHT), nowMs = 100L, sendMouseButton = send)
        state.releaseAll(send)

        assertEquals(
            listOf(
                ExternalMouseButtons.HOST_RIGHT to true,
                ExternalMouseButtons.HOST_RIGHT to false,
            ),
            events,
        )
        assertTrue(state.currentHeldButtons().isEmpty())
    }

    @Test
    fun cursorPositionPrecedingRecoveredShapeRemainsAvailableWithoutAnotherMove() {
        fun presentation(relative: Boolean, shape: Boolean) = gameMouseCursor(false, relative, false, shape)
        // The host sends Hidden, releases relative mode, then sends the new position BEFORE Use/Shape.
        assertEquals(GameMouseCursor.HIDDEN, presentation(relative = true, shape = false))
        val position = HostCursor(true, 4096, 61439)
        assertEquals(GameMouseCursor.HIDDEN, presentation(relative = false, shape = false))
        assertEquals(GameMouseCursor.SESSION, presentation(relative = false, shape = true))
        assertEquals(4096f / 65535f, position.normX, 0f)
        assertEquals(61439f / 65535f, position.normY, 0f)
    }

    @Test
    fun touchTrackpadIgnoresRelativeAndRestoresHiddenOnlyAfterMotion() {
        fun cursor(shape: Boolean, moved: Boolean, armed: Boolean = false, touch: Boolean = true) =
            gameMouseCursor(armed, true, true, shape, touch, moved)

        assertEquals(GameMouseCursor.SESSION, cursor(shape = true, moved = false))
        assertEquals(GameMouseCursor.HIDDEN, cursor(shape = false, moved = false))
        assertEquals(GameMouseCursor.SESSION, cursor(shape = false, moved = true))
        assertEquals(GameMouseCursor.HIDDEN, cursor(shape = true, moved = true, armed = true))
        assertEquals(GameMouseCursor.NATIVE, cursor(shape = false, moved = true, touch = false))
        assertEquals(GameMouseCursor.SESSION, gameMouseCursor(false, false, false, false, true, true))
        assertEquals(GameMouseCursor.HIDDEN, gameMouseCursor(false, false, false, false, false, true))
    }

    @Test
    fun deniedCaptureReturnsToVisibleAbsoluteInputUntilTheNextHostLock() {
        val policy = AutoGameMousePolicy()
        fun sync(lock: Boolean) = policy.sync(lock, externalMouseActive = true, available = true, armed = false)
        fun cursor(armed: Boolean) = gameMouseCursor(armed, true, policy.suppressed, shapeVisible = false)
        assertEquals(AutoGameMouseAction.START_AUTO, sync(true))
        assertEquals(GameMouseCursor.HIDDEN, cursor(armed = true))
        policy.onSystemRelease() // timed-out request cleaned up before notifying its owner
        policy.onManualRelease(remoteActive = true)
        assertEquals(GameMouseCursor.NATIVE, cursor(armed = false))
        repeat(3) { assertEquals(AutoGameMouseAction.NONE, sync(true)) }
        assertEquals(AutoGameMouseAction.NONE, sync(false))
        assertEquals(AutoGameMouseAction.START_AUTO, sync(true))
        assertEquals(GameMouseCursor.HIDDEN, cursor(armed = true))
    }

    @Test
    fun lateCaptureNotificationsDoNotReviveOrCancelAnotherRequest() {
        assertEquals(CaptureNotice.REJECT, captureNotice(true, validTarget = false, previouslyGranted = false))
        assertEquals(CaptureNotice.IGNORE, captureNotice(false, validTarget = true, previouslyGranted = false))
        assertEquals(CaptureNotice.GRANT, captureNotice(true, validTarget = true, previouslyGranted = false))
        assertEquals(CaptureNotice.LOSS, captureNotice(false, validTarget = true, previouslyGranted = true))
    }

    @Test
    fun autoGameMousePolicyOnlyTriggersForExternalMouseAndRespectsSuppression() {
        val policy = AutoGameMousePolicy()

        // Pure touch (no external mouse) must never auto-capture.
        assertEquals(
            AutoGameMouseAction.NONE,
            policy.sync(remoteActive = true, externalMouseActive = false, available = true, armed = false),
        )

        // External mouse active + remote locked -> auto start.
        assertEquals(
            AutoGameMouseAction.START_AUTO,
            policy.sync(remoteActive = true, externalMouseActive = true, available = true, armed = false),
        )
        assertEquals(false, policy.manual)

        // Manual release while remote is still locked suppresses re-grabbing.
        policy.onManualRelease(remoteActive = true)
        assertEquals(
            AutoGameMouseAction.NONE,
            policy.sync(remoteActive = true, externalMouseActive = true, available = true, armed = false),
        )

        // Remote unlock clears suppression, so the next remote lock auto-starts again.
        assertEquals(
            AutoGameMouseAction.NONE,
            policy.sync(remoteActive = false, externalMouseActive = true, available = true, armed = false),
        )
        assertEquals(
            AutoGameMouseAction.START_AUTO,
            policy.sync(remoteActive = true, externalMouseActive = true, available = true, armed = false),
        )

        // Remote unlock stops an auto-started capture.
        assertEquals(
            AutoGameMouseAction.STOP_AUTO,
            policy.sync(remoteActive = false, externalMouseActive = true, available = true, armed = true),
        )
    }

    @Test
    fun transientReleaseClearsManualCaptureButAllowsAutoCaptureWhenAvailableAgain() {
        val policy = AutoGameMousePolicy()
        policy.onManualStart()
        policy.onSystemRelease()
        assertEquals(false, policy.manual)
        assertEquals(false, policy.suppressed)
        assertEquals(AutoGameMouseAction.NONE, policy.sync(true, true, available = false, armed = false))
        assertEquals(AutoGameMouseAction.START_AUTO, policy.sync(true, true, available = true, armed = false))
    }

    @Test
    fun userReleaseStaysSuppressedAcrossTransientCleanupUntilRemoteUnlock() {
        val policy = AutoGameMousePolicy()
        policy.onManualStart()
        policy.onManualRelease(remoteActive = true)
        policy.onSystemRelease()
        assertTrue(policy.suppressed)
        assertEquals(AutoGameMouseAction.NONE, policy.sync(true, true, available = true, armed = false))
        policy.sync(false, true, available = true, armed = false)
        assertEquals(AutoGameMouseAction.START_AUTO, policy.sync(true, true, available = true, armed = false))
    }

    @Test
    fun armedGameMouseAlwaysHidesCursor() {
        assertEquals(GameMouseCursor.HIDDEN, gameMouseCursor(armed = true, relative = true, absoluteFallback = false, shapeVisible = false))
        assertEquals(GameMouseCursor.HIDDEN, gameMouseCursor(armed = true, relative = false, absoluteFallback = false, shapeVisible = true))
        assertEquals(GameMouseCursor.HIDDEN, gameMouseCursor(armed = true, relative = true, absoluteFallback = true, shapeVisible = true))
    }

    @Test
    fun autoGameMousePolicyKeepsPureManualFallbackAndReleasesWhenStartedDuringHostLock() {
        val policy = AutoGameMousePolicy()
        // Pure manual capture when host is not locked stays manual and armed.
        policy.onManualStart(remoteActive = false)
        assertTrue(policy.manual)
        assertEquals(
            AutoGameMouseAction.NONE,
            policy.sync(remoteActive = false, externalMouseActive = true, available = true, armed = true),
        )
        // Manual capture started while host is already locked behaves like auto-managed and unlocks when host unlocks.
        policy.onManualStart(remoteActive = true)
        assertEquals(false, policy.manual)
        assertEquals(false, policy.suppressed)
        assertEquals(
            AutoGameMouseAction.STOP_AUTO,
            policy.sync(remoteActive = false, externalMouseActive = true, available = true, armed = true),
        )
    }
}
