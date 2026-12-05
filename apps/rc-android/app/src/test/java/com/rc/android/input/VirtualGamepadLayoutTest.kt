package com.rc.android.input

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VirtualGamepadLayoutTest {

    @Test
    fun defaultsCoverAllControlsWithinSafeBounds() {
        for (compact in listOf(true, false)) {
            val cfg = VirtualGamepadLayoutConfig.defaultFor(compact)
            assertTrue(cfg.alpha in VirtualGamepadLayoutConfig.MIN_ALPHA..VirtualGamepadLayoutConfig.MAX_ALPHA)
            for (id in GamepadControlId.entries) {
                val p = cfg.placement(id)
                assertTrue("${id.key} x out of bounds: ${p.x}", p.x in 0.04f..0.96f)
                assertTrue("${id.key} y out of bounds: ${p.y}", p.y in 0.06f..0.94f)
                assertTrue("${id.key} scale out of bounds: ${p.scale}", p.scale in ControlPlacement.MIN_SCALE..ControlPlacement.MAX_SCALE)
            }
        }
    }

    @Test
    fun jsonRoundTripPreservesCustomizationsAndClampsOutOfRange() {
        val original = VirtualGamepadLayoutConfig.defaultLandscape()
            .withAlpha(0.62f)
            .copy(haptic = false)
            .withControl(GamepadControlId.ABXY, ControlPlacement(0.84f, 0.66f, 1.35f, true))
            .withControl(GamepadControlId.RIGHT_STICK, ControlPlacement(0.70f, 0.75f, 0.80f, false))
            .withControl(GamepadControlId.L3, ControlPlacement(0.10f, 0.50f, 1.10f, true))

        val parsed = VirtualGamepadLayoutConfig.fromJson(original.toJson(), compact = false)
        assertEquals(0.62f, parsed.alpha, 0.001f)
        assertFalse(parsed.haptic)
        assertEquals(0.84f, parsed.placement(GamepadControlId.ABXY).x, 0.001f)
        assertEquals(1.35f, parsed.placement(GamepadControlId.ABXY).scale, 0.001f)
        assertFalse(parsed.placement(GamepadControlId.RIGHT_STICK).visible)
        assertTrue(parsed.placement(GamepadControlId.L3).visible)

        // Malformed or out-of-range serialized strings fall back/clamp safely.
        val clamped = VirtualGamepadLayoutConfig.fromJson(
            "alpha=-0.5;abxy=-2.0,5.0,9.9,1",
            compact = true,
        )
        assertEquals(VirtualGamepadLayoutConfig.MIN_ALPHA, clamped.alpha, 0.001f)
        assertEquals(0.04f, clamped.placement(GamepadControlId.ABXY).x, 0.001f)
        assertEquals(0.94f, clamped.placement(GamepadControlId.ABXY).y, 0.001f)
        assertEquals(ControlPlacement.MAX_SCALE, clamped.placement(GamepadControlId.ABXY).scale, 0.001f)
    }
}
