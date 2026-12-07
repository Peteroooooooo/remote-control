package com.rc.android.ui

/**
 * Pure, unit-testable state machine for Android external-mouse pointer capture (game look mode).
 *
 * Keeps automatic cursor-hidden engagement, manual toggle, user-unlock suppression,
 * expected programmatic release (focus loss / Hub exit), and sub-pixel delta accumulation
 * deterministic and decoupled from Android View/Activity APIs.
 */
data class PointerCaptureDecision(
    val shouldCapture: Boolean,
    val clearManual: Boolean,
)

class PointerCaptureStateMachine {
    var manualLocked: Boolean = false
        private set
    var autoSuppressed: Boolean = false
        private set
    var expectedRelease: Boolean = false
        private set
    var suppressNextEscUp: Boolean = false
        private set
    var remainderX: Float = 0f
        private set
    var remainderY: Float = 0f
        private set

    fun evaluate(
        isFullscreen: Boolean,
        hasWindowFocus: Boolean,
        cursorVisible: Boolean,
        editTextFocused: Boolean,
        hasExternalMouse: Boolean,
    ): PointerCaptureDecision {
        if (cursorVisible) {
            autoSuppressed = false
        }
        val clearManual = !isFullscreen
        if (clearManual) {
            manualLocked = false
        }
        val autoEligible = !cursorVisible && !autoSuppressed && !editTextFocused && hasExternalMouse
        val shouldCapture = isFullscreen && hasWindowFocus && (manualLocked || autoEligible)
        return PointerCaptureDecision(shouldCapture = shouldCapture, clearManual = clearManual)
    }

    fun markExpectedRelease() {
        expectedRelease = true
    }

    /** Returns `true` if caller should request capture, `false` if caller should release capture. */
    fun toggle(currentlyCaptured: Boolean, cursorVisible: Boolean): Boolean {
        return if (currentlyCaptured) {
            manualLocked = false
            if (!cursorVisible) {
                autoSuppressed = true
            }
            expectedRelease = true
            false
        } else {
            autoSuppressed = false
            manualLocked = true
            true
        }
    }

    fun onCaptureChanged(hasCapture: Boolean, cursorVisible: Boolean) {
        if (!hasCapture) {
            val wasExpected = expectedRelease
            expectedRelease = false
            remainderX = 0f
            remainderY = 0f
            if (!wasExpected && !cursorVisible) {
                autoSuppressed = true
            }
            manualLocked = false
        }
    }

    fun consumeEscapeDown(repeatCount: Int, currentlyCaptured: Boolean): Boolean {
        if (repeatCount == 0 && currentlyCaptured) {
            suppressNextEscUp = true
            return true
        }
        return suppressNextEscUp
    }

    fun consumeEscapeUp(): Boolean {
        if (suppressNextEscUp) {
            suppressNextEscUp = false
            return true
        }
        return false
    }

    fun accumulateDelta(rawDx: Float, rawDy: Float): Pair<Int, Int> {
        if (!rawDx.isFinite() || !rawDy.isFinite()) return 0 to 0
        val sumX = remainderX + rawDx
        val sumY = remainderY + rawDy
        val dx = sumX.toInt()
        val dy = sumY.toInt()
        remainderX = sumX - dx
        remainderY = sumY - dy
        return dx to dy
    }

    fun resetRemainders() {
        remainderX = 0f
        remainderY = 0f
    }
}
