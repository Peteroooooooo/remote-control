package com.rc.android.ui

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInteropFilter
import androidx.compose.ui.unit.IntSize
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.rc.android.input.isExternalPointerEvent
import com.rc.android.input.KbmOverlaySnapshot
import com.rc.android.input.KbmProfile
import com.rc.android.input.VirtualKbmCoreCodec
import com.rc.android.nativebridge.RcNative
import com.rc.android.input.KbmJson
import com.rc.android.input.json

/** Editor Test mode has no remote input sender. Even cancellation only touches the local draft slot. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun KbmTestPreview(
    token: Long, profile: KbmProfile, portrait: Boolean, size: IntSize, density: Float,
    onCue: (Int) -> Unit,
) {
    if (size.width == 0 || size.height == 0) return
    val cue by rememberUpdatedState(onCue)
    val preview = remember(token, profile, portrait, size, density) { LocalKbmPreview(token) { cue(it) } }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(preview, lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_RESUME -> preview.open(profile, portrait, size, density)
                Lifecycle.Event.ON_PAUSE -> preview.close()
                else -> Unit
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer); preview.close() }
    }
    Box(Modifier.fillMaxSize().pointerInteropFilter { preview.touch(it); true }) {
        KbmControls(profile.layouts.forOrientation(portrait), size, preview.snapshot, profile.opacity)
    }
}

internal class KbmTestKeyPort(private val token: Long, private val dispatch: (String) -> String = RcNative::dispatchJson) {
    fun call(kind: String, vararg fields: Pair<String, Any?>) = VirtualKbmCoreCodec.parsePreviewReply(
        KbmJson(dispatch(json(mapOf("op" to "vkbm_preview", "token" to token,
            "action" to mapOf("kind" to kind, *fields))))).parse() as Map<*, *>,
    )
}

private class LocalKbmPreview(token: Long, private val cue: (Int) -> Unit) {
    private val port = KbmTestKeyPort(token)
    val snapshot = mutableStateOf(KbmOverlaySnapshot())
    private val handler = Handler(Looper.getMainLooper())
    private val wake = Runnable { tick() }
    private var opened = false

    fun open(profile: KbmProfile, portrait: Boolean, size: IntSize, density: Float) {
        opened = port.call("open", "profile" to VirtualKbmCoreCodec.profileFields(profile),
            "viewport" to mapOf("width_px" to size.width, "height_px" to size.height, "density" to density, "portrait" to portrait)).ok
        if (opened) tick()
    }

    fun touch(event: MotionEvent) {
        if (!opened || isExternalPointerEvent(event)) return
        val contacts = ArrayList<Map<String, Any>>(event.pointerCount)
        val action = event.actionMasked
        for (i in 0 until event.pointerCount) {
            if (event.getToolType(i) == MotionEvent.TOOL_TYPE_MOUSE) continue
            val phase = when {
                action == MotionEvent.ACTION_CANCEL -> "cancel"
                i != event.actionIndex -> "move"
                action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_POINTER_DOWN -> "down"
                action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP -> "up"
                action == MotionEvent.ACTION_MOVE -> "move"
                else -> return
            }
            contacts += mapOf("id" to event.getPointerId(i), "phase" to phase, "x_px" to event.getX(i), "y_px" to event.getY(i))
        }
        if (contacts.isNotEmpty() && port.call("touch", "contacts" to contacts, "now_ms" to SystemClock.uptimeMillis()).ok) tick()
    }

    private fun tick() {
        handler.removeCallbacks(wake)
        val result = port.call("tick", "now_ms" to SystemClock.uptimeMillis())
        if (!result.ok) return
        snapshot.value = requireNotNull(result.snapshot)
        cue(requireNotNull(result.hapticsCue))
        val deadline = requireNotNull(result.nextDeadlineMs)
        if (deadline != 0L) handler.postAtTime(wake, deadline)
    }

    fun close() {
        handler.removeCallbacks(wake)
        if (opened) port.call("close")
        opened = false
    }
}
