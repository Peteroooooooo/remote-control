package com.rc.android.input

import android.os.Build
import android.view.InputDevice
import android.view.MotionEvent
import kotlin.math.abs
import kotlin.math.roundToInt

internal fun isExternalPointerSource(source: Int, toolType: Int): Boolean =
    source and InputDevice.SOURCE_MOUSE == InputDevice.SOURCE_MOUSE &&
        (toolType == MotionEvent.TOOL_TYPE_MOUSE || toolType == MotionEvent.TOOL_TYPE_FINGER)

internal fun isExternalPointerEvent(ev: MotionEvent): Boolean =
    isExternalPointerSource(ev.source, ev.getToolType(0))

internal fun MotionEvent.isTouchpadPinch(): Boolean =
    Build.VERSION.SDK_INT >= 34 && classification == MotionEvent.CLASSIFICATION_PINCH

internal fun MotionEvent.hostButtons(): Set<Int> {
    fun has(bit: Int) = buttonState and bit != 0
    return ExternalMouseButtons.fromFlags(has(MotionEvent.BUTTON_PRIMARY), has(MotionEvent.BUTTON_SECONDARY),
        has(MotionEvent.BUTTON_TERTIARY), has(MotionEvent.BUTTON_BACK), has(MotionEvent.BUTTON_FORWARD))
}

internal fun isMouseWheelSource(source: Int): Boolean =
    (source and InputDevice.SOURCE_MOUSE == InputDevice.SOURCE_MOUSE) ||
        (source and InputDevice.SOURCE_MOUSE_RELATIVE == InputDevice.SOURCE_MOUSE_RELATIVE)

internal class WheelAxisAccumulator {
    private var h = 0f
    private var v = 0f

    fun add(hAxis: Float, vAxis: Float, sendWheel: (Int, Boolean) -> Unit): Boolean {
        val hasH = hAxis.isFinite() && hAxis != 0f
        val hasV = vAxis.isFinite() && vAxis != 0f
        fun accumulate(axis: Float, remainder: Float, horizontal: Boolean): Float {
            val carry = if ((axis > 0f) == (remainder > 0f)) remainder else 0f
            val total = (axis * 120f + carry).coerceIn(Int.MIN_VALUE.toFloat(), Int.MAX_VALUE.toFloat())
            val delta = total.toInt()
            if (delta != 0) sendWheel(delta, horizontal)
            return total - delta
        }
        if (hasH) h = accumulate(hAxis, h, true)
        if (hasV) v = accumulate(vAxis, v, false)
        return hasH || hasV
    }

    fun reset() { h = 0f; v = 0f }
}

/** Some Huawei devices encode a wheel notch as two fixed-X 32dp touchscreen steps. */
internal class SyntheticTouchWheelRecognizer {
    private enum class Phase { Idle, Candidate, Confirmed, Aborted }
    private var phase = Phase.Idle
    private var anchorX = 0f
    private var lastY = 0f
    private var pendingHalfSign = 0

    fun isCandidateSignature(deviceId: Int, pointerCount: Int, source: Int, toolType: Int, buttonState: Int, flags: Int) =
        deviceId == 0 && pointerCount == 1 && source and InputDevice.SOURCE_TOUCHSCREEN == InputDevice.SOURCE_TOUCHSCREEN &&
            toolType == MotionEvent.TOOL_TYPE_UNKNOWN && buttonState == 0 && flags and 0x800 == 0

    fun onDown(canForward: Boolean, deviceId: Int, pointerCount: Int, source: Int, toolType: Int, buttonState: Int,
        flags: Int, x: Float, y: Float): Boolean {
        reset()
        if (!canForward || !isCandidateSignature(deviceId, pointerCount, source, toolType, buttonState, flags)) return false
        phase = Phase.Candidate
        anchorX = x
        lastY = y
        return true
    }

    // An invalid sample stops output, not ownership: never hand half a contact to the tap/drag path.
    private fun abort() {
        phase = Phase.Aborted
        pendingHalfSign = 0
    }

    fun onMoveSample(canForward: Boolean, deviceId: Int, pointerCount: Int, source: Int, toolType: Int, buttonState: Int,
        flags: Int, x: Float, y: Float, density: Float, sendWheel: (Int, Boolean) -> Unit): Boolean {
        if (phase == Phase.Idle) return false
        if (phase == Phase.Aborted) return true
        if (!canForward || !isCandidateSignature(deviceId, pointerCount, source, toolType, buttonState, flags) ||
            !density.isFinite() || density <= 0f || !y.isFinite() || abs(x - anchorX) !in 0f..1f) {
            abort()
            return true
        }
        val dy = y - lastY
        lastY = y
        val dist = abs(dy)
        if (dist < 1f) return true
        val half = (32f * density).roundToInt().coerceAtLeast(1)
        val sign = if (dy > 0f) 1 else -1
        val halfStep = abs(dist - half) <= 2f
        when {
            phase == Phase.Confirmed && abs(dist - 2 * half) <= 2f -> Unit
            halfStep && pendingHalfSign == sign -> phase = Phase.Confirmed
            halfStep && (pendingHalfSign == 0 || phase == Phase.Confirmed) -> {
                pendingHalfSign = sign
                return true
            }
            else -> { abort(); return true }
        }
        pendingHalfSign = 0
        sendWheel(sign * 120, false)
        return true
    }

    fun onUpOrCancel(): Boolean {
        if (phase == Phase.Idle) return false
        reset()
        return true
    }

    fun onMotionEvent(ev: MotionEvent, canForward: Boolean, density: Float, sendWheel: (Int, Boolean) -> Unit): Boolean =
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> onDown(canForward, ev.deviceId, ev.pointerCount, ev.source,
                ev.getToolType(0), ev.buttonState, ev.flags, ev.x, ev.y)
            MotionEvent.ACTION_MOVE -> if (phase == Phase.Idle) false else {
                fun sample(x: Float, y: Float) = onMoveSample(canForward, ev.deviceId, ev.pointerCount, ev.source,
                    ev.getToolType(0), ev.buttonState, ev.flags, x, y, density, sendWheel)
                for (i in 0 until ev.historySize) sample(ev.getHistoricalX(0, i), ev.getHistoricalY(0, i))
                sample(ev.x, ev.y)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> onUpOrCancel()
            MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> (phase != Phase.Idle).also { if (it) abort() }
            else -> phase != Phase.Idle
        }

    fun reset() {
        phase = Phase.Idle
        pendingHalfSign = 0
        anchorX = 0f
        lastY = 0f
    }
}

internal class TouchpadScrollAccumulator {
    private var x = 0f
    private var y = 0f

    fun add(dxPx: Float, dyPx: Float, hFactor: Float, vFactor: Float, sendWheel: (Int, Boolean) -> Unit) {
        x += 120f * dxPx / (if (hFactor > 0f) hFactor else 1f)
        y -= 120f * dyPx / (if (vFactor > 0f) vFactor else 1f)
        val h = x.toInt()
        val v = y.toInt()
        x -= h
        y -= v
        if (h != 0) sendWheel(h, true)
        if (v != 0) sendWheel(v, false)
    }

    fun reset() { x = 0f; y = 0f }
}

/**
 * Pure state machine for external Bluetooth / USB mouse input on Android.
 *
 * Host mouse button indices match `apps/remote-control/src/inject.rs` and `apps/rc-ios`:
 * - 0: Left (primary)
 * - 1: Right (secondary)
 * - 2: Middle (tertiary)
 * - 3: X1 (back)
 * - 4: X2 (forward)
 *
 * Handles:
 * 1. Exact button-set diffing for single clicks, drags, and chorded multi-button presses.
 * 2. Fallback to left click when a mouse reports an empty button mask on ACTION_DOWN.
 * 3. Deduplicating / translating Android OEM `KEYCODE_BACK` (and `KEYCODE_FORWARD`) events
 *    emitted from `InputDevice.SOURCE_MOUSE` so right-clicking never exits Fullscreen to Hub
 *    and ROMs that only emit `KEYCODE_BACK` for mouse right-click still trigger Windows right-click.
 */
object ExternalMouseButtons {
    const val HOST_LEFT = 0
    const val HOST_RIGHT = 1
    const val HOST_MIDDLE = 2
    const val HOST_X1 = 3
    const val HOST_X2 = 4

    private val byMask = Array(1 shl (HOST_X2 + 1)) { mask ->
        if (mask == 0) emptySet() else buildSet {
            for (b in HOST_LEFT..HOST_X2) if (mask and (1 shl b) != 0) add(b)
        }
    }

    internal fun forMask(mask: Int): Set<Int> = byMask[mask]

    fun fromFlags(
        primary: Boolean,
        secondary: Boolean,
        tertiary: Boolean,
        back: Boolean,
        forward: Boolean,
    ): Set<Int> {
        val mask = (if (primary) 1 shl HOST_LEFT else 0) or
            (if (secondary) 1 shl HOST_RIGHT else 0) or
            (if (tertiary) 1 shl HOST_MIDDLE else 0) or
            (if (back) 1 shl HOST_X1 else 0) or (if (forward) 1 shl HOST_X2 else 0)
        return forMask(mask)
    }
}

class ExternalMouseState(
    private val backKeyDedupWindowMs: Long = 300L,
) {
    private var heldMask = 0
    private val heldButtons get() = ExternalMouseButtons.forMask(heldMask)
    private var lastSecondaryOrBackMotionMs: Long = Long.MIN_VALUE / 4
    private var lastForwardMotionMs: Long = Long.MIN_VALUE / 4
    private var syntheticRightKeyDown: Boolean = false
    private var syntheticForwardKeyDown: Boolean = false

    fun currentHeldButtons(): Set<Int> = heldButtons

    fun recordSecondaryOrBackMotion(nowMs: Long) {
        lastSecondaryOrBackMotionMs = nowMs
    }

    fun recordForwardMotion(nowMs: Long) {
        lastForwardMotionMs = nowMs
    }

    private fun syncButtons(
        target: Set<Int>,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        var next = 0
        for (b in ExternalMouseButtons.HOST_LEFT..ExternalMouseButtons.HOST_X2) {
            if (b in target) next = next or (1 shl b)
        }
        require(target.size == Integer.bitCount(next)) { "Unknown host mouse button: $target" }
        val released = heldMask and next.inv()
        val pressed = next and heldMask.inv()
        for (b in ExternalMouseButtons.HOST_LEFT..ExternalMouseButtons.HOST_X2) {
            if (released and (1 shl b) != 0) sendMouseButton(b, false)
        }
        for (b in ExternalMouseButtons.HOST_LEFT..ExternalMouseButtons.HOST_X2) {
            if (pressed and (1 shl b) != 0) sendMouseButton(b, true)
        }
        heldMask = next
    }

    fun onPress(
        buttons: Set<Int>,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
        allowEmptyPrimaryFallback: Boolean = true,
    ) {
        if (ExternalMouseButtons.HOST_RIGHT in buttons || ExternalMouseButtons.HOST_X1 in buttons) {
            lastSecondaryOrBackMotionMs = nowMs
        }
        if (ExternalMouseButtons.HOST_X2 in buttons) {
            lastForwardMotionMs = nowMs
        }
        val effective = if (allowEmptyPrimaryFallback && buttons.isEmpty()) ExternalMouseButtons.forMask(1 shl ExternalMouseButtons.HOST_LEFT) else buttons
        syncButtons(effective, sendMouseButton)
    }

    fun onMove(
        pressed: Boolean,
        buttons: Set<Int>,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        if (ExternalMouseButtons.HOST_RIGHT in buttons || ExternalMouseButtons.HOST_X1 in buttons) {
            lastSecondaryOrBackMotionMs = nowMs
        }
        if (ExternalMouseButtons.HOST_X2 in buttons) {
            lastForwardMotionMs = nowMs
        }
        if (pressed) {
            if (buttons.isNotEmpty() && buttons != heldButtons) {
                syncButtons(buttons, sendMouseButton)
            }
        } else if (heldButtons.isNotEmpty()) {
            syncButtons(emptySet(), sendMouseButton)
        }
    }

    fun onRelease(
        stillPressed: Boolean,
        buttons: Set<Int>,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        if (
            ExternalMouseButtons.HOST_RIGHT in heldButtons ||
            ExternalMouseButtons.HOST_X1 in heldButtons ||
            ExternalMouseButtons.HOST_RIGHT in buttons ||
            ExternalMouseButtons.HOST_X1 in buttons
        ) {
            lastSecondaryOrBackMotionMs = nowMs
        }
        if (ExternalMouseButtons.HOST_X2 in heldButtons || ExternalMouseButtons.HOST_X2 in buttons) {
            lastForwardMotionMs = nowMs
        }
        val target = if (!stillPressed) emptySet() else buttons
        syncButtons(target, sendMouseButton)
    }

    /**
     * Handles `KeyEvent.KEYCODE_BACK` originating from `InputDevice.SOURCE_MOUSE` while in
     * Fullscreen. Always returns `true` so a mouse button never kicks the user back to Hub.
     *
     * - If a real `BUTTON_SECONDARY` / `BUTTON_BACK` MotionEvent was recently handled, this
     *   system-synthesized Back key is swallowed to avoid double-clicking.
     * - Otherwise (ROMs/mice that map right-click exclusively to `KEYCODE_BACK`), translates
     *   the key press/release into Windows right-click (`button = 1`).
     */
    fun handleMouseBackKey(
        isDown: Boolean,
        isRepeat: Boolean,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ): Boolean {
        if (isDown) {
            if (isRepeat) return true
            val recentMotion = (nowMs - lastSecondaryOrBackMotionMs) in 0L..backKeyDedupWindowMs
            val alreadyHeld =
                ExternalMouseButtons.HOST_RIGHT in heldButtons ||
                    ExternalMouseButtons.HOST_X1 in heldButtons
            if (recentMotion || alreadyHeld) {
                return true
            }
            if (!syntheticRightKeyDown) {
                syntheticRightKeyDown = true
                sendMouseButton(ExternalMouseButtons.HOST_RIGHT, true)
            }
            return true
        } else {
            if (syntheticRightKeyDown) {
                syntheticRightKeyDown = false
                sendMouseButton(ExternalMouseButtons.HOST_RIGHT, false)
            }
            return true
        }
    }

    fun handleMouseForwardKey(
        isDown: Boolean,
        isRepeat: Boolean,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ): Boolean {
        if (isDown) {
            if (isRepeat) return true
            val recentMotion = (nowMs - lastForwardMotionMs) in 0L..backKeyDedupWindowMs
            val alreadyHeld = ExternalMouseButtons.HOST_X2 in heldButtons
            if (recentMotion || alreadyHeld) {
                return true
            }
            if (!syntheticForwardKeyDown) {
                syntheticForwardKeyDown = true
                sendMouseButton(ExternalMouseButtons.HOST_X2, true)
            }
            return true
        } else {
            if (syntheticForwardKeyDown) {
                syntheticForwardKeyDown = false
                sendMouseButton(ExternalMouseButtons.HOST_X2, false)
            }
            return true
        }
    }

    fun releaseAll(sendMouseButton: (Int, Boolean) -> Unit) {
        if (heldButtons.isNotEmpty()) {
            syncButtons(emptySet(), sendMouseButton)
        }
        if (syntheticRightKeyDown) {
            syntheticRightKeyDown = false
            sendMouseButton(ExternalMouseButtons.HOST_RIGHT, false)
        }
        if (syntheticForwardKeyDown) {
            syntheticForwardKeyDown = false
            sendMouseButton(ExternalMouseButtons.HOST_X2, false)
        }
    }
}
