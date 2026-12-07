package com.rc.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PointerCaptureLogicTest {

    @Test
    fun autoCapturesInFullscreenWhenCursorHiddenWithExternalMouse() {
        val sm = PointerCaptureStateMachine()
        assertFalse(sm.evaluate(true, true, cursorVisible = true, editTextFocused = false, hasExternalMouse = true).shouldCapture)
        assertTrue(sm.evaluate(true, true, cursorVisible = false, editTextFocused = false, hasExternalMouse = true).shouldCapture)
        // Does not steal focus while typing in EditText.
        assertFalse(sm.evaluate(true, true, cursorVisible = false, editTextFocused = true, hasExternalMouse = true).shouldCapture)
        // Does not auto-capture without an external mouse.
        assertFalse(sm.evaluate(true, true, cursorVisible = false, editTextFocused = false, hasExternalMouse = false).shouldCapture)
    }

    @Test
    fun focusLossExpectedReleaseDoesNotSuppressFutureAutoCapture() {
        val sm = PointerCaptureStateMachine()
        assertTrue(sm.evaluate(true, true, cursorVisible = false, editTextFocused = false, hasExternalMouse = true).shouldCapture)
        sm.markExpectedRelease()
        sm.onCaptureChanged(hasCapture = false, cursorVisible = false)
        assertFalse(sm.autoSuppressed)
        // Returning to foreground re-engages auto capture while cursor is still hidden.
        assertTrue(sm.evaluate(true, true, cursorVisible = false, editTextFocused = false, hasExternalMouse = true).shouldCapture)
    }

    @Test
    fun userUnlockSuppressesAutoCaptureUntilCursorReappears() {
        val sm = PointerCaptureStateMachine()
        assertFalse(sm.toggle(currentlyCaptured = true, cursorVisible = false))
        assertTrue(sm.autoSuppressed)
        sm.onCaptureChanged(hasCapture = false, cursorVisible = false)
        assertFalse(sm.evaluate(true, true, cursorVisible = false, editTextFocused = false, hasExternalMouse = true).shouldCapture)
        // Cursor reappears -> suppression clears -> hiding again re-engages.
        assertFalse(sm.evaluate(true, true, cursorVisible = true, editTextFocused = false, hasExternalMouse = true).shouldCapture)
        assertFalse(sm.autoSuppressed)
        assertTrue(sm.evaluate(true, true, cursorVisible = false, editTextFocused = false, hasExternalMouse = true).shouldCapture)
    }

    @Test
    fun escapeConsumesPairedDownRepeatAndUpOnlyWhenLocked() {
        val sm = PointerCaptureStateMachine()
        assertFalse(sm.consumeEscapeDown(repeatCount = 0, currentlyCaptured = false))
        assertFalse(sm.consumeEscapeUp())

        assertTrue(sm.consumeEscapeDown(repeatCount = 0, currentlyCaptured = true))
        assertTrue(sm.consumeEscapeDown(repeatCount = 1, currentlyCaptured = false))
        assertTrue(sm.consumeEscapeUp())
        assertFalse(sm.consumeEscapeUp())
    }

    @Test
    fun accumulatesFractionalDeltasAndIgnoresNonFinite() {
        val sm = PointerCaptureStateMachine()
        assertEquals(0 to 0, sm.accumulateDelta(0.4f, -0.4f))
        assertEquals(0 to 0, sm.accumulateDelta(Float.NaN, Float.POSITIVE_INFINITY))
        assertEquals(1 to -1, sm.accumulateDelta(0.6f, -0.6f))
    }
}
