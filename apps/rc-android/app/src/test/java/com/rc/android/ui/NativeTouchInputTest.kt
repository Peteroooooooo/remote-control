package com.rc.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NativeTouchInputTest {
    @Test fun finalMotionPrecedesLiftButNotCancelOrStationaryTap() {
        val sent = mutableListOf<IntArray>()
        val input = NativeTouchInput({}, { sent.add(it) })
        fun frame(phase: Int, x: Float) = input.frame(1, 0, phase, { 7 }) { _, _ -> x to .5f }
        frame(1, .1f)
        frame(3, .9f) // A device can report the final position only in ACTION_UP.
        assertEquals(listOf(1, 2, 3), sent.map { it[1] })
        assertEquals(sent.last()[2], sent[1][2])
        sent.clear()
        frame(1, .2f); frame(3, .2f)
        frame(1, .2f); frame(4, .7f)
        assertEquals(listOf(1, 3, 1, 4), sent.map { it[1] })
    }

    @Test fun slotsSurviveIndexChangesAndOnlyMovesCoalesce() {
        var next: Runnable? = null
        val sent = mutableListOf<IntArray>()
        val input = NativeTouchInput({ next = it }, { sent.add(it) })
        fun frame(ids: List<Int>, changed: Int, phase: Int, x: Float = .5f) =
            input.frame(ids.size, changed, phase, ids::get) { _, _ -> x to .5f }
        frame(listOf(17), 0, 1)
        frame(listOf(17, 3), 1, 1)
        frame(listOf(17, 3), -1, 2, .2f)
        frame(listOf(17, 3), -1, 2, .8f)
        frame(listOf(17, 3), 0, 3, .8f)
        assertEquals(4, sent.size)
        assertEquals((.8f * 65535f).toInt(), sent[2][2])
        assertEquals(listOf(0, 3, 1, 2), sent.last().filterIndexed { i, _ -> i % 4 < 2 })
        frame(listOf(3, 22), 1, 1)
        assertEquals(listOf(1, 2, 0, 1), sent.last().filterIndexed { i, _ -> i % 4 < 2 })
        frame(listOf(3, 22), 1, 4)
        frame(listOf(3), 0, 3)
        assertEquals(listOf(1, 3), sent.last().take(2)) // last up is not cancel-all
        val n = sent.size
        next?.run()
        assertEquals(n, sent.size)

        frame(listOf(3), 0, 1)
        frame(listOf(3), -1, 2)
        input.cancel()
        next?.run()
        assertTrue(sent.last().isEmpty()) // never replay a buffered move after cancel
    }
}
