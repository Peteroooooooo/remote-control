package com.rc.android.ui

import android.os.Build
import android.view.InputDevice
import android.view.MotionEvent
import androidx.compose.ui.geometry.Offset

/** Original Android pointer IDs can be sparse and their event indices change as fingers lift. */
internal class NativeTouchInput(
    private val schedule: (Runnable) -> Unit,
    private val send: (IntArray) -> Unit,
) {
    private val slots = IntArray(10) { -1 }
    private var tracking = false
    private var pending: IntArray? = null
    private var scheduled = false
    private val flush = Runnable {
        scheduled = false
        pending?.let(send)
        pending = null
    }

    fun cancel() {
        tracking = false
        pending = null
        if (slots.any { it >= 0 }) send(IntArray(0))
        slots.fill(-1)
    }

    fun motion(event: MotionEvent, map: (Offset, Boolean) -> Pair<Float, Float>?): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            cancel()
            tracking = event.isFromSource(InputDevice.SOURCE_TOUCHSCREEN) &&
                event.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER
        }
        if (!tracking) return false
        if (action == MotionEvent.ACTION_CANCEL) {
            cancel()
            return true
        }
        val phase = when (action) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> DOWN
            MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_UP ->
                if (Build.VERSION.SDK_INT >= 33 && event.flags and MotionEvent.FLAG_CANCELED != 0) CANCEL else UP
            MotionEvent.ACTION_MOVE -> MOVE
            else -> return true
        }
        val changed = if (phase == MOVE) -1 else event.actionIndex
        frame(event.pointerCount, changed, phase,
            { i -> if (event.getToolType(i) == MotionEvent.TOOL_TYPE_FINGER) event.getPointerId(i) else -1 },
            { i, clamp -> map(Offset(event.getX(i), event.getY(i)), clamp) })
        if (action == MotionEvent.ACTION_UP) tracking = false
        return true
    }

    internal fun frame(count: Int, changed: Int, phase: Int, idAt: (Int) -> Int,
                       map: (Int, Boolean) -> Pair<Float, Float>?) {
        val words = IntArray(count.coerceAtMost(slots.size) * 4)
        var n = 0
        var release = -1
        var transition = false
        for (i in 0 until count) {
            val id = idAt(i)
            if (id < 0) continue
            val step = if (i == changed) phase else MOVE
            val xy = map(i, step != DOWN)
            if (xy == null) {
                // A touch that starts on letterboxing is local, not an edge click.
                if (step == DOWN) continue
                if (id in slots) { cancel(); return }
                continue
            }
            var slot = slots.indexOf(id)
            if (step == DOWN && slot < 0) {
                slot = slots.indexOf(-1)
                if (slot >= 0) slots[slot] = id
            }
            if (slot < 0) continue
            words[n++] = slot
            words[n++] = step
            words[n++] = (xy.first.coerceIn(0f, 1f) * 65535f).toInt()
            words[n++] = (xy.second.coerceIn(0f, 1f) * 65535f).toInt()
            if (step != MOVE) transition = true
            if (step == UP || step == CANCEL) release = slot
        }
        if (n == 0) return
        val packet = if (n == words.size) words else words.copyOf(n)
        if (transition) {
            pending?.let(send)
            pending = null
            send(packet)
        } else {
            pending = packet
            if (!scheduled) { scheduled = true; schedule(flush) }
        }
        if (release >= 0) slots[release] = -1
    }

    private companion object {
        const val DOWN = 1
        const val MOVE = 2
        const val UP = 3
        const val CANCEL = 4
    }
}
