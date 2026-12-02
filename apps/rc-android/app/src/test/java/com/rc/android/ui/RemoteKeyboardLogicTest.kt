package com.rc.android.ui

import android.view.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteKeyboardLogicTest {

    @Test
    fun hardwareKeyDispatchRejectsSoftKeyboardDeviceZeroAndFocusedEditText() {
        // Real external hardware keyboard in fullscreen with no EditText focused -> forward.
        assertTrue(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = 5,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = true,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_DEL,
            ),
        )
        // Draft EditText holds focus -> never steal Backspace or typing from local draft.
        assertFalse(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = true,
                deviceId = 5,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = true,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_DEL,
            ),
        )
        // OEM IME 5/6-arg KeyEvent uses deviceId = 0 -> never hijack even if device 0 is non-virtual.
        assertFalse(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = 0,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = true,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_DEL,
            ),
        )
        // Soft keyboard flag set -> never hijack.
        assertFalse(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = 5,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = true,
                flags = KeyEvent.FLAG_SOFT_KEYBOARD,
                keyCode = KeyEvent.KEYCODE_DEL,
            ),
        )
        // Virtual device or non-keyboard source -> never hijack.
        assertFalse(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = -1,
                hasDevice = true,
                isVirtualDevice = true,
                isKeyboardSource = true,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_DEL,
            ),
        )
        assertFalse(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = 5,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = false,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_DEL,
            ),
        )
        // System navigation / volume keys remain local.
        assertFalse(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = 5,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = true,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_BACK,
            ),
        )
    }

    @Test
    fun computeDraftDeleteRangeHandlesCursorSelectionEmojiAndInvalidSelection() {
        // Cursor at end of "12#" -> deletes '#'.
        assertEquals(DraftDeleteSpan(2, 3), computeDraftDeleteRange("12#", 3, 3, forward = false))
        // Reversed or normal selection covering "12#" -> deletes whole selection.
        assertEquals(DraftDeleteSpan(0, 3), computeDraftDeleteRange("12#", 0, 3, forward = false))
        assertEquals(DraftDeleteSpan(0, 3), computeDraftDeleteRange("12#", 3, 0, forward = false))
        assertEquals(DraftDeleteSpan(0, 3), computeDraftDeleteRange("12#", 0, 3, forward = true))
        // Cursor at index 0 -> Backspace does nothing, Forward-Delete removes '1'.
        assertNull(computeDraftDeleteRange("12#", 0, 0, forward = false))
        assertEquals(DraftDeleteSpan(0, 1), computeDraftDeleteRange("12#", 0, 0, forward = true))
        // Invalid selection (-1, -1) -> safely deletes trailing/leading char instead of sticking.
        assertEquals(DraftDeleteSpan(2, 3), computeDraftDeleteRange("12#", -1, -1, forward = false))
        assertEquals(DraftDeleteSpan(0, 1), computeDraftDeleteRange("12#", -1, -1, forward = true))
        // Surrogate pair emoji (2 UTF-16 code units) deleted as a single code point.
        val emojiText = "a\uD83D\uDE00"
        assertEquals(DraftDeleteSpan(1, 3), computeDraftDeleteRange(emojiText, 3, 3, forward = false))
        assertEquals(DraftDeleteSpan(1, 3), computeDraftDeleteRange(emojiText, 1, 1, forward = true))
        // Empty text -> null.
        assertNull(computeDraftDeleteRange("", 0, 0, forward = false))
    }

    @Test
    fun selectedRangeForDeleteSurroundingRemovesSelectionWhenImeCallsDeleteSurrounding() {
        // "12#" fully selected (0..3) and OEM IME calls deleteSurroundingText(1, 0) -> delete 0..3.
        assertEquals(
            DraftDeleteSpan(0, 3),
            selectedRangeForDeleteSurrounding(textLength = 3, rawSelStart = 0, rawSelEnd = 3, beforeLength = 1, afterLength = 0),
        )
        // Reversed selection (3..1) -> normalized to 1..3.
        assertEquals(
            DraftDeleteSpan(1, 3),
            selectedRangeForDeleteSurrounding(textLength = 3, rawSelStart = 3, rawSelEnd = 1, beforeLength = 1, afterLength = 0),
        )
        // Collapsed cursor -> return null so standard BaseInputConnection handles surrounding deletion.
        assertNull(
            selectedRangeForDeleteSurrounding(textLength = 3, rawSelStart = 3, rawSelEnd = 3, beforeLength = 1, afterLength = 0),
        )
        // Zero lengths -> no-op.
        assertNull(
            selectedRangeForDeleteSurrounding(textLength = 3, rawSelStart = 0, rawSelEnd = 3, beforeLength = 0, afterLength = 0),
        )
    }
}
