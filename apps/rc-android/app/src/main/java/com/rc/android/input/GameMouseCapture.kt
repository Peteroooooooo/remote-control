package com.rc.android.input

import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewTreeObserver
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.rc.android.model.AppLayer
import com.rc.android.model.SessionPhase
import com.rc.android.state.RcViewModel

/** Window-scoped, opt-in capture. Losing focus or capture never arms it again. */
class GameMouseCapture(private val vm: RcViewModel) {
    private var target by mutableStateOf<View?>(null)
    val armed get() = target != null
    var granted by mutableStateOf(false)
        private set
    private var onDenied: (() -> Unit)? = null
    private val motion = MouseDeltas(vm::sendMouseDelta)
    private val focusChange = ViewTreeObserver.OnGlobalFocusChangeListener { old, new ->
        if (old === target && new !== target) release()
    }
    private val releaseIfDenied = Runnable {
        if (armed && !granted) {
            val notify = onDenied
            release()
            notify?.invoke()
        }
    }

    fun start(root: View, unavailable: () -> Unit) {
        val state = vm.ui.value
        if (state.layer != AppLayer.Fullscreen || state.sessionPhase != SessionPhase.Connected ||
            !root.hasWindowFocus()) return unavailable()
        if (armed) return
        if (!root.hasFocus() && !root.requestFocus()) return unavailable()
        val view = root.findFocus() ?: return unavailable()
        vm.externalMouseState.releaseAll(vm::sendMouseButton)
        target = view
        onDenied = unavailable
        view.viewTreeObserver.addOnGlobalFocusChangeListener(focusChange)
        view.setOnCapturedPointerListener { _, e -> captured(e) }
        view.requestPointerCapture()
        view.postDelayed(releaseIfDenied, 1000)
    }

    fun onCaptureChanged(hasCapture: Boolean, decor: View) {
        // A grant can arrive after Back or pause cancelled a pending request.
        if (!hasCapture) release()
        else if (armed) granted = true
        else decor.releasePointerCapture()
    }

    fun release() {
        val view = target ?: return
        target = null
        granted = false
        onDenied = null
        view.removeCallbacks(releaseIfDenied)
        if (view.viewTreeObserver.isAlive) view.viewTreeObserver.removeOnGlobalFocusChangeListener(focusChange)
        view.setOnCapturedPointerListener(null)
        view.releasePointerCapture()
        motion.reset()
        vm.externalMouseState.releaseAll(vm::sendMouseButton)
    }

    private fun captured(e: MotionEvent): Boolean {
        if (!armed) return false
        val state = vm.ui.value
        if (state.layer != AppLayer.Fullscreen || state.sessionPhase != SessionPhase.Connected) {
            release()
            return true
        }
        // Captured mice report deltas in X/Y; raw touchpads can report absolute contacts.
        if (!e.isFromSource(InputDevice.SOURCE_MOUSE_RELATIVE) && !e.isFromSource(InputDevice.SOURCE_MOUSE)) return false
        when (e.actionMasked) {
            MotionEvent.ACTION_MOVE, MotionEvent.ACTION_HOVER_MOVE -> {
                var dx = e.x
                var dy = e.y
                for (i in 0 until e.historySize) {
                    dx += e.getHistoricalX(i)
                    dy += e.getHistoricalY(i)
                }
                motion.add(dx, dy)
            }
            MotionEvent.ACTION_SCROLL -> {
                val v = (e.getAxisValue(MotionEvent.AXIS_VSCROLL) * 120).toInt()
                val h = (e.getAxisValue(MotionEvent.AXIS_HSCROLL) * 120).toInt()
                if (v != 0) vm.sendWheel(v, false)
                if (h != 0) vm.sendWheel(h, true)
            }
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP,
            MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> {
                val mask = e.buttonState
                fun has(bit: Int) = mask and bit != 0
                val buttons = ExternalMouseButtons.fromFlags(has(MotionEvent.BUTTON_PRIMARY),
                    has(MotionEvent.BUTTON_SECONDARY), has(MotionEvent.BUTTON_TERTIARY),
                    has(MotionEvent.BUTTON_BACK), has(MotionEvent.BUTTON_FORWARD))
                if (e.actionMasked == MotionEvent.ACTION_DOWN || e.actionMasked == MotionEvent.ACTION_BUTTON_PRESS)
                    vm.externalMouseState.onPress(buttons, e.eventTime, vm::sendMouseButton)
                else vm.externalMouseState.onRelease(buttons.isNotEmpty(), buttons, e.eventTime, vm::sendMouseButton)
            }
            MotionEvent.ACTION_CANCEL -> release()
        }
        return true
    }
}

// Keep fractional counts between batches, and split an unusually large batch at the wire's i16 limit.
internal class MouseDeltas(private val send: (Int, Int) -> Unit) {
    private var x = 0f
    private var y = 0f
    fun reset() { x = 0f; y = 0f }

    fun add(dx: Float, dy: Float) {
        if (!dx.isFinite() || !dy.isFinite()) return
        // A broken driver must not turn one event into thousands of network messages.
        x += dx.coerceIn(-131072f, 131068f)
        y += dy.coerceIn(-131072f, 131068f)
        var ix = x.toInt()
        var iy = y.toInt()
        x -= ix
        y -= iy
        while (ix != 0 || iy != 0) {
            val a = ix.coerceIn(-32768, 32767)
            val b = iy.coerceIn(-32768, 32767)
            send(a, b)
            ix -= a
            iy -= b
        }
    }
}
