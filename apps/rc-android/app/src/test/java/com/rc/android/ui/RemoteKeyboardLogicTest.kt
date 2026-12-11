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

    @Test
    fun globalReleaseForgetsLockedArmedAndInFlightFingersWithoutExtraPackets() {
        val states = mutableMapOf<Int, KeyBarModState>()
        val keys = mutableListOf<Pair<Int, Boolean>>()
        val taps = mutableListOf<Int>()
        val sm = ModifierStateMachine(states, { scan, down -> keys += scan to down }, { taps += it })

        sm.onModifierDown(Scan.CTRL)
        assertTrue(sm.onModifierLongPress(Scan.CTRL)) // Locked finger remains down.
        sm.onModifierDown(Scan.SHIFT)
        sm.onModifierUp(Scan.SHIFT) // Armed.
        sm.onModifierDown(Scan.ALT)
        sm.promoteHeldModifiersForChord() // HoldChord on the wire.
        sm.onModifierDown(Scan.WIN) // Pending long press.
        assertEquals(listOf(Scan.CTRL to true, Scan.ALT to true), keys)

        sm.resetAfterGlobalRelease()
        sm.resetAfterGlobalRelease() // Repeated focus-loss notification.
        assertFalse(sm.hasActiveModifier())
        assertFalse(sm.onModifierLongPress(Scan.WIN)) // Late timeout/lifts have no effect.
        for (scan in listOf(Scan.WIN, Scan.ALT, Scan.CTRL)) sm.onModifierUp(scan)
        sm.fireKey(Scan.TAB)
        sm.releaseAll() // Disposal must not queue stale KeyUps.
        assertEquals(listOf(Scan.TAB), taps)
        assertEquals(listOf(Scan.CTRL to true, Scan.ALT to true), keys)
        assertFalse(sm.hasActiveModifier())

        // A real new press after focus returns must send a fresh wire-down.
        sm.onModifierDown(Scan.CTRL)
        assertTrue(sm.onModifierLongPress(Scan.CTRL))
        assertEquals(listOf(Scan.CTRL to true, Scan.ALT to true, Scan.CTRL to true), keys)
    }

    @Test
    fun oldGestureCannotAlterNewPressOfSameModifierAfterGlobalRelease() {
        val states = mutableMapOf<Int, KeyBarModState>()
        val keys = mutableListOf<Pair<Int, Boolean>>()
        val sm = ModifierStateMachine(states, { scan, down -> keys += scan to down }, {})

        val oldGesture = sm.onModifierDown(Scan.CTRL)
        sm.resetAfterGlobalRelease()
        val newGesture = sm.onModifierDown(Scan.CTRL)
        assertFalse(sm.onModifierLongPress(Scan.CTRL, oldGesture))
        sm.onModifierUp(Scan.CTRL, gesture = oldGesture)
        assertTrue(keys.isEmpty())

        assertTrue(sm.onModifierLongPress(Scan.CTRL, newGesture))
        sm.onModifierUp(Scan.CTRL, gesture = newGesture)
        assertEquals(KeyBarModState.Locked, states[Scan.CTRL])
        assertEquals(listOf(Scan.CTRL to true), keys)
    }

    @Test
    fun modifierShortTapArmsWithoutPrematureKeyDownAndCancelsCleanly() {
        val states = mutableMapOf<Int, KeyBarModState>()
        val events = mutableListOf<String>()
        val sm = ModifierStateMachine(
            states = states,
            onSendKey = { scan, down -> events += "key($scan,${if (down) "D" else "U"})" },
            onTapKey = { scan -> events += "tap($scan)" },
        )

        // Tap Alt once -> Armed locally, zero wire packets (no Alt menu focus hijack).
        sm.onModifierDown(Scan.ALT)
        sm.onModifierUp(Scan.ALT)
        assertEquals(KeyBarModState.Armed, states[Scan.ALT])
        assertTrue(events.isEmpty())

        // Tap Alt again -> cancels cleanly back to Off, still zero wire packets.
        sm.onModifierDown(Scan.ALT)
        sm.onModifierUp(Scan.ALT)
        assertEquals(KeyBarModState.Off, states[Scan.ALT])
        assertTrue(events.isEmpty())

        // Tap Ctrl once -> Armed -> tap C -> atomic Ctrl Down, tap C, Ctrl Up -> Off.
        sm.onModifierDown(Scan.CTRL)
        sm.onModifierUp(Scan.CTRL)
        sm.fireKey(0x2E) // C
        assertEquals(
            listOf("key(${Scan.CTRL},D)", "tap(${0x2E})", "key(${Scan.CTRL},U)"),
            events,
        )
        assertEquals(KeyBarModState.Off, states[Scan.CTRL])
    }

    @Test
    fun modifierLongPressLocksUntilNextTapAndTwoHandedHoldChordNeverLocks() {
        val states = mutableMapOf<Int, KeyBarModState>()
        val events = mutableListOf<String>()
        val sm = ModifierStateMachine(
            states = states,
            onSendKey = { scan, down -> events += "key($scan,${if (down) "D" else "U"})" },
            onTapKey = { scan -> events += "tap($scan)" },
        )

        // Long press Ctrl -> Locked + immediate KeyDown; stays held across C and V until unlocked.
        sm.onModifierDown(Scan.CTRL)
        assertTrue(sm.onModifierLongPress(Scan.CTRL))
        sm.onModifierUp(Scan.CTRL)
        assertEquals(KeyBarModState.Locked, states[Scan.CTRL])
        sm.fireKey(0x2E) // C
        sm.fireKey(0x2F) // V
        assertEquals(KeyBarModState.Locked, states[Scan.CTRL])
        // Unlock with a single tap
        sm.onModifierDown(Scan.CTRL)
        sm.onModifierUp(Scan.CTRL)
        assertEquals(KeyBarModState.Off, states[Scan.CTRL])
        assertEquals(
            listOf("key(${Scan.CTRL},D)", "tap(${0x2E})", "tap(${0x2F})", "key(${Scan.CTRL},U)"),
            events,
        )

        // Two-handed hold Alt + tap Tab x3 + lift Alt -> HoldChord, never locks even if 350ms passes!
        events.clear()
        sm.onModifierDown(Scan.ALT)
        sm.fireKey(Scan.TAB)
        assertFalse(sm.onModifierLongPress(Scan.ALT))
        sm.fireKey(Scan.TAB)
        sm.fireKey(Scan.TAB)
        sm.onModifierUp(Scan.ALT)
        assertEquals(KeyBarModState.Off, states[Scan.ALT])
        assertEquals(
            listOf(
                "key(${Scan.ALT},D)",
                "tap(${Scan.TAB})",
                "tap(${Scan.TAB})",
                "tap(${Scan.TAB})",
                "key(${Scan.ALT},U)",
            ),
            events,
        )
    }

    @Test
    fun winKeyShortTapOpensStartMenuAndLongPressOrHoldChordsWorkCleanly() {
        val states = mutableMapOf<Int, KeyBarModState>()
        val events = mutableListOf<String>()
        val sm = ModifierStateMachine(
            states = states,
            onSendKey = { scan, down -> events += "key($scan,${if (down) "D" else "U"})" },
            onTapKey = { scan -> events += "tap($scan)" },
        )

        // Short tap Win -> atomic Start Menu tap, stays Off.
        sm.onModifierDown(Scan.WIN)
        sm.onModifierUp(Scan.WIN)
        assertEquals(listOf("tap(${Scan.WIN})"), events)
        assertEquals(KeyBarModState.Off, states[Scan.WIN] ?: KeyBarModState.Off)

        // Long press Win -> Armed with zero packets -> tap again cancels with zero packets.
        events.clear()
        sm.onModifierDown(Scan.WIN)
        assertTrue(sm.onModifierLongPress(Scan.WIN))
        sm.onModifierUp(Scan.WIN)
        assertEquals(KeyBarModState.Armed, states[Scan.WIN])
        assertTrue(events.isEmpty())
        sm.onModifierDown(Scan.WIN)
        sm.onModifierUp(Scan.WIN)
        assertEquals(KeyBarModState.Off, states[Scan.WIN])
        assertTrue(events.isEmpty())

        // Long press Win -> Armed -> tap D -> atomic Win+D -> Off.
        sm.onModifierDown(Scan.WIN)
        assertTrue(sm.onModifierLongPress(Scan.WIN))
        sm.onModifierUp(Scan.WIN)
        sm.fireKey(0x20) // D
        assertEquals(
            listOf("key(${Scan.WIN},D)", "tap(${0x20})", "key(${Scan.WIN},U)"),
            events,
        )
        assertEquals(KeyBarModState.Off, states[Scan.WIN])

        // Two-handed hold Win + tap E -> live chord, no Start Menu on lift.
        events.clear()
        sm.onModifierDown(Scan.WIN)
        sm.fireKey(0x12) // E
        assertFalse(sm.onModifierLongPress(Scan.WIN))
        sm.onModifierUp(Scan.WIN)
        assertEquals(
            listOf("key(${Scan.WIN},D)", "tap(${0x12})", "key(${Scan.WIN},U)"),
            events,
        )
        assertEquals(KeyBarModState.Off, states[Scan.WIN])
    }
}
