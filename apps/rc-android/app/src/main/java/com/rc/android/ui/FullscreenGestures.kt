package com.rc.android.ui

import android.os.Build
import android.view.MotionEvent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.LayoutCoordinates
import com.rc.android.input.ExternalMouseState
import com.rc.android.input.SyntheticTouchWheelRecognizer
import com.rc.android.input.TouchpadScrollAccumulator
import com.rc.android.input.WheelAxisAccumulator
import com.rc.android.input.hostButtons
import com.rc.android.input.isExternalPointerEvent
import com.rc.android.input.isMouseWheelSource
import com.rc.android.input.isTouchpadPinch
import com.rc.android.model.MonitorInfo
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt

internal data class NativeTap(val gesture: Long?, val norm: Offset)

internal class NativeTapTracker(
    private val touchSlopPx: Float,
    private val maxDurationMs: Long = 300L,
) {
    private var armed = false
    private var downX = 0f
    private var downY = 0f
    private var downTimeMs = 0L
    private var downNorm = Offset.Zero
    private var gesture: Long? = null

    fun onDown(
        x: Float,
        y: Float,
        timeMs: Long,
        pointerCount: Int,
        isFinger: Boolean,
        hasModifiers: Boolean,
        norm: Pair<Float, Float>?,
        gesture: Long?,
    ) {
        if (pointerCount != 1 || !isFinger || hasModifiers || norm == null) {
            cancel()
            return
        }
        armed = true
        downX = x
        downY = y
        downTimeMs = timeMs
        downNorm = Offset(norm.first, norm.second)
        this.gesture = gesture
    }

    fun onMove(x: Float, y: Float, pointerCount: Int) {
        if (!armed) return
        if (pointerCount != 1 || hypot(x - downX, y - downY) > touchSlopPx) {
            cancel()
        }
    }

    fun onUp(
        x: Float,
        y: Float,
        timeMs: Long,
        pointerCount: Int,
        norm: Pair<Float, Float>?,
    ): NativeTap? {
        if (!armed) return null
        val capturedGesture = gesture
        val fallbackNorm = downNorm
        val dx = x - downX
        val dy = y - downY
        val dt = timeMs - downTimeMs
        cancel()
        if (pointerCount != 1 || hypot(dx, dy) > touchSlopPx || dt !in 0L until maxDurationMs) {
            return null
        }
        val finalNorm = norm?.let { Offset(it.first, it.second) } ?: fallbackNorm
        return NativeTap(capturedGesture, finalNorm)
    }

    fun cancel() {
        armed = false
        gesture = null
    }
}

internal class ExternalMouseActions(
    val onExternalMouseActiveChange: (Boolean) -> Unit,
    val onCapsuleDimmed: () -> Unit,
    val onUserAdjustedViewport: () -> Unit,
    val setCursorNorm: (Float, Float) -> Unit,
    val setLastTapNorm: (Float, Float) -> Unit,
    val liveMapToStream: (Offset, Boolean) -> Pair<Float, Float>?,
    val edgeAutoPan: (Offset) -> Boolean,
    val onCancelScrollFling: () -> Unit,
    val onMouseMove: (Float, Float) -> Unit,
    val onMouseButton: (Int, Boolean) -> Unit,
    val onReleaseModifiers: () -> Unit,
    val onWheel: (Int, Boolean) -> Unit,
)

internal class ExternalPointerHandler(
    private val state: ExternalMouseState,
    private val hFactor: Float,
    private val vFactor: Float,
) {
    private val scroll = TouchpadScrollAccumulator()
    private val wheel = WheelAxisAccumulator()
    private val syntheticWheel = SyntheticTouchWheelRecognizer()
    private var swiping = false
    private var canvasPointerActive = false
    val ownsCanvasGesture get() = swiping || canvasPointerActive

    fun reset() {
        swiping = false
        canvasPointerActive = false
        scroll.reset()
        wheel.reset()
        syntheticWheel.reset()
    }

    fun onSyntheticTouchWheel(ev: MotionEvent, canForward: Boolean, density: Float, actions: ExternalMouseActions): Boolean =
        syntheticWheel.onMotionEvent(ev, canForward, density, actions.onWheel)

    private fun ExternalMouseActions.moveTo(pos: Offset, updateLastTap: Boolean = false) {
        liveMapToStream(pos, true)?.let { (x, y) ->
            setCursorNorm(x, y)
            if (updateLastTap) setLastTapNorm(x, y)
            onMouseMove(x, y)
        }
    }

    fun onCanvasTouchEvent(ev: MotionEvent, mouseToRemote: Boolean,
        actions: ExternalMouseActions): Boolean {
        if (!mouseToRemote) return false
        val action = ev.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            reset()
            swiping = Build.VERSION.SDK_INT >= 34 && ev.classification == MotionEvent.CLASSIFICATION_TWO_FINGER_SWIPE
            actions.onExternalMouseActiveChange(true)
            actions.onCancelScrollFling()
        }
        // Latch ownership on DOWN: UP/CANCEL need not retain the gesture classification.
        if (swiping) {
            when (action) {
                MotionEvent.ACTION_MOVE -> {
                    val x = MotionEvent.AXIS_GESTURE_SCROLL_X_DISTANCE
                    val y = MotionEvent.AXIS_GESTURE_SCROLL_Y_DISTANCE
                    for (i in 0 until ev.historySize) {
                        scroll.add(ev.getHistoricalAxisValue(x, i), ev.getHistoricalAxisValue(y, i),
                            hFactor, vFactor, actions.onWheel)
                    }
                    scroll.add(ev.getAxisValue(x), ev.getAxisValue(y), hFactor, vFactor, actions.onWheel)
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> reset()
            }
            return true
        }
        if (action != MotionEvent.ACTION_DOWN && !canvasPointerActive) return false
        val pos = Offset(ev.x, ev.y)
        when (action) {
            MotionEvent.ACTION_DOWN -> {
                canvasPointerActive = true
                actions.onCapsuleDimmed()
                actions.onUserAdjustedViewport()
                actions.moveTo(pos, updateLastTap = true)
                state.onPress(ev.hostButtons(), ev.eventTime, actions.onMouseButton,
                    allowEmptyPrimaryFallback = ev.getToolType(0) == MotionEvent.TOOL_TYPE_MOUSE)
            }
            MotionEvent.ACTION_MOVE -> {
                actions.moveTo(pos)
                state.onMove(true, ev.hostButtons(), ev.eventTime, actions.onMouseButton)
                actions.edgeAutoPan(pos)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (action == MotionEvent.ACTION_UP) actions.moveTo(pos)
                state.onRelease(false, emptySet(), ev.eventTime, actions.onMouseButton)
                canvasPointerActive = false
                actions.onReleaseModifiers()
            }
            else -> return false
        }
        return true
    }

    fun onGenericMotionEvent(
        ev: MotionEvent, canForwardPointer: Boolean, canForwardWheel: Boolean, gameMouseGranted: Boolean,
        videoCoords: LayoutCoordinates?, actions: ExternalMouseActions,
    ): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_SCROLL) {
            if (gameMouseGranted || !canForwardWheel || !isMouseWheelSource(ev.source)) return false
            return wheel.add(ev.getAxisValue(MotionEvent.AXIS_HSCROLL), ev.getAxisValue(MotionEvent.AXIS_VSCROLL), actions.onWheel)
        }
        if (gameMouseGranted || !isExternalPointerEvent(ev)) return false
        when (ev.actionMasked) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> {
                if (canForwardPointer) videoCoords?.takeIf { it.isAttached }?.let {
                    actions.onExternalMouseActiveChange(true)
                    actions.moveTo(it.windowToLocal(Offset(ev.x, ev.y)))
                }
            }
            MotionEvent.ACTION_HOVER_EXIT -> if (canForwardPointer) actions.onExternalMouseActiveChange(false)
            MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> {
                when (ev.actionButton) {
                    MotionEvent.BUTTON_SECONDARY, MotionEvent.BUTTON_BACK -> state.recordSecondaryOrBackMotion(ev.eventTime)
                    MotionEvent.BUTTON_FORWARD -> state.recordForwardMotion(ev.eventTime)
                }
                if (canForwardPointer && canvasPointerActive) {
                    val buttons = ev.hostButtons()
                    if (ev.actionMasked == MotionEvent.ACTION_BUTTON_PRESS)
                        state.onPress(buttons, ev.eventTime, actions.onMouseButton,
                            allowEmptyPrimaryFallback = ev.getToolType(0) == MotionEvent.TOOL_TYPE_MOUSE)
                    else state.onRelease(buttons.isNotEmpty(), buttons, ev.eventTime, actions.onMouseButton)
                }
                return ev.actionButton != MotionEvent.BUTTON_PRIMARY
            }
        }
        return false // Let Compose refresh its hover icon.
    }
}

internal data class AutoFocusViewport(
    val zoomScale: Float,
    val panX: Float,
    val panY: Float,
)

internal fun computeWindowAutoFocus(
    rx: Float,
    ry: Float,
    rw: Float,
    rh: Float,
    cw: Float,
    ch: Float,
    sw: Int,
    sh: Int,
    maxZoom: Float = 6.0f,
): AutoFocusViewport? {
    if (cw <= 0f || ch <= 0f || rw <= 0.02f || rh <= 0.02f) return null
    val (baseW, baseH) = computeVideoRect(cw, ch, sw, sh) ?: return null
    val fitZoomX = cw / (rw * baseW)
    val fitZoomY = ch / (rh * baseH)
    val targetZoom = (minOf(fitZoomX, fitZoomY) * 0.98f).coerceIn(1f, maxZoom)
    val scaledW = baseW * targetZoom
    val scaledH = baseH * targetZoom
    val cx = (rx + rw * 0.5f).coerceIn(0f, 1f)
    val cy = (ry + rh * 0.5f).coerceIn(0f, 1f)
    val rawPanX = (0.5f - cx) * scaledW
    val rawPanY = (0.5f - cy) * scaledH
    val (clampedX, clampedY) = clampFlushPanOffset(rawPanX, rawPanY, targetZoom, cw, ch, sw, sh)
    return AutoFocusViewport(targetZoom, clampedX, clampedY)
}

internal fun computeVideoRect(cw: Float, ch: Float, sw: Int, sh: Int): Pair<Float, Float>? {
    if (cw <= 0f || ch <= 0f) return null
    val streamAspect = (sw.coerceAtLeast(1).toFloat() / sh.coerceAtLeast(1).toFloat()).coerceIn(0.25f, 4.0f)
    val viewAspect = cw / ch
    return if (viewAspect > streamAspect) {
        (ch * streamAspect) to ch
    } else {
        cw to (cw / streamAspect)
    }
}

/**
 * Smallest on-screen side of the cursor image box. A standard 32 px Windows cursor box holds an
 * arrow about 60% of its height, so the arrow itself stays near 10dp when zoomed far out.
 */
internal const val MIN_CURSOR_BOX_DP = 16f

internal data class CursorOverlayRect(
    val offX: Int,
    val offY: Int,
    val drawW: Int,
    val drawH: Int,
)

internal fun computeCursorOverlayRect(
    cursorX: Float,
    cursorY: Float,
    rawW: Int,
    rawH: Int,
    dispW: Int,
    dispH: Int,
    hotX: Int,
    hotY: Int,
    hostToScreen: Float,
    minCursorSidePx: Float,
): CursorOverlayRect {
    val safeRawW = rawW.coerceAtLeast(1)
    val safeRawH = rawH.coerceAtLeast(1)
    val safeDispW = (if (dispW > 0) dispW else safeRawW).coerceAtLeast(1)
    val safeDispH = (if (dispH > 0) dispH else safeRawH).coerceAtLeast(1)
    val dispScale = maxOf(
        hostToScreen,
        minCursorSidePx / maxOf(safeDispW, safeDispH),
    )
    val drawW = (safeDispW * dispScale).roundToInt().coerceAtLeast(1)
    val drawH = (safeDispH * dispScale).roundToInt().coerceAtLeast(1)
    val offX = (cursorX - hotX * (drawW.toFloat() / safeRawW)).roundToInt()
    val offY = (cursorY - hotY * (drawH.toFloat() / safeRawH)).roundToInt()
    return CursorOverlayRect(offX = offX, offY = offY, drawW = drawW, drawH = drawH)
}

/**
 * Phone pixels per host desktop pixel for the video as currently shown: displayed video width
 * (fit rect × pinch zoom) over the host monitor's width in physical pixels. Falls back to the
 * stream width when the monitor size is unknown or doesn't match the stream's aspect ratio
 * (then the stream is assumed to be at desktop resolution).
 */
internal fun hostDesktopToScreenScale(
    cw: Float,
    ch: Float,
    sw: Int,
    sh: Int,
    monitor: MonitorInfo?,
    zoom: Float,
): Float {
    val (baseW, _) = computeVideoRect(cw, ch, sw, sh) ?: return 1f
    val streamW = sw.coerceAtLeast(1).toFloat()
    val streamAspect = streamW / sh.coerceAtLeast(1).toFloat()
    val desktopW = monitor
        ?.takeIf { it.width > 0 && it.height > 0 }
        ?.takeIf { abs(it.width.toFloat() / it.height - streamAspect) <= streamAspect * 0.03f }
        ?.width?.toFloat()
        ?: streamW
    return (baseW * zoom / desktopW).coerceAtLeast(0.01f)
}

private const val OVERSCROLL_KEEP_RATIO = 0.25f
private const val OVERSCROLL_RAMP_ZOOM = 0.15f

private fun clampOverscrollAxis(v: Float, image: Float, view: Float, scale: Float): Float {
    val scaled = image * scale
    val base = maxOf(0f, (scaled - view) * 0.5f)
    val keep = minOf(view * OVERSCROLL_KEEP_RATIO, scaled)
    val full = maxOf(0f, (scaled + view) * 0.5f - keep)
    val t = ((scale - 1f) / OVERSCROLL_RAMP_ZOOM).coerceIn(0f, 1f)
    val lim = maxOf(base, full * t)
    return v.coerceIn(-lim, lim)
}

internal fun clampFlushPanOffset(
    px: Float,
    py: Float,
    scale: Float,
    cw: Float,
    ch: Float,
    sw: Int,
    sh: Int,
): Pair<Float, Float> {
    val vr = computeVideoRect(cw, ch, sw, sh) ?: return 0f to 0f
    val maxX = maxOf(0f, (vr.first * scale - cw) * 0.5f)
    val maxY = maxOf(0f, (vr.second * scale - ch) * 0.5f)
    return px.coerceIn(-maxX, maxX) to py.coerceIn(-maxY, maxY)
}

internal fun clampPanOffset(
    px: Float,
    py: Float,
    scale: Float,
    cw: Float,
    ch: Float,
    sw: Int,
    sh: Int,
): Pair<Float, Float> {
    val vr = computeVideoRect(cw, ch, sw, sh) ?: return 0f to 0f
    return clampOverscrollAxis(px, vr.first, cw, scale) to clampOverscrollAxis(py, vr.second, ch, scale)
}

internal fun mapScreenToStream(
    offset: Offset,
    cw: Float,
    ch: Float,
    sw: Int,
    sh: Int,
    scale: Float,
    px: Float,
    py: Float,
    clamp: Boolean = true,
): Pair<Float, Float>? {
    val (baseW, baseH) = computeVideoRect(cw, ch, sw, sh) ?: return null
    // Exact mirror of GlVideoSurfaceView.drawFrame() & fragment shader uVideoRect math
    val scaledW = baseW * scale
    val scaledH = baseH * scale
    val left = cw * 0.5f + px - scaledW * 0.5f
    val top = ch * 0.5f + py - scaledH * 0.5f
    if (!clamp && (offset.x !in left..(left + scaledW) || offset.y !in top..(top + scaledH))) return null
    val nx = ((offset.x - left) / scaledW).coerceIn(0f, 1f)
    val ny = ((offset.y - top) / scaledH).coerceIn(0f, 1f)
    return nx to ny
}

internal fun mapStreamToScreen(
    nx: Float,
    ny: Float,
    cw: Float,
    ch: Float,
    sw: Int,
    sh: Int,
    scale: Float,
    px: Float,
    py: Float,
): Offset? {
    val (baseW, baseH) = computeVideoRect(cw, ch, sw, sh) ?: return null
    val scaledW = baseW * scale
    val scaledH = baseH * scale
    val left = cw * 0.5f + px - scaledW * 0.5f
    val top = ch * 0.5f + py - scaledH * 0.5f
    return Offset(
        left + nx.coerceIn(0f, 1f) * scaledW,
        top + ny.coerceIn(0f, 1f) * scaledH,
    )
}
