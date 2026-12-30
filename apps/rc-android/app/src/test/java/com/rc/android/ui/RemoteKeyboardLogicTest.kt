package com.rc.android.ui

import android.view.InputDevice
import android.view.KeyEvent
import com.rc.android.model.AppLayer
import com.rc.android.model.HINT_MAC_PERMISSION
import com.rc.android.model.HINT_NO_DISPLAY
import com.rc.android.model.HINT_RDP
import com.rc.android.model.RcUiState
import com.rc.android.model.SessionPhase
import com.rc.android.androidKeyToWindowsScan
import com.rc.android.shouldHandleMouseBackKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteKeyboardLogicTest {

    @Test
    fun rightMetaUsesItsOwnExtendedWindowsScanCode() {
        assertEquals(0xE05C, androidKeyToWindowsScan(KeyEvent.KEYCODE_META_RIGHT))
        assertEquals(0xE05B, androidKeyToWindowsScan(KeyEvent.KEYCODE_META_LEFT))
    }

    @Test
    fun discardingCompositionRetiresConnectionBeforeItsDelayedWorkCanReachNewField() {
        val connections = DirectImeConnections()
        val old = connections.generation
        val actions = mutableListOf<String>()
        val delayedRestart = { connections.runIfCurrent(old) { actions += "old restart" } }
        connections.replace {
            actions += "retire old"
            delayedRestart() // A synchronous callback during retirement is already stale.
        }
        connections.discard()
        val fresh = connections.generation
        connections.replace { actions += "retire fresh" }
        delayedRestart() // Old runnable dequeued after a fresh field opened.
        connections.runIfCurrent(fresh) { actions += "fresh input" }
        connections.discard()
        connections.discard()
        assertEquals(listOf("retire old", "fresh input", "retire fresh"), actions)
    }

    @Test
    fun replacingKeyboardOnSameRouteRetiresPreviousConnectionWithoutDiscardingRoute() {
        val connections = DirectImeConnections()
        val route = connections.generation
        val retired = mutableListOf<String>()
        connections.replace { retired += "first" }
        connections.replace { retired += "second" }
        assertEquals(listOf("first"), retired)
        assertEquals(route, connections.generation)
        connections.discard()
        assertEquals(listOf("first", "second"), retired)
    }

    @Test
    fun redundantDirectImeShowIsSkippedOnlyWhenImeIsVisibleAndConnectionIsLive() {
        assertTrue(shouldSkipRedundantDirectImeShow(imeVisible = true, hasLiveConnection = true))
        assertFalse(shouldSkipRedundantDirectImeShow(imeVisible = true, hasLiveConnection = false))
        assertFalse(shouldSkipRedundantDirectImeShow(imeVisible = false, hasLiveConnection = true))
        assertFalse(shouldSkipRedundantDirectImeShow(imeVisible = false, hasLiveConnection = false))
    }

    @Test
    fun draftEmptyBackspaceForwardsOnlyWhenBufferEmptyAndNotComposing() {
        assertTrue(shouldForwardDraftEmptyBackspace(textLength = 0, composingStart = -1, composingEnd = -1))
        assertFalse(shouldForwardDraftEmptyBackspace(textLength = 1, composingStart = -1, composingEnd = -1))
        assertFalse(shouldForwardDraftEmptyBackspace(textLength = 0, composingStart = 0, composingEnd = 1))
        assertFalse(shouldForwardDraftEmptyBackspace(textLength = 2, composingStart = 0, composingEnd = 2))
    }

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
        // External / alphabetic keyboard KEYCODE_BACK (tablet keyboards mapping Esc -> Back) forwards as ESC.
        assertTrue(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = 5,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = true,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_BACK,
                isAlphabeticOrExternal = true,
            ),
        )
        // Built-in non-alphabetic tablet Back / Volume keys remain local.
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
                isAlphabeticOrExternal = false,
            ),
        )
        assertFalse(
            shouldForwardHardwareKeyToRemote(
                isFullscreen = true,
                editTextFocused = false,
                deviceId = 5,
                hasDevice = true,
                isVirtualDevice = false,
                isKeyboardSource = true,
                flags = 0,
                keyCode = KeyEvent.KEYCODE_VOLUME_DOWN,
                isAlphabeticOrExternal = true,
            ),
        )
    }

    @Test
    fun mouseBackSideButtonRejectsComboDongleAndEscScanCode() {
        // Pure mouse side-button (non-alphabetic, scanCode != 1) -> handled as mouse back/right-click.
        assertTrue(shouldHandleMouseBackKey(scanCode = 275, keyboardType = InputDevice.KEYBOARD_TYPE_NONE))
        assertTrue(shouldHandleMouseBackKey(scanCode = 158, keyboardType = InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC))
        // Combo keyboard+mouse dongle (alphabetic) -> must fall through to keyboard Esc forwarding.
        assertFalse(shouldHandleMouseBackKey(scanCode = 158, keyboardType = InputDevice.KEYBOARD_TYPE_ALPHABETIC))
        // Hardware Esc scanCode == 1 -> never treated as mouse right-click.
        assertFalse(shouldHandleMouseBackKey(scanCode = 1, keyboardType = InputDevice.KEYBOARD_TYPE_NONE))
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

    @Test fun cancelledLateAndLongTapsNeverLockOrOpenStart() = withKeyboard {
        val b = binding(mac = false)
        val cancelled = b.press(Scan.ALT)!!
        b.release(Scan.ALT, true, cancelled)
        assertFalse(b.anyActive)
        tap(b, Scan.CTRL)
        val longWin = b.press(Scan.WIN)!!
        Thread.sleep(MODIFIER_LOCK_WINDOW_MS + 20L)
        b.release(Scan.WIN, false, longWin)
        tap(b, Scan.CTRL)
        assertFalse(b.anyActive)
        assertTrue(edges.isEmpty())
    }

    @Test fun heldButOffAndPresetsUseDifferentRustProjections() = withKeyboard {
        val b = binding()
        val finger = b.press(Scan.CTRL)!!
        assertTrue(b.anyActive)
        assertEquals(KeyBarModState.Off, b.states[Scan.CTRL])
        b.shortcut(46, listOf(Scan.CTRL, Scan.SHIFT))
        b.release(Scan.CTRL, false, finger)
        assertEquals(listOf(29 to true, 42 to true, 46 to true, 46 to false, 42 to false, 29 to false), edges)
        edges.clear()
        tap(b, Scan.CTRL); assertTrue(tap(b, Scan.CTRL))
        b.shortcut(46, listOf(Scan.CTRL))
        assertEquals(listOf(29 to true, 46 to true, 46 to false), edges)
        assertEquals(KeyBarModState.Locked, b.states[Scan.CTRL])
        tap(b, Scan.CTRL)
        assertEquals(29 to false, edges.last())
    }

    @Test fun globalReleaseDoesNotReplayUpsOrRetargetOldFingers() = withKeyboard {
        val b = binding()
        tap(b, Scan.CTRL); tap(b, Scan.CTRL)
        val w = b.keyDown(17)!!
        val finger = b.press(Scan.ALT)!!
        edges.clear()
        b.forgetReleased()
        b.repeat(17, w); b.keyUp(17, w); b.release(Scan.ALT, false, finger)
        assertFalse(b.anyActive)
        b.retire()
        val next = binding()
        val newPress = next.press(Scan.ALT)!!
        next.release(Scan.ALT, false, finger)
        assertEquals(KeyBarModState.Off, next.states[Scan.ALT])
        next.release(Scan.ALT, false, newPress)
        assertEquals(KeyBarModState.Armed, next.states[Scan.ALT])
        assertTrue(edges.isEmpty())
    }

    @Test fun keyboardRequiresActiveForegroundConnectedFullscreenEvenWhenRemoteLocked() {
        val live = RcUiState(layer = AppLayer.Fullscreen, sessionPhase = SessionPhase.Connected,
            sessionToken = 77)
        assertTrue(live.allowsKeyboard(77, 77, true))
        assertTrue(live.copy(remoteLocked = true).allowsKeyboard(77, 77, true))
        assertFalse(live.allowsKeyboard(77, 77, false))
        assertFalse(live.allowsKeyboard(77, 76, true))
        assertFalse(live.allowsKeyboard(76, 77, true))
        for (blocked in listOf(live.copy(layer = AppLayer.Hub), live.copy(sessionPhase = SessionPhase.WaitingConsent),
            live.copy(sessionPhase = SessionPhase.Paused), live.copy(sessionPhase = SessionPhase.Disconnected),
            live.copy(nativeInputForeground = false)))
            assertFalse(blocked.allowsKeyboard(77, 77, true))
    }

    @Test fun controllerInputRequiresAnInteractiveVideoEvenWhenWindowFocusIsRetained() {
        val live = RcUiState(layer = AppLayer.Fullscreen, sessionPhase = SessionPhase.Connected,
            sessionToken = 77, hasFirstFrame = true)
        assertTrue(live.interactiveVideo)
        for (blocked in listOf(live.copy(controlPage = "root"), live.copy(createDisplayOpen = true),
            live.copy(hasFirstFrame = false), live.copy(hintCode = HINT_RDP), live.copy(hintCode = HINT_NO_DISPLAY),
            live.copy(hintCode = HINT_MAC_PERMISSION), live.copy(virtualKbmOpen = true))) {
            assertFalse(blocked.interactiveVideo)
        }
        assertTrue(live.copy(virtualKbmOpen = true, virtualKbmRiskNoticeAcknowledged = true).interactiveVideo)
    }

    @Test fun revokedBindingCannotSendCompanionRepeatUpOrText() = withKeyboard {
        val b = binding()
        val w = b.keyDown(17)!!
        allowed = false
        edges.clear()
        b.repeat(17, w); b.keyUp(17, w); b.shortcut(46)
        assertNull(b.commit(7) { error("revoked editor submitted text") })
        assertNull(b.press(Scan.SHIFT))
        assertTrue(edges.isEmpty())
    }

    @Test
    fun shortcutCharactersUsePcScansWithoutTurningDisplayGlyphsIntoKeys() {
        val rows = listOf("qwertyuiop[]" to 0x10, "asdfghjkl;'`" to 0x1E, "zxcvbnm,./" to 0x2C, "1234567890-=" to 0x02)
        for ((row, start) in rows) row.forEachIndexed { i, c ->
            assertEquals(start + i, charToScan(c))
            assertEquals(start + i, charToScan(c.uppercaseChar()))
        }
        assertEquals(0x2B, charToScan('\\'))
        assertEquals(Scan.SPACE, charToScan(' '))
        assertEquals(Scan.ENTER, charToScan('\n'))
        assertEquals(Scan.TAB, charToScan('\t'))
        for (c in "←→↑↓⌘中文!\r") assertEquals(0, charToScan(c))
    }

    @Test
    fun windowsShortcutPoolAndCustomPunctuationAndRepeatCurveMatchSpec() {
        val byId = ALL_MORPH_KEYS.associateBy { it.id }
        assertEquals(listOf(Scan.CTRL, Scan.SHIFT), byId.getValue("redo_shift").mods)
        assertEquals(0x2C, byId.getValue("redo_shift").scan)
        assertEquals(listOf(Scan.WIN), byId.getValue("win_space").mods)
        assertEquals(Scan.SPACE, byId.getValue("win_space").scan)
        assertEquals(listOf(Scan.WIN), byId.getValue("win_up").mods)
        assertEquals(Scan.UP, byId.getValue("win_up").scan)
        assertEquals(listOf(Scan.CTRL), byId.getValue("ctrl_tab").mods)
        assertEquals(Scan.TAB, byId.getValue("ctrl_tab").scan)

        // Default shortcut bar order remains unchanged (D1 deferred).
        assertEquals(listOf("copy", "paste", "enter", "bksp", "all", "del", "undo"), DEFAULT_MORPH_KEY_IDS)

        // Custom builder includes punctuation keys with valid PC set-1 scan codes.
        val choiceByLabel = CUSTOM_KEY_CHOICES.associateBy { it.label }
        for (ch in ",./;'[]\\`-=") {
            val choice = choiceByLabel[ch.toString()]
            assertTrue("Missing punctuation choice $ch", choice != null && choice.scan != 0)
        }

        // Unified key-repeat curve: 320ms initial, then 110 - step*11 floored at 55ms.
        assertEquals(320L, KEY_REPEAT_INITIAL_DELAY_MS)
        assertEquals(110L, keyRepeatIntervalMs(0))
        assertEquals(99L, keyRepeatIntervalMs(1))
        assertEquals(55L, keyRepeatIntervalMs(5))
        assertEquals(55L, keyRepeatIntervalMs(20))
    }

    @Test fun repeatOverlappingKeysAndAtomicTapEndOnlyAtLastRelease() = withKeyboard {
        val b = binding()
        tap(b, Scan.SHIFT)
        val w = b.keyDown(17)!!
        val d = b.keyDown(32)!!
        b.repeat(17, w)
        b.shortcut(46)
        b.keyUp(17, w)
        assertEquals(KeyBarModState.Armed, b.states[Scan.SHIFT])
        b.repeat(17, w)
        b.keyUp(32, d)
        assertEquals(listOf(42 to true, 17 to true, 32 to true, 17 to true, 46 to true, 46 to false,
            17 to false, 32 to false, 42 to false), edges)
        assertFalse(b.anyActive)
    }

    @Test fun collapseOnlyReleasesHeldKeysAndConsumedOneShots() = withKeyboard {
        val b = binding()
        tap(b, Scan.CTRL); tap(b, Scan.CTRL)
        tap(b, Scan.SHIFT)
        val w = b.keyDown(17)!!
        tap(b, Scan.ALT)
        edges.clear()
        b.collapse()
        b.repeat(17, w); b.keyUp(17, w)
        assertEquals(listOf(17 to false, 42 to false), edges)
        assertEquals(KeyBarModState.Locked, b.states[Scan.CTRL])
        assertEquals(KeyBarModState.Armed, b.states[Scan.ALT])
        b.releaseAll()
        assertEquals(29 to false, edges.last())
        assertFalse(b.anyActive)
    }

    @Test fun imeChordUsesOnlyTheSubmittingEditorAndKeepsUnmappedUnicodeWhole() = withKeyboard {
        val b = binding()
        val old = b.editor("open_direct")!!
        tap(b, 0xE01D)
        val late = nativeCommit(old, "x")!!
        b.editor("hide")
        val current = b.editor("open_direct")!!
        assertNotEquals(old, current)
        assertNull(nativeCommit(old, "x"))
        assertNull(b.commit(old) { error("retired generation reached the core") })
        assertTrue(b.anyActive)
        val patch = nativeCommit(current, "c😀中")!!
        assertEquals(KeyboardCommit.Chord, b.commit(current) {
            deliver(b, late)
            b.acceptChord(token + 1, current, "z")
            deliver(b, patch)
            true
        })
        assertEquals(listOf(0xE01D to true, 46 to true, 46 to false, 0xE01D to false), edges)
        assertEquals(listOf("😀中"), text)
        edges.clear(); text.clear()
        b.commit(current) { deliver(b, late); b.acceptChord(token + 1, current, "z"); true }
        deliver(b, patch)
        assertTrue(edges.isEmpty()); assertTrue(text.isEmpty())
        assertEquals("plain", nativeCommit(current, "plain")!!["text"])
    }
}
