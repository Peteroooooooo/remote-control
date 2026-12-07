package com.rc.android.ui

import android.content.res.Configuration
import android.os.Build
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.Surface
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.KeyboardHide
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.ScreenRotation
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rc.android.model.HostCursor
import com.rc.android.model.HINT_NO_DISPLAY
import com.rc.android.model.HINT_RDP
import com.rc.android.model.LiveStats
import com.rc.android.model.MAX_VIRTUAL_DISPLAYS
import com.rc.android.model.MonitorInfo
import com.rc.android.model.QualityPrefs
import com.rc.android.model.RcUiState
import com.rc.android.model.SessionPhase
import com.rc.android.model.TouchMode
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.pow
import kotlin.math.roundToInt

private enum class ScrollWheelDir {
    Up,
    Down,
    Left,
    Right,
}

private data class ScrollChevronGeometry(
    val dir: ScrollWheelDir,
    val center: Offset,
    val path: Path,
)

private typealias ModState = KeyBarModState

@OptIn(ExperimentalLayoutApi::class, ExperimentalComposeUiApi::class)
@Composable
fun FullscreenScreen(
    state: RcUiState,
    liveStats: State<LiveStats>,
    hostCursor: State<HostCursor>,
    menuExpanded: Boolean,
    onMenuExpandedChange: (Boolean) -> Unit,
    onReturnToHub: () -> Unit,
    onDisconnect: () -> Unit,
    onToggleOrientation: () -> Unit,
    onSetTouchMode: (TouchMode) -> Unit,
    onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onSetAudioVolume: (Int, Boolean) -> Unit,
    onToggleHostAudioMute: () -> Unit,
    onSetHostAudioVolume: (Int, Boolean) -> Unit,
    onSetAudioLossless: (Boolean) -> Unit,
    onSetAudioChannels: (Int) -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onInstallVirtualDisplayDriver: () -> Unit,
    onTogglePrivacyScreen: () -> Unit = {},
    onToggleAutoPrivacy: () -> Unit = {},
    mouseLocked: Boolean = false,
    incomingAskVisible: Boolean = false,
    onToggleMouseLock: () -> Unit = {},
    onMouseMove: (Float, Float) -> Unit,
    onMouseButton: (Int, Boolean) -> Unit,
    onPen: (Int, Float, Float, Float, Int, Int, Int) -> Unit,
    onWheel: (Int, Boolean) -> Unit,
    onSendText: (String) -> Unit,
    onSendKey: (Int, Boolean) -> Unit,
    onTapKey: (Int) -> Unit,
    onTapChord: (Int, Int) -> Unit,
    onShowToast: (String) -> Unit,
    onSurfaceReady: (Surface) -> Unit,
    onSurfaceDestroyed: (Surface) -> Unit,
    initialInputBarOpen: Boolean = false,
) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    val config = LocalConfiguration.current
    val density = LocalDensity.current
    val haptics = LocalHapticFeedback.current
    val focusManager = LocalFocusManager.current
    val imeBottomPx = WindowInsets.ime.getBottom(density)
    val imeTargetBottomPx = WindowInsets.imeAnimationTarget.getBottom(density)
    val imeVisible = imeBottomPx > 0
    // Floating keyboards take no bottom inset, so their visibility has to come from the
    // insets' visible state rather than their height.
    val imeShown = WindowInsets.isImeVisible
    val imeTargetVisible = imeTargetBottomPx > 0 || (imeShown && imeBottomPx == 0)

    val hasHardwareKeyboard = config.keyboard == Configuration.KEYBOARD_QWERTY &&
        config.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO

    var lastCapsuleTouchMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var capsuleDimmed by remember { mutableStateOf(false) }
    var inputBarOpen by remember { mutableStateOf(initialInputBarOpen) }
    var imeWanted by remember { mutableStateOf(false) }
    var pcKeyboardOpen by remember { mutableStateOf(false) }

    /** Capsule keyboard button / 3-finger tap: open the bar (the user picks a keyboard on it), or close everything. */
    fun toggleKeyboard() {
        inputBarOpen = !inputBarOpen
        imeWanted = false
    }
    var imeEverShownForBar by remember { mutableStateOf(false) }
    var keyBarBottomPx by remember { mutableIntStateOf(0) }
    // Where the user last tapped in direct-touch mode (stream coords), so the picture can be
    // pushed up to keep that spot above the keyboard.
    var lastTapNormX by remember { mutableFloatStateOf(0.5f) }
    var lastTapNormY by remember { mutableFloatStateOf(0.5f) }

    // Sticky modifier state (Ctrl/Alt/Shift/Win)
    val modStates = remember { mutableStateMapOf<Int, ModState>() }
    val lastModTapMs = remember { HashMap<Int, Long>() }
    val currentOnSendKey by rememberUpdatedState(onSendKey)

    fun releaseArmedModifiers() {
        val toRelease = modStates.entries.filter { it.value == ModState.Armed }.map { it.key }
        for (scan in toRelease) {
            modStates[scan] = ModState.Off
            currentOnSendKey(scan, false)
        }
    }

    fun releaseAllModifiers() {
        val active = modStates.entries.filter { it.value != ModState.Off }.map { it.key }
        for (scan in active) {
            modStates[scan] = ModState.Off
            currentOnSendKey(scan, false)
        }
    }

    fun toggleStickyModifier(scan: Int) {
        val now = SystemClock.uptimeMillis()
        val prev = modStates[scan] ?: ModState.Off
        val prevTap = lastModTapMs[scan] ?: 0L
        lastModTapMs[scan] = now
        when (prev) {
            ModState.Off -> {
                modStates[scan] = ModState.Armed
                onSendKey(scan, true)
            }
            ModState.Armed -> {
                if (now - prevTap <= 380L) {
                    modStates[scan] = ModState.Locked
                } else {
                    modStates[scan] = ModState.Off
                    onSendKey(scan, false)
                }
            }
            ModState.Locked -> {
                modStates[scan] = ModState.Off
                onSendKey(scan, false)
            }
        }
    }

    DisposableEffect(Unit) {
        onDispose { releaseAllModifiers() }
    }

    val currentOnSendText by rememberUpdatedState(onSendText)
    val currentOnTapKey by rememberUpdatedState(onTapKey)

    fun sendDraftToRemote(text: String, withEnter: Boolean) {
        // Newlines and tabs go as real Enter / Tab keys, everything else as text.
        val run = StringBuilder()
        for (ch in text) {
            val key = when (ch) {
                '\n' -> Scan.ENTER
                '\t' -> Scan.TAB
                else -> 0
            }
            if (key == 0) {
                run.append(ch)
            } else {
                if (run.isNotEmpty()) currentOnSendText(run.toString())
                run.clear()
                currentOnTapKey(key)
            }
        }
        if (run.isNotEmpty()) currentOnSendText(run.toString())
        if (withEnter) currentOnTapKey(Scan.ENTER)
        releaseArmedModifiers()
    }

    fun sendModifierChordText(text: String) {
        for (ch in text) {
            val scan = charToScan(ch)
            if (scan != 0) currentOnTapKey(scan) else currentOnSendText(ch.toString())
        }
        releaseArmedModifiers()
    }

    var videoContainerSize by remember { mutableStateOf(IntSize.Zero) }
    var zoomScale by remember { mutableFloatStateOf(1f) }
    var panX by remember { mutableFloatStateOf(0f) }
    var panY by remember { mutableFloatStateOf(0f) }

    var cursorNormX by remember { mutableFloatStateOf(0.5f) }
    var cursorNormY by remember { mutableFloatStateOf(0.5f) }

    val scope = rememberCoroutineScope()

    var tapPos by remember { mutableStateOf<Offset?>(null) }
    var tapIsRight by remember { mutableStateOf(false) }
    val rippleProgress = remember { Animatable(1f) }

    fun triggerRipple(pos: Offset, isRight: Boolean = false) {
        tapPos = pos
        tapIsRight = isRight
        scope.launch {
            rippleProgress.snapTo(0f)
            rippleProgress.animateTo(1f, tween(210, easing = FastOutSlowInEasing))
        }
    }

    // The "hold reached" buzz: a heavy click the hand clearly feels, unlike the light
    // long-press haptic some phones barely play.
    val context = LocalContext.current
    val vibrator = remember(context) {
        if (Build.VERSION.SDK_INT >= 31) {
            context.getSystemService(VibratorManager::class.java)?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Vibrator::class.java)
        }
    }
    fun holdBuzz() {
        val v = vibrator
        if (v == null || !v.hasVibrator()) {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            return
        }
        runCatching { v.vibrate(VibrationEffect.createPredefined(VibrationEffect.EFFECT_HEAVY_CLICK)) }
            .onFailure { haptics.performHapticFeedback(HapticFeedbackType.LongPress) }
    }

    // Set once the user touches the screen: from then on window updates from the PC no longer
    // re-frame the view or move the cursor back to the window's centre. Reset per window/monitor.
    // (A plain state, not keyed, so gesture handlers that outlive a window switch still see it.)
    var userAdjustedViewport by remember { mutableStateOf(false) }
    LaunchedEffect(state.activeWindow?.hwnd, state.currentMonitorIndex) {
        userAdjustedViewport = false
    }

    fun applyInitialWindowFocus(size: IntSize) {
        if (size.width <= 0 || size.height <= 0) return
        val win = state.activeWindow
        if (win == null) {
            if (!userAdjustedViewport) {
                zoomScale = 1f
                panX = 0f
                panY = 0f
            }
            return
        }
        if (userAdjustedViewport) return
        if (!win.hasBounds || win.monitor != state.currentMonitorIndex) {
            zoomScale = 1f
            panX = 0f
            panY = 0f
            return
        }
        // Use the target monitor's known pixel dimensions immediately so switching from a
        // portrait monitor to a landscape monitor (or vice versa) pre-frames the tapped window
        // BEFORE its first keyframe arrives — zero unzoomed full-desktop flash.
        val mon = state.monitors.getOrNull(win.monitor)
        val focusSw = if (mon != null && mon.width > 0 && mon.height > 0) mon.width else state.streamMeta.width
        val focusSh = if (mon != null && mon.width > 0 && mon.height > 0) mon.height else state.streamMeta.height
        val focus = computeWindowAutoFocus(
            rx = win.rx,
            ry = win.ry,
            rw = win.rw,
            rh = win.rh,
            cw = size.width.toFloat(),
            ch = size.height.toFloat(),
            sw = focusSw,
            sh = focusSh,
        )
        if (focus != null) {
            zoomScale = focus.zoomScale
            panX = focus.panX
            panY = focus.panY
            cursorNormX = (win.rx + win.rw * 0.5f).coerceIn(0f, 1f)
            cursorNormY = (win.ry + win.rh * 0.5f).coerceIn(0f, 1f)
        }
    }

    LaunchedEffect(
        state.activeWindow?.hwnd,
        state.activeWindow?.rx,
        state.activeWindow?.ry,
        state.activeWindow?.rw,
        state.activeWindow?.rh,
        state.currentMonitorIndex,
        state.monitors,
        state.streamMeta.width,
        state.streamMeta.height,
        videoContainerSize,
    ) {
        applyInitialWindowFocus(videoContainerSize)
    }

    LaunchedEffect(state.activeWindow?.hwnd) {
        val win = state.activeWindow
        if (win != null && win.hasBounds) {
            cursorNormX = (win.rx + win.rw * 0.5f).coerceIn(0f, 1f)
            cursorNormY = (win.ry + win.rh * 0.5f).coerceIn(0f, 1f)
        } else {
            cursorNormX = 0.5f
            cursorNormY = 0.5f
        }
    }

    // Three independent pieces: the shortcut + draft bar (under the capsule), the phone keyboard
    // (bottom) and the PC keyboard (unfolds under the shortcut bar). Closing one never closes
    // another; the phone keyboard and the PC keyboard are never shown together.
    LaunchedEffect(inputBarOpen, imeWanted, pcKeyboardOpen) {
        if (inputBarOpen && imeWanted && !pcKeyboardOpen) {
            imeEverShownForBar = false
        }
        if (!inputBarOpen) {
            pcKeyboardOpen = false
            focusManager.clearFocus()
            releaseAllModifiers()
        }
    }

    // The phone keyboard was put away by the user (its own hide key or Back): only the phone
    // keyboard goes, the shortcut bar stays.
    LaunchedEffect(imeShown, imeTargetVisible, inputBarOpen, imeWanted, hasHardwareKeyboard) {
        if (!inputBarOpen || !imeWanted || hasHardwareKeyboard) return@LaunchedEffect
        if (imeShown || imeTargetVisible) {
            imeEverShownForBar = true
        }
        if (imeEverShownForBar && !imeTargetVisible) {
            imeWanted = false
        }
    }

    // The keyboard only ever opens from the capsule button or a 3-finger tap: the host's
    // "text field focused" reports are ignored, since editors like VS Code count as one
    // wherever you tap.

    // Back closes one layer at a time: the phone keyboard handles Back itself first,
    // then the PC keyboard folds up, then the shortcut bar closes.
    BackHandler(enabled = inputBarOpen) {
        if (pcKeyboardOpen) pcKeyboardOpen = false else inputBarOpen = false
    }

    LaunchedEffect(lastCapsuleTouchMs, menuExpanded, inputBarOpen) {
        if (menuExpanded || inputBarOpen) {
            capsuleDimmed = false
        } else {
            // Wake only for a fresh capsule tap; closing the menu by tapping outside keeps it away.
            if (System.currentTimeMillis() - lastCapsuleTouchMs < 400L) capsuleDimmed = false
            delay(2_400L)
            capsuleDimmed = true
        }
    }

    val capsuleAlpha by animateFloatAsState(
        targetValue = if (capsuleDimmed && !menuExpanded && !inputBarOpen) 0.34f else 1f,
        animationSpec = tween(260),
        label = "capsuleAlpha",
    )
    // Idle capsule stays small; touching it (or having its menu / key bar open) grows it a bit.
    val capsuleGrow by animateFloatAsState(
        targetValue = if (!capsuleDimmed || menuExpanded || inputBarOpen) 1f else 0f,
        animationSpec = spring(dampingRatio = 0.78f, stiffness = Spring.StiffnessMediumLow),
        label = "capsuleGrow",
    )
    fun grow(small: Float, big: Float) = small + (big - small) * capsuleGrow

    // Move the picture so the spot being typed into stays between the key bar (under the
    // capsule at the top) and the phone keyboard (at the bottom).
    // Wrapped in derivedStateOf so cursorNormX/Y, lastTapNormX/Y and viewport states are
    // never read in FullscreenScreen's root composition scope while the keyboard/bar is closed.
    val liftMarginPx = with(density) { 20.dp.toPx() }
    val coveredPx = if (imeVisible) imeBottomPx else 0
    val topCoveredPx = if (inputBarOpen) keyBarBottomPx else 0
    val rawImeLiftY by remember(
        coveredPx,
        topCoveredPx,
        liftMarginPx,
        state.touchMode,
        state.streamMeta.width,
        state.streamMeta.height,
    ) {
        derivedStateOf {
            if ((coveredPx <= 0 && topCoveredPx <= 0) || videoContainerSize.height <= 0) {
                0f
            } else {
                val focusNormX = if (state.touchMode == TouchMode.Direct) lastTapNormX else cursorNormX
                val focusNormY = if (state.touchMode == TouchMode.Direct) lastTapNormY else cursorNormY
                val ch = videoContainerSize.height.toFloat()
                val curScreen = mapStreamToScreen(
                    nx = focusNormX,
                    ny = focusNormY,
                    cw = videoContainerSize.width.toFloat(),
                    ch = ch,
                    sw = state.streamMeta.width,
                    sh = state.streamMeta.height,
                    scale = zoomScale,
                    px = panX,
                    py = panY,
                )
                val visibleTop = topCoveredPx + liftMarginPx
                val visibleBottom = (ch - coveredPx - liftMarginPx).coerceAtLeast(visibleTop)
                when {
                    curScreen == null -> 0f
                    curScreen.y > visibleBottom -> -(curScreen.y - visibleBottom).coerceAtMost(coveredPx.toFloat())
                    curScreen.y < visibleTop -> (visibleTop - curScreen.y).coerceAtMost(topCoveredPx.toFloat())
                    else -> 0f
                }
            }
        }
    }
    val imeLiftY by animateFloatAsState(
        targetValue = rawImeLiftY,
        animationSpec = spring(stiffness = Spring.StiffnessMediumLow),
        label = "imeLiftY",
    )

    val currentState by rememberUpdatedState(state)
    // Only a show/hide change recomposes; the position is read at placement / draw time.
    val hostCursorVisible by remember(hostCursor) { derivedStateOf { hostCursor.value.visible } }
    val currentMenuExpanded by rememberUpdatedState(menuExpanded)
    val currentOnMenuExpandedChange by rememberUpdatedState(onMenuExpandedChange)
    val currentOnMouseMove by rememberUpdatedState(onMouseMove)
    val currentOnMouseButton by rememberUpdatedState(onMouseButton)
    val currentOnPen by rememberUpdatedState(onPen)
    val currentOnWheel by rememberUpdatedState(onWheel)

    // IMPORTANT: Always compute panY + imeLiftY inside a function reading Compose MutableState/State
    // directly rather than capturing a stale local `val` into `pointerInput` closures!
    fun liveEffectivePanY(): Float = panY + imeLiftY

    val doubleTapMaxDistPx = with(density) { 44.dp.toPx() }
    val pinchSlopPx = with(density) { 18.dp.toPx() }
    val autoPanMarginPx = with(density) { 28.dp.toPx() }
    val edgeMarginPx = with(density) { 48.dp.toPx() }
    val edgeMaxStepPx = with(density) { 14.dp.toPx() }

    fun liveStreamToScreen(nx: Float, ny: Float): Offset? = mapStreamToScreen(
        nx = nx,
        ny = ny,
        cw = videoContainerSize.width.toFloat(),
        ch = videoContainerSize.height.toFloat(),
        sw = currentState.streamMeta.width,
        sh = currentState.streamMeta.height,
        scale = zoomScale,
        px = panX,
        py = liveEffectivePanY(),
    )

    fun liveMapToStream(offset: Offset): Pair<Float, Float>? = mapScreenToStream(
        offset = offset,
        cw = videoContainerSize.width.toFloat(),
        ch = videoContainerSize.height.toFloat(),
        sw = currentState.streamMeta.width,
        sh = currentState.streamMeta.height,
        scale = zoomScale,
        px = panX,
        py = liveEffectivePanY(),
    )

    fun liveClampPan(px: Float, py: Float, scale: Float): Pair<Float, Float> = clampPanOffset(
        px = px,
        py = py,
        scale = scale,
        cw = videoContainerSize.width.toFloat(),
        ch = videoContainerSize.height.toFloat(),
        sw = currentState.streamMeta.width,
        sh = currentState.streamMeta.height,
    )

    fun liveAutoPanForCursor(nx: Float, ny: Float) {
        if (zoomScale <= 1.02f) return
        val pos = liveStreamToScreen(nx, ny) ?: return
        val cw = videoContainerSize.width.toFloat()
        val ch = videoContainerSize.height.toFloat()
        var nextPanX = panX
        var nextPanY = panY
        if (pos.x < autoPanMarginPx) nextPanX += (autoPanMarginPx - pos.x)
        else if (pos.x > cw - autoPanMarginPx) nextPanX -= (pos.x - (cw - autoPanMarginPx))
        if (pos.y < autoPanMarginPx) nextPanY += (autoPanMarginPx - pos.y)
        else if (pos.y > ch - autoPanMarginPx) nextPanY -= (pos.y - (ch - autoPanMarginPx))
        if (nextPanX != panX || nextPanY != panY) {
            val (cx, cy) = liveClampPan(nextPanX, nextPanY, zoomScale)
            panX = cx
            panY = cy
        }
    }

    fun applyVentoTrackpadDelta(dx: Float, dy: Float, dtMs: Float, sendNow: (Float, Float) -> Unit) {
        val st = currentState
        val sw = st.streamMeta.width.coerceAtLeast(1).toFloat()
        val sh = st.streamMeta.height.coerceAtLeast(1).toFloat()
        val cw = videoContainerSize.width.toFloat().coerceAtLeast(1f)
        val ch = videoContainerSize.height.toFloat().coerceAtLeast(1f)
        val (vidW, vidH) = computeVideoRect(cw, ch, sw.toInt(), sh.toInt()) ?: (cw to ch)
        val effW = (vidW * zoomScale).coerceAtLeast(1f)
        val effH = (vidH * zoomScale).coerceAtLeast(1f)

        val distPx = hypot(dx, dy)
        val speedDpPerMs = (distPx / density.density) / dtMs.coerceAtLeast(1f)
        // Vento-inspired nonlinear micro-precision curve:
        // slow precision (0.45x) -> comfortable mid (1.15x) -> fast flick (2.45x)
        var curveGain = when {
            speedDpPerMs < 0.16f -> 0.45f + (speedDpPerMs / 0.16f) * 0.35f
            speedDpPerMs < 0.55f -> 0.80f + ((speedDpPerMs - 0.16f) / 0.39f) * 0.65f
            else -> (1.45f + (speedDpPerMs - 0.55f) * 1.15f).coerceAtMost(2.45f)
        }
        // Hover Assist: gentle magnetic damping over interactive links, resize handles & text fields
        if (st.cursorMetaKind != 0 && speedDpPerMs < 0.28f) {
            curveGain *= 0.78f
        }

        // Isotropic physical scaling: identical thumb travel moves identical Windows pixels on X & Y
        val winPxPerScreenPx = minOf(sw / effW, sh / effH)
        val step = 1.15f * curveGain * winPxPerScreenPx
        val nextX = (cursorNormX + dx * step / sw).coerceIn(0f, 1f)
        val nextY = (cursorNormY + dy * step / sh).coerceIn(0f, 1f)
        cursorNormX = nextX
        cursorNormY = nextY
        liveAutoPanForCursor(nextX, nextY)
        sendNow(nextX, nextY)
    }

    fun applyLocalPinchPan(
        centroid: Offset,
        prevCentroid: Offset?,
        span: Float,
        prevSpan: Float,
        recenterCursor: Boolean = true,
    ) {
        userAdjustedViewport = true
        val ratio = if (prevSpan > 1f) (span / prevSpan).coerceIn(0.75f, 1.35f) else 1f
        val newScale = (zoomScale * ratio).coerceIn(1f, 6.0f)
        val cw = videoContainerSize.width.toFloat().coerceAtLeast(1f)
        val ch = videoContainerSize.height.toFloat().coerceAtLeast(1f)
        val dx = if (prevCentroid != null) centroid.x - prevCentroid.x else 0f
        val dy = if (prevCentroid != null) centroid.y - prevCentroid.y else 0f
        val scaleFactor = if (zoomScale > 0f) newScale / zoomScale else 1f
        val rawPanX = (panX - (centroid.x - cw * 0.5f)) * scaleFactor + (centroid.x - cw * 0.5f) + dx
        val rawPanY = (panY - (centroid.y - ch * 0.5f)) * scaleFactor + (centroid.y - ch * 0.5f) + dy
        if (newScale <= 1.02f) {
            zoomScale = 1f
            panX = 0f
            panY = 0f
        } else {
            val (cxPan, cyPan) = liveClampPan(rawPanX, rawPanY, newScale)
            zoomScale = newScale
            panX = cxPan
            panY = cyPan
            if (!recenterCursor) return
            // If pinch/pan moved the old cursor off-screen, bring it into the visible center
            // so the next trackpad touch never snaps the viewport back to the previous corner.
            val curPos = liveStreamToScreen(cursorNormX, cursorNormY)
            if (curPos == null || curPos.x < 0f || curPos.x > cw || curPos.y < 0f || curPos.y > ch) {
                val centerNorm = liveMapToStream(Offset(cw * 0.5f, ch * 0.5f))
                if (centerNorm != null) {
                    cursorNormX = centerNorm.first
                    cursorNormY = centerNorm.second
                    currentOnMouseMove(centerNorm.first, centerNorm.second)
                }
            }
        }
    }

    fun computeEdgeAutoPanTarget(pos: Offset): Pair<Float, Float>? {
        if (zoomScale <= 1.02f) return null
        val cw = videoContainerSize.width.toFloat()
        val ch = videoContainerSize.height.toFloat()
        if (cw <= 0f || ch <= 0f) return null
        fun step(v: Float, size: Float): Float = when {
            v < edgeMarginPx -> edgeMaxStepPx * (1f - v.coerceAtLeast(0f) / edgeMarginPx)
            v > size - edgeMarginPx -> -edgeMaxStepPx * (1f - (size - v).coerceAtLeast(0f) / edgeMarginPx)
            else -> 0f
        }
        val dx = step(pos.x, cw)
        val dy = step(pos.y, ch)
        if (dx == 0f && dy == 0f) return null
        val (nx, ny) = liveClampPan(panX + dx, panY + dy, zoomScale)
        if (nx == panX && ny == panY) return null
        return nx to ny
    }

    /**
     * While selecting with a finger near the screen edge, slides the zoomed picture that way so
     * the selection can go past what is visible. True when the picture moved.
     */
    fun edgeAutoPan(pos: Offset): Boolean {
        val (nx, ny) = computeEdgeAutoPanTarget(pos) ?: return false
        userAdjustedViewport = true
        panX = nx
        panY = ny
        return true
    }

    fun Modifier.trackpadGestureInput(
        allowDirectMultiTouch: Boolean,
    ): Modifier = this.pointerInput(allowDirectMultiTouch) {
        val touchSlop = viewConfiguration.touchSlop
        val dragMicroSlopPx = with(density) { 6.dp.toPx() }
        var pendingTapJob: Job? = null

        lateinit var trackpadCtrl: TrackpadGestureController
        trackpadCtrl = TrackpadGestureController(
            touchSlop = touchSlop,
            dragMicroSlopPx = dragMicroSlopPx,
            doubleTapMaxDistPx = doubleTapMaxDistPx,
            pinchSlopPx = pinchSlopPx,
            densityScale = density.density,
            callbacks = object : TrackpadCallbacks {
                override fun currentCursor(): Pair<Float, Float> = cursorNormX to cursorNormY
                override fun sendMouseMove(nx: Float, ny: Float) {
                    currentOnMouseMove(nx, ny)
                }
                override fun sendMouseButton(button: Int, down: Boolean) {
                    currentOnMouseButton(button, down)
                }
                override fun applyTrackpadDelta(dx: Float, dy: Float, dtMs: Float, forceSend: Boolean) {
                    applyVentoTrackpadDelta(dx, dy, dtMs) { nx, ny ->
                        currentOnMouseMove(nx, ny)
                    }
                }
                override fun onLocalPinchPan(centroid: Offset, prevCentroid: Offset?, span: Float, prevSpan: Float) {
                    applyLocalPinchPan(centroid, prevCentroid, span, prevSpan, recenterCursor = true)
                }
                override fun sendWheel(delta: Int, horizontal: Boolean) {
                    currentOnWheel(delta, horizontal)
                }
                override fun onTapDragArmedHaptic() {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                }
                override fun onLongPressRightBuzz() {
                    holdBuzz()
                }
                override fun onRightClickHaptic() {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                }
                override fun onThreeFingerHaptic() {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                }
                override fun onRippleAtCursor(isRight: Boolean) {
                    val rPos = liveStreamToScreen(cursorNormX, cursorNormY) ?: return
                    triggerRipple(rPos, isRight = isRight)
                }
                override fun onReleaseModifiers() {
                    releaseArmedModifiers()
                }
                override fun onToggleKeyboard() {
                    toggleKeyboard()
                }
                override fun schedulePendingTapFlush(token: Long, delayMs: Long) {
                    pendingTapJob?.cancel()
                    pendingTapJob = scope.launch {
                        delay(delayMs)
                        trackpadCtrl.onPendingTapTimeout(token)
                    }
                }
                override fun cancelPendingTapFlush() {
                    pendingTapJob?.cancel()
                    pendingTapJob = null
                }
            },
        )

        try {
            awaitEachGesture {
                val firstDown = awaitFirstDown(requireUnconsumed = false)
                firstDown.consume()
                // Touching the picture puts the capsule away at once (small + faded).
                capsuleDimmed = true
                userAdjustedViewport = true

                if (currentMenuExpanded) {
                    trackpadCtrl.cancelPendingTap()
                    currentOnMenuExpandedChange(false)
                    do {
                        val ev = awaitPointerEvent()
                        ev.changes.forEach { it.consume() }
                    } while (ev.changes.any { it.pressed })
                    return@awaitEachGesture
                }

                // 1. Hardware Stylus / Pen path (PT_PEN with pressure in BOTH modes)
                if (allowDirectMultiTouch && (firstDown.type == PointerType.Stylus || firstDown.type == PointerType.Eraser)) {
                    trackpadCtrl.flushPendingTap()
                    val flags = if (firstDown.type == PointerType.Eraser) 2 else 0
                    liveMapToStream(firstDown.position)?.let { (nx, ny) ->
                        currentOnPen(1, nx, ny, firstDown.pressure, 0, 0, flags)
                    }
                    var lastNorm = liveMapToStream(firstDown.position) ?: (0.5f to 0.5f)
                    try {
                        while (true) {
                            val ev = awaitPointerEvent()
                            ev.changes.forEach { it.consume() }
                            val pen = ev.changes.firstOrNull { it.id == firstDown.id } ?: ev.changes.firstOrNull()
                            if (pen == null || !pen.pressed) {
                                val endNorm = pen?.let { liveMapToStream(it.position) } ?: lastNorm
                                currentOnPen(3, endNorm.first, endNorm.second, 0f, 0, 0, flags)
                                break
                            }
                            for (h in pen.historical) {
                                liveMapToStream(h.position)?.let { (nx, ny) ->
                                    lastNorm = nx to ny
                                    currentOnPen(2, nx, ny, pen.pressure, 0, 0, flags)
                                }
                            }
                            liveMapToStream(pen.position)?.let { (nx, ny) ->
                                lastNorm = nx to ny
                                currentOnPen(2, nx, ny, pen.pressure, 0, 0, flags)
                            }
                        }
                    } finally {
                        // Nothing lingering
                    }
                    return@awaitEachGesture
                }

                // 2. Direct Touch Mode
                //    1-finger tap = left-click, 1-finger drag = immediate left-drag,
                //    1-finger long-press (350ms) / 2-finger tap = right-click, 2-finger pinch/drag = zoom & pan.
                val useDirect = allowDirectMultiTouch && currentState.touchMode == TouchMode.Direct

                if (useDirect) {
                    trackpadCtrl.flushPendingTap()
                    var edgeJob: Job? = null
                    var dragPos = firstDown.position

                    fun moveMouseTo(pos: Offset) {
                        liveMapToStream(pos)?.let { (x, y) ->
                            lastTapNormX = x
                            lastTapNormY = y
                            currentOnMouseMove(x, y)
                        }
                    }

                    fun syncEdgeAutoPan() {
                        if (computeEdgeAutoPanTarget(dragPos) != null) {
                            if (edgeJob?.isActive != true) {
                                edgeJob = scope.launch {
                                    while (true) {
                                        delay(16L)
                                        if (edgeAutoPan(dragPos)) moveMouseTo(dragPos) else break
                                    }
                                }
                            }
                        } else {
                            edgeJob?.cancel()
                            edgeJob = null
                        }
                    }

                    val directCtrl = DirectGestureController(
                        touchSlop = touchSlop,
                        pinchSlopPx = pinchSlopPx,
                        densityScale = density.density,
                        callbacks = object : DirectCallbacks {
                            override fun onMouseTo(pos: Offset) = moveMouseTo(pos)
                            override fun sendMouseButton(button: Int, down: Boolean) {
                                currentOnMouseButton(button, down)
                            }
                            override fun onLocalPinchPan(
                                centroid: Offset,
                                prevCentroid: Offset?,
                                span: Float,
                                prevSpan: Float,
                            ) {
                                applyLocalPinchPan(centroid, prevCentroid, span, prevSpan, recenterCursor = false)
                            }
                            override fun sendWheel(delta: Int, horizontal: Boolean) {
                                currentOnWheel(delta, horizontal)
                            }
                            override fun onDragStarted(pos: Offset) {
                                dragPos = pos
                                syncEdgeAutoPan()
                            }
                            override fun onDragMoved(pos: Offset) {
                                dragPos = pos
                                syncEdgeAutoPan()
                            }
                            override fun onDragEnded() {
                                edgeJob?.cancel()
                                edgeJob = null
                            }
                            override fun onHoldBuzz() = holdBuzz()
                            override fun onThreeFingerHaptic() {
                                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                            }
                            override fun onRipple(pos: Offset, isRight: Boolean) {
                                triggerRipple(pos, isRight = isRight)
                            }
                            override fun onReleaseModifiers() = releaseArmedModifiers()
                            override fun onToggleKeyboard() = toggleKeyboard()
                        },
                    )

                    directCtrl.onFirstDown(firstDown.position, SystemClock.uptimeMillis())
                    try {
                        while (true) {
                            val remaining = directCtrl.longPressRemainingMs(SystemClock.uptimeMillis())
                            val event = if (remaining != null) {
                                withTimeoutOrNull(remaining) { awaitPointerEvent() }
                            } else {
                                awaitPointerEvent()
                            }
                            if (event == null) {
                                directCtrl.onLongPressTimeout()
                                continue
                            }
                            event.changes.forEach { it.consume() }
                            val pressed = event.changes.filter { it.pressed }.map { it.position }
                            if (directCtrl.onPointerUpdate(pressed, SystemClock.uptimeMillis())) {
                                break
                            }
                        }
                    } finally {
                        edgeJob?.cancel()
                        edgeJob = null
                        directCtrl.onGestureFinally()
                    }
                    return@awaitEachGesture
                }

                // 3. Precision Trackpad Mode (laptop Precision Touchpad: deferred Tap 1 for tap-and-drag,
                //    no cursor fling, long-press / 2-finger tap = right-click, 2-finger pinch/pan canvas)
                // The mouse at the computer may have moved the cursor: start from where it shows.
                hostCursor.value.takeIf { it.visible }?.let {
                    cursorNormX = it.normX
                    cursorNormY = it.normY
                }
                trackpadCtrl.onFirstDown(firstDown.position, SystemClock.uptimeMillis())
                try {
                    while (true) {
                        val remaining = trackpadCtrl.longPressRemainingMs(SystemClock.uptimeMillis())
                        val event = if (remaining != null) {
                            withTimeoutOrNull(remaining) { awaitPointerEvent() }
                        } else {
                            awaitPointerEvent()
                        }
                        if (event == null) {
                            trackpadCtrl.onLongPressTimeout()
                            continue
                        }
                        event.changes.forEach { it.consume() }
                        val pressed = event.changes.filter { it.pressed }.map { it.position }
                        if (trackpadCtrl.onPointerUpdate(pressed, SystemClock.uptimeMillis())) {
                            break
                        }
                    }
                } finally {
                    trackpadCtrl.onGestureFinally()
                }
            }
        } finally {
            trackpadCtrl.cancelPendingTap()
        }
    }

    @Composable
    fun CursorOverlay() {
        val showLocalCursor = state.cursorVisible && state.touchMode == TouchMode.Trackpad
        val showHostCursor = hostCursorVisible
        val showCursor = showLocalCursor || showHostCursor
        val hasContainer = videoContainerSize.width > 0 && videoContainerSize.height > 0
        if (!showCursor || !hasContainer) return
        val glyph = state.cursorGlyphs[state.currentCursorId]
        // Phone px per host desktop px: the cursor image arrives at the size the host shows it,
        // so drawing it at this scale makes it as large as on the remote screen, zoom included.
        val hostToScreen = hostDesktopToScreenScale(
            cw = videoContainerSize.width.toFloat(),
            ch = videoContainerSize.height.toFloat(),
            sw = state.streamMeta.width,
            sh = state.streamMeta.height,
            monitor = state.monitors.getOrNull(state.currentMonitorIndex),
            zoom = zoomScale,
        )
        val minCursorSidePx = with(density) { MIN_CURSOR_BOX_DP.dp.toPx() }
        if (glyph != null) {
            // Size depends only on glyph & zoom; read cursor coordinates inside Modifier.offset { ... }
            // so trackpad motion skips Compose recomposition completely (placement phase only).
            val baseRect = computeCursorOverlayRect(
                cursorX = 0f,
                cursorY = 0f,
                rawW = glyph.width,
                rawH = glyph.height,
                dispW = glyph.displayWidth,
                dispH = glyph.displayHeight,
                hotX = glyph.hotX,
                hotY = glyph.hotY,
                hostToScreen = hostToScreen,
                minCursorSidePx = minCursorSidePx,
            )
            val hotShiftX = glyph.hotX * (baseRect.drawW.toFloat() / glyph.width.coerceAtLeast(1))
            val hotShiftY = glyph.hotY * (baseRect.drawH.toFloat() / glyph.height.coerceAtLeast(1))
            Image(
                bitmap = glyph.bitmap,
                contentDescription = null,
                contentScale = ContentScale.FillBounds,
                filterQuality = FilterQuality.Medium,
                modifier = Modifier
                    .offset {
                        val hc = hostCursor.value
                        val curX = if (hc.visible) hc.normX else cursorNormX
                        val curY = if (hc.visible) hc.normY else cursorNormY
                        val pos = liveStreamToScreen(curX, curY)
                        if (pos != null) {
                            IntOffset(
                                (pos.x - hotShiftX).roundToInt(),
                                (pos.y - hotShiftY).roundToInt(),
                            )
                        } else {
                            IntOffset.Zero
                        }
                    }
                    .size(
                        width = with(density) { baseRect.drawW.toDp() },
                        height = with(density) { baseRect.drawH.toDp() },
                    ),
            )
        } else {
            val arrowPath = remember { Path() }
            Canvas(modifier = Modifier.fillMaxSize()) {
                val hc = hostCursor.value
                val curX = if (hc.visible) hc.normX else cursorNormX
                val curY = if (hc.visible) hc.normY else cursorNormY
                val pos = liveStreamToScreen(curX, curY) ?: return@Canvas
                // No shape from the host yet: a Windows arrow is ~17 px tall at 100% scale
                // (path height is 1.12 × s).
                val s = maxOf(17f * hostToScreen, minCursorSidePx * 0.6f) / 1.12f
                arrowPath.reset()
                arrowPath.moveTo(pos.x, pos.y)
                arrowPath.lineTo(pos.x, pos.y + s)
                arrowPath.lineTo(pos.x + s * 0.28f, pos.y + s * 0.74f)
                arrowPath.lineTo(pos.x + s * 0.50f, pos.y + s * 1.12f)
                arrowPath.lineTo(pos.x + s * 0.66f, pos.y + s * 1.04f)
                arrowPath.lineTo(pos.x + s * 0.44f, pos.y + s * 0.66f)
                arrowPath.lineTo(pos.x + s * 0.76f, pos.y + s * 0.62f)
                arrowPath.close()
                drawPath(
                    path = arrowPath,
                    color = Color(0xCC0D0D12),
                    style = Stroke(width = 2.6.dp.toPx(), join = StrokeJoin.Round),
                )
                drawPath(path = arrowPath, color = Color.White)
            }
        }
    }

    @Composable
    fun TapRippleOverlay() {
        val showRipple by remember {
            derivedStateOf { tapPos != null && rippleProgress.value < 1f }
        }
        if (!showRipple) return
        Canvas(modifier = Modifier.fillMaxSize()) {
            val rPos = tapPos ?: return@Canvas
            val rp = rippleProgress.value
            if (rp >= 1f) return@Canvas
            val radius = (6.dp + 16.dp * rp).toPx()
            val alpha = (1f - rp).coerceIn(0f, 1f)
            drawCircle(
                color = (if (tapIsRight) Color(0xFFFFD60A) else Color.White).copy(alpha = alpha * 0.72f),
                radius = radius,
                center = rPos,
                style = Stroke(width = 1.75.dp.toPx()),
            )
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
    ) {
        // Fullscreen Edge-to-Edge Canvas (unified across portrait, landscape, and tablet)
        Box(
            modifier = Modifier
                .fillMaxSize()
                .onSizeChanged { newSize ->
                    videoContainerSize = newSize
                    applyInitialWindowFocus(newSize)
                },
        ) {
            VideoSurface(
                streamWidth = state.streamMeta.width,
                streamHeight = state.streamMeta.height,
                onSurfaceReady = onSurfaceReady,
                onSurfaceDestroyed = onSurfaceDestroyed,
                zoomScale = zoomScale,
                panX = panX,
                panY = liveEffectivePanY(),
                cornerRadius = 0.dp,
                modifier = Modifier.fillMaxSize(),
            )
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .trackpadGestureInput(
                        allowDirectMultiTouch = true,
                    ),
            )
            CursorOverlay()
            TapRippleOverlay()

            if (state.hintCode == HINT_NO_DISPLAY) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(Color(0xCC0B0C10)),
                    contentAlignment = Alignment.Center,
                ) {
                    NoDisplayHintContent(
                        vdriverStatus = state.vdriverStatus,
                        vdriverError = state.vdriverError,
                        compact = false,
                        onInstallDriver = onInstallVirtualDisplayDriver,
                        onOpenCreate = onOpenCreateVirtualDisplay,
                    )
                }
            } else if (state.hintCode == HINT_RDP) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(Color(0xCC0B0C10)),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = state.hintMessage.ifBlank { "对方正处于 Windows 远程桌面 (RDP) 会话中，断开 RDP 后画面会自动恢复" },
                        color = Color(0xFFFFC865),
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium,
                        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                        modifier = Modifier
                            .widthIn(max = 420.dp)
                            .padding(horizontal = 24.dp),
                    )
                }
            }
        }

        // Optional lightweight live FPS + RTT HUD badge in Fullscreen (never intercepts touch)
        if (state.quality.showStatsHud) {
            StatsHudBadge(liveStats, Modifier.align(Alignment.TopStart))
        }

        // Tap-outside scrim for floating menu
        if (menuExpanded) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                    ) {
                        capsuleDimmed = true
                        onMenuExpandedChange(false)
                    },
            )
        }

        // Floating Liquid Glass Capsule positioned at TopCenter (clears Windows top-right - □ ×,
        // top-left back/tabs, camera punch-hole even with hidden status bar, and edge-back gestures).
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier
                .align(Alignment.TopCenter)
                .displayCutoutPadding()
                .navigationBarsPadding()
                .padding(top = 8.dp, start = 10.dp, end = 10.dp, bottom = 10.dp),
        ) {
            FloatingGlass(
                cornerRadius = 999.dp,
                darkOverlay = true,
                elevation = 12.dp,
                modifier = Modifier
                    .alpha(capsuleAlpha),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .height(grow(36f, 42f).dp)
                        .padding(horizontal = 4.dp),
                ) {
                    CapsuleItem(g = capsuleGrow, contentDescription = s.back, onClick = {
                        lastCapsuleTouchMs = System.currentTimeMillis()
                        onReturnToHub()
                    }) {
                        BackArrowIcon(tint = Color.White, size = grow(18f, 20f).dp, strokeWidth = 1.9.dp)
                    }

                    CapsuleDivider()

                    val isTrackpad = state.touchMode == TouchMode.Trackpad
                    CapsuleItem(
                        g = capsuleGrow,
                        contentDescription = if (s.isEn) "Switch touch mode" else "切换触控模式",
                        horizontalPadding = 11.dp,
                        onClick = {
                            lastCapsuleTouchMs = System.currentTimeMillis()
                            val next = if (isTrackpad) TouchMode.Direct else TouchMode.Trackpad
                            onSetTouchMode(next)
                            onShowToast(
                                if (next == TouchMode.Trackpad) {
                                    if (s.isEn) {
                                        "Trackpad: 1-finger cursor, 2-finger pinch/pan, bottom-right wheel to scroll"
                                    } else {
                                        "触控板：单指移光标，双指缩放拖动，右下轮盘滚动"
                                    }
                                } else {
                                    if (s.isEn) {
                                        "Touch: tap directly, 2-finger pinch/pan, bottom-right wheel to scroll"
                                    } else {
                                        "直触：点哪按哪，双指缩放拖动，右下轮盘滚动"
                                    }
                                },
                            )
                        },
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                        ) {
                            Icon(
                                imageVector = if (isTrackpad) Icons.Rounded.Mouse else Icons.Rounded.TouchApp,
                                contentDescription = null,
                                tint = Color.White,
                                modifier = Modifier.size(grow(15f, 18f).dp),
                            )
                            Text(
                                text = if (isTrackpad) s.fsTrackpad else s.fsDirectTouch,
                                color = Color.White,
                                fontSize = grow(12.5f, 13.5f).sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                softWrap = false,
                            )
                        }
                    }

                    if (zoomScale > 1.02f) {
                        Box(
                            modifier = Modifier
                                .padding(horizontal = 3.dp)
                                .height(25.dp)
                                .clip(RoundedCornerShape(999.dp))
                                .background(RcInk.accent)
                                .semantics { contentDescription = if (s.isEn) "Reset zoom" else "恢复全屏" }
                                .liquidPress(pressedScale = 0.9f) {
                                    lastCapsuleTouchMs = System.currentTimeMillis()
                                    userAdjustedViewport = true
                                    zoomScale = 1f
                                    panX = 0f
                                    panY = 0f
                                }
                                .padding(horizontal = 9.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = String.format(java.util.Locale.US, "%.1f×", zoomScale),
                                color = RcInk.onAccent,
                                fontSize = grow(11.5f, 12.5f).sp,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                softWrap = false,
                            )
                        }
                    }

                    CapsuleDivider()

                    CapsuleItem(g = capsuleGrow, contentDescription = s.fsKeyboard, active = inputBarOpen, onClick = {
                        lastCapsuleTouchMs = System.currentTimeMillis()
                        toggleKeyboard()
                    }) {
                        Icon(
                            imageVector = Icons.Rounded.Keyboard,
                            contentDescription = null,
                            tint = if (inputBarOpen) RcInk.onAccent else Color.White,
                            modifier = Modifier.size(grow(17f, 20f).dp),
                        )
                    }

                    CapsuleItem(g = capsuleGrow, contentDescription = s.rotateScreen, onClick = {
                        lastCapsuleTouchMs = System.currentTimeMillis()
                        onToggleOrientation()
                    }) {
                        Icon(
                            imageVector = Icons.Rounded.ScreenRotation,
                            contentDescription = null,
                            tint = Color.White,
                            modifier = Modifier.size(grow(16f, 19f).dp),
                        )
                    }

                    CapsuleItem(g = capsuleGrow, contentDescription = s.fsMenu, active = menuExpanded, neutralActive = true, onClick = {
                        lastCapsuleTouchMs = System.currentTimeMillis()
                        onMenuExpandedChange(!menuExpanded)
                    }) {
                        Icon(
                            imageVector = Icons.Rounded.MoreHoriz,
                            contentDescription = null,
                            tint = Color.White,
                            modifier = Modifier.size(grow(17f, 20f).dp),
                        )
                    }
                }
            }

            Spacer(modifier = Modifier.height(8.dp))

            // Clean Floating Quality Popover (live stats + quality presets only)
            AnimatedVisibility(
                visible = menuExpanded,
                enter = fadeIn(tween(150)) + scaleIn(
                    initialScale = 0.92f,
                    transformOrigin = TransformOrigin(0.5f, 0f),
                    animationSpec = spring(
                        dampingRatio = Spring.DampingRatioNoBouncy,
                        stiffness = Spring.StiffnessMedium,
                    ),
                ),
                exit = fadeOut(tween(120)) + scaleOut(
                    targetScale = 0.94f,
                    transformOrigin = TransformOrigin(0.5f, 0f),
                ),
            ) {
                val stats = liveStats.value
                val curMonObj = state.monitors.getOrNull(state.currentMonitorIndex)
                val curMon = if (curMonObj != null) {
                    s.monitorTitle(curMonObj.index, curMonObj.primary, curMonObj.isVirtual, curMonObj.slot)
                } else {
                    "${s.monPrimary} 1"
                }
                val activeWin = state.activeWindow
                val fallbackPc = if (s.isEn) "Computer" else "电脑"
                val headerTitle = if (activeWin != null) {
                    "${activeWin.appName} · $curMon"
                } else {
                    "${state.activeDevice?.name ?: fallbackPc} · $curMon"
                }
                val pathLabel = when (stats.pathKind) {
                    "direct" -> s.statusDirect
                    "relay" -> s.statusRelay
                    "public" -> if (s.isEn) "Trying direct" else "等待直连"
                    else -> ""
                }
                val showRouteOption = state.ownRelayCount > 0 || state.activeDevice?.hasSelfHostedRelay == true
                val cfg = LocalConfiguration.current
                val compactPopover = cfg.screenHeightDp < 480
                val maxPopoverH = (cfg.screenHeightDp.dp - 76.dp).coerceAtLeast(160.dp)
                val maxPopoverW = (cfg.screenWidthDp.dp - 24.dp).coerceAtLeast(220.dp)

                FloatingGlass(
                    cornerRadius = 20.dp,
                    darkOverlay = true,
                    elevation = 20.dp,
                    modifier = Modifier
                        .widthIn(max = maxPopoverW)
                        .width(304.dp)
                        .heightIn(max = maxPopoverH),
                ) {
                    Column(
                        modifier = Modifier
                            .background(Color(0x99141416))
                            .verticalScroll(rememberScrollState())
                            // Consume taps inside the popover so gaps between rows/segments never dismiss it
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                            ) {},
                    ) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(
                                    horizontal = 16.dp,
                                    vertical = if (compactPopover) 10.dp else 14.dp,
                                ),
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(7.dp),
                            ) {
                                StatusDot(color = c.green, size = 7.dp)
                                Text(
                                    text = headerTitle,
                                    color = RcInk.primary,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 15.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                if (state.privacyScreen) {
                                    Text(
                                        text = s.privacyScreen,
                                        color = c.green,
                                        fontSize = 11.sp,
                                        fontWeight = FontWeight.SemiBold,
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(999.dp))
                                            .background(c.green.copy(alpha = 0.18f))
                                            .padding(horizontal = 7.dp, vertical = 2.dp),
                                    )
                                }
                            }
                            if (activeWin != null && activeWin.title.isNotEmpty()) {
                                Text(
                                    text = activeWin.title,
                                    color = RcInk.secondary,
                                    fontSize = 13.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.padding(top = 3.dp),
                                )
                            }
                            Text(
                                text = buildString {
                                    append("${state.streamMeta.width}×${state.streamMeta.height}")
                                    append(" · ${stats.fps} fps · ${stats.rttMs} ms")
                                    if (pathLabel.isNotEmpty()) append(" · $pathLabel")
                                },
                                color = RcInk.secondary,
                                fontSize = 12.sp,
                                style = TextStyle(fontFeatureSettings = "tnum"),
                                modifier = Modifier.padding(top = 3.dp),
                            )
                        }

                        MenuHairline()
                        MonitorManagementSection(
                            monitors = state.monitors,
                            currentIndex = state.currentMonitorIndex,
                            canCreate = state.sessionPhase == SessionPhase.Connected &&
                                state.monitors.count { it.isVirtual } < MAX_VIRTUAL_DISPLAYS,
                            privacyScreen = state.privacyScreen,
                            privacyAllowed = state.privacyAllowed,
                            autoPrivacy = state.vdisplayPref.autoPrivacy,
                            pendingPrivacy = state.pendingPrivacy,
                            canTogglePrivacy = state.sessionPhase == SessionPhase.Connected && state.privacyAllowed,
                            onTogglePrivacyScreen = onTogglePrivacyScreen,
                            onToggleAutoPrivacy = onToggleAutoPrivacy,
                            onSelectMonitor = { idx ->
                                onSelectMonitor(idx)
                                onMenuExpandedChange(false)
                            },
                            onCloseVirtualDisplay = onCloseVirtualDisplay,
                            onOpenCreateVirtualDisplay = {
                                onMenuExpandedChange(false)
                                onOpenCreateVirtualDisplay()
                            },
                            modifier = Modifier.padding(
                                horizontal = 16.dp,
                                vertical = if (compactPopover) 10.dp else 14.dp,
                            ),
                        )

                        MenuHairline()
                        QualitySettingsSection(
                            quality = state.quality,
                            onUpdateQuality = onUpdateQuality,
                            showRouteOption = showRouteOption,
                            routeHint = if (pathLabel.isNotEmpty()) {
                                if (s.isEn) "Current: $pathLabel" else "当前：$pathLabel"
                            } else {
                                ""
                            },
                            compact = compactPopover,
                            modifier = Modifier.padding(
                                horizontal = 16.dp,
                                vertical = if (compactPopover) 10.dp else 14.dp,
                            ),
                        )

                        MenuHairline()
                        AudioSettingsSection(
                            audio = state.audio,
                            onToggleEnabled = onToggleAudioEnabled,
                            onSetVolume = onSetAudioVolume,
                            onToggleHostMute = onToggleHostAudioMute,
                            onSetHostVolume = onSetHostAudioVolume,
                            onSetLossless = onSetAudioLossless,
                            onSetChannels = onSetAudioChannels,
                            compact = compactPopover,
                            modifier = Modifier.padding(
                                horizontal = 16.dp,
                                vertical = if (compactPopover) 10.dp else 14.dp,
                            ),
                        )

                        MenuHairline()
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .liquidPress(pressedScale = 0.98f) {
                                    onMenuExpandedChange(false)
                                    onToggleMouseLock()
                                }
                                .padding(
                                    horizontal = 16.dp,
                                    vertical = if (compactPopover) 10.dp else 12.dp,
                                ),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = if (mouseLocked) {
                                        if (s.isEn) "Unlock Mouse (Game Look)" else "解锁鼠标（游戏视角）"
                                    } else {
                                        if (s.isEn) "Lock Mouse (Game Look)" else "锁定鼠标（游戏视角）"
                                    },
                                    color = Color.White,
                                    fontSize = 13.5.sp,
                                    fontWeight = FontWeight.Medium,
                                )
                                Text(
                                    text = if (s.isEn) {
                                        "External mouse relative turn · Esc to unlock"
                                    } else {
                                        "外接鼠标无限转向 · 按 Esc 解锁"
                                    },
                                    color = Color(0x99EBEBF5),
                                    fontSize = 11.sp,
                                )
                            }
                            if (mouseLocked) {
                                Box(
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(999.dp))
                                        .background(c.accent.copy(alpha = 0.28f))
                                        .padding(horizontal = 8.dp, vertical = 3.dp),
                                ) {
                                    Text(
                                        text = if (s.isEn) "ON" else "已锁定",
                                        color = c.accent,
                                        fontSize = 11.sp,
                                        fontWeight = FontWeight.SemiBold,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        if (mouseLocked) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .statusBarsPadding()
                    .padding(top = if (incomingAskVisible) 74.dp else 10.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(Color(0xB314161D))
                    .liquidPress(pressedScale = 0.95f) { onToggleMouseLock() }
                    .padding(horizontal = 14.dp, vertical = 7.dp),
            ) {
                Text(
                    text = if (s.isEn) "Unlock Mouse (Esc)" else "解锁鼠标 (Esc)",
                    color = Color.White,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }

        // Ultra-clean Left-Thumb Pan Joystick (both Direct and Trackpad modes, when zoomed in):
        // Moves the zoomed viewport smoothly. In Trackpad mode it also keeps the mouse cursor
        // riding cleanly in the visible screen so touching the screen never jumps back to an old
        // corner; in Direct mode it pans the viewport without moving the PC cursor.
        val isLandscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
        val joySizeDp = if (isLandscape) 100f else 98f
        val wheelSizeDp = if (isLandscape) 102f else 100f
        val wheelSidePad = if (isLandscape) 22.dp else 18.dp
        val wheelBottomPad = if (isLandscape) 26.dp else 32.dp
        AnimatedVisibility(
            visible = zoomScale > 1.05f && !menuExpanded,
            enter = fadeIn(tween(150)) + scaleIn(
                initialScale = 0.82f,
                animationSpec = spring(
                    dampingRatio = Spring.DampingRatioNoBouncy,
                    stiffness = Spring.StiffnessMedium,
                ),
            ),
            exit = fadeOut(tween(120)) + scaleOut(targetScale = 0.84f),
            modifier = Modifier
                .align(Alignment.BottomStart)
                .displayCutoutPadding()
                .navigationBarsPadding()
                .padding(start = wheelSidePad, bottom = wheelBottomPad),
        ) {
            var lastJoyMouseSyncMs by remember { mutableLongStateOf(0L) }
            VirtualPanJoystick(
                outerSizeDp = joySizeDp,
                onPanVelocity = { nx, ny, dtSec ->
                    val cw = videoContainerSize.width.toFloat().coerceAtLeast(1f)
                    val ch = videoContainerSize.height.toFloat().coerceAtLeast(1f)
                    val maxSpeed = maxOf(cw, ch) * 0.92f
                    val dx = -nx * maxSpeed * dtSec
                    val dy = -ny * maxSpeed * dtSec
                    if (dx != 0f || dy != 0f) {
                        userAdjustedViewport = true
                        val prevPanX = panX
                        val prevPanY = panY
                        val (cx, cy) = liveClampPan(prevPanX + dx, prevPanY + dy, zoomScale)
                        panX = cx
                        panY = cy

                        val st = currentState
                        if (st.touchMode == TouchMode.Trackpad) {
                            // The cursor keeps its spot on the phone screen: the PC desktop slides
                            // under it, so it moves across the desktop by the same amount as the view.
                            val nowMs = SystemClock.uptimeMillis()
                            val actualDx = cx - prevPanX
                            val actualDy = cy - prevPanY
                            val (vidW, vidH) = computeVideoRect(cw, ch, st.streamMeta.width, st.streamMeta.height)
                                ?: (cw to ch)
                            val effW = (vidW * zoomScale).coerceAtLeast(1f)
                            val effH = (vidH * zoomScale).coerceAtLeast(1f)
                            val shiftedX = (cursorNormX - actualDx / effW).coerceIn(0f, 1f)
                            val shiftedY = (cursorNormY - actualDy / effH).coerceIn(0f, 1f)
                            cursorNormX = shiftedX
                            cursorNormY = shiftedY
                            if (nowMs - lastJoyMouseSyncMs >= 16L) {
                                currentOnMouseMove(shiftedX, shiftedY)
                                lastJoyMouseSyncMs = nowMs
                            }
                        }
                    }
                },
                onRelease = {
                    if (currentState.touchMode == TouchMode.Trackpad) {
                        // Send the final position that throttling may have skipped.
                        currentOnMouseMove(cursorNormX, cursorNormY)
                    }
                },
            )
        }

        // Hollow Concentric Scroll Wheel (Click-Wheel style) anchored at Bottom-Right in both modes:
        // Tap = 1 scroll step, hold = steady constant-speed continuous scroll (up/down/left/right).
        AnimatedVisibility(
            visible = !menuExpanded,
            enter = fadeIn(tween(150)) + scaleIn(
                initialScale = 0.84f,
                animationSpec = spring(
                    dampingRatio = Spring.DampingRatioNoBouncy,
                    stiffness = Spring.StiffnessMedium,
                ),
            ),
            exit = fadeOut(tween(120)) + scaleOut(targetScale = 0.86f),
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .displayCutoutPadding()
                .navigationBarsPadding()
                .padding(end = wheelSidePad, bottom = wheelBottomPad),
        ) {
            VirtualScrollWheel(
                outerSizeDp = wheelSizeDp,
                onScrollStart = {
                    // In direct touch mode, align the remote cursor with the last tapped pane
                    // so Windows routes wheel events to that exact scrollable region.
                    if (currentState.touchMode == TouchMode.Direct) {
                        currentOnMouseMove(lastTapNormX, lastTapNormY)
                    }
                },
                onWheelStep = { delta, horizontal ->
                    currentOnWheel(delta, horizontal)
                },
            )
        }

        // Shortcut + visible draft bar just under the capsule; the PC keyboard unfolds from it.
        // Neither touches the bottom of the screen, so they never fight the phone keyboard for space.
        val screenHDp = config.screenHeightDp.toFloat()
        val capsuleBottomDp = 8f + grow(38f, 42f) + 6f
        val compactKeys = screenHDp < 480f
        AnimatedVisibility(
            visible = inputBarOpen && !menuExpanded,
            enter = fadeIn(tween(120)) + slideInVertically(tween(120), initialOffsetY = { -it / 3 }),
            exit = fadeOut(tween(70)),
            modifier = Modifier
                .align(Alignment.TopCenter)
                .displayCutoutPadding()
                .padding(top = capsuleBottomDp.dp, start = 8.dp, end = 8.dp)
                .onGloballyPositioned { keyBarBottomPx = it.boundsInRoot().bottom.roundToInt() },
        ) {
            RemoteKeyBar(
                compact = compactKeys,
                phoneKeyboardOn = imeWanted && !pcKeyboardOpen,
                pcKeyboardOpen = pcKeyboardOpen,
                hasHardwareKeyboard = hasHardwareKeyboard,
                modStates = modStates,
                onToggleModifier = { toggleStickyModifier(it) },
                onKey = { scan ->
                    onTapKey(scan)
                    releaseArmedModifiers()
                },
                onChord = { mod, key ->
                    onTapChord(mod, key)
                    releaseArmedModifiers()
                },
                onSendDraft = { text, withEnter ->
                    sendDraftToRemote(text, withEnter)
                },
                onModifierChordText = { text ->
                    sendModifierChordText(text)
                },
                onDraftFocused = {
                    pcKeyboardOpen = false
                    imeWanted = true
                },
                onTogglePhoneKeyboard = {
                    if (imeWanted && !pcKeyboardOpen) {
                        imeWanted = false
                    } else {
                        pcKeyboardOpen = false
                        imeWanted = true
                    }
                },
                onTogglePcKeyboard = {
                    pcKeyboardOpen = !pcKeyboardOpen
                    if (pcKeyboardOpen) imeWanted = false
                },
            )
        }
    }
}

/**
 * Apple Liquid Glass pan joystick (left thumb) ported 1:1 from `android-v2.html` (`.joy.glass.dk` + `.k`).
 * Dark frosted circular glass body with top specular sheen & diagonal rim + translucent glass knob.
 */
@Composable
private fun VirtualPanJoystick(
    outerSizeDp: Float,
    onPanVelocity: (nx: Float, ny: Float, dtSec: Float) -> Unit,
    onRelease: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val currentOnPan by rememberUpdatedState(onPanVelocity)
    val currentOnRelease by rememberUpdatedState(onRelease)
    val haptics = LocalHapticFeedback.current
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()

    val knobSizeDp = outerSizeDp * 0.39f
    val maxTravelPx = with(density) { ((outerSizeDp - knobSizeDp) * 0.48f).dp.toPx() }.coerceAtLeast(1f)
    val currentMaxTravelPx by rememberUpdatedState(maxTravelPx)

    var knobX by remember { mutableFloatStateOf(0f) }
    var knobY by remember { mutableFloatStateOf(0f) }
    var active by remember { mutableStateOf(false) }
    val springHolder = remember { object { var job: Job? = null } }

    val baseAlphaState = animateFloatAsState(
        targetValue = if (active) 0.88f else 0.36f,
        animationSpec = tween(160),
        label = "joyAlpha",
    )
    val knobScaleState = animateFloatAsState(
        targetValue = if (active) 1.07f else 1f,
        animationSpec = spring(
            dampingRatio = Spring.DampingRatioNoBouncy,
            stiffness = Spring.StiffnessMedium,
        ),
        label = "joyKnobScale",
    )

    LaunchedEffect(active) {
        if (!active) return@LaunchedEffect
        var lastNs = 0L
        while (active) {
            withFrameNanos { nowNs ->
                if (lastNs != 0L) {
                    val dt = ((nowNs - lastNs) / 1_000_000_000f).coerceIn(0f, 0.05f)
                    val travel = currentMaxTravelPx
                    val rawNx = (knobX / travel).coerceIn(-1f, 1f)
                    val rawNy = (knobY / travel).coerceIn(-1f, 1f)
                    val mag = hypot(rawNx.toDouble(), rawNy.toDouble()).toFloat().coerceAtMost(1f)
                    val deadzone = 0.06f
                    if (mag > deadzone) {
                        val remapped = ((mag - deadzone) / (1f - deadzone)).coerceIn(0f, 1f)
                        val curved = remapped.pow(1.4f)
                        val scale = curved / mag
                        currentOnPan(rawNx * scale, rawNy * scale, dt)
                    }
                }
                lastNs = nowNs
            }
        }
    }

    // Airy light-gray translucent glass matching idle floating capsule lightness
    val glassFill = Brush.verticalGradient(
        listOf(Color(0x5C4C505E), Color(0x4A2B2E38)),
    )
    val glassRim = Brush.linearGradient(
        0.0f to Color(0x5CFFFFFF),
        0.35f to Color(0x1EFFFFFF),
        0.65f to Color(0x0DFFFFFF),
        1.0f to Color(0x2BFFFFFF),
    )
    val knobRim = Brush.verticalGradient(
        0.0f to Color(0x8AFFFFFF),
        0.50f to Color(0x28FFFFFF),
        1.0f to Color(0x14FFFFFF),
    )

    Box(
        modifier = modifier
            .size(outerSizeDp.dp)
            .graphicsLayer { alpha = baseAlphaState.value }
            .clip(CircleShape)
            .background(glassFill)
            .drawWithContent {
                drawContent()
                drawCircle(
                    brush = Brush.verticalGradient(
                        0.0f to Color(0x24FFFFFF),
                        0.26f to Color.Transparent,
                    ),
                )
            }
            .border(width = 0.85.dp, brush = glassRim, shape = CircleShape)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    springHolder.job?.cancel()
                    springHolder.job = null
                    active = true
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)

                    fun updateStick(pos: Offset) {
                        val center = Offset(size.width * 0.5f, size.height * 0.5f)
                        val travel = currentMaxTravelPx
                        var dx = pos.x - center.x
                        var dy = pos.y - center.y
                        val dist = hypot(dx.toDouble(), dy.toDouble()).toFloat()
                        if (dist > travel && dist > 0f) {
                            val k = travel / dist
                            dx *= k
                            dy *= k
                        }
                        knobX = dx
                        knobY = dy
                    }

                    val pointerId = down.id
                    try {
                        updateStick(down.position)
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == pointerId } ?: break
                            change.consume()
                            if (!change.pressed) break
                            updateStick(change.position)
                        }
                    } finally {
                        active = false
                        currentOnRelease()
                        if (scope.isActive) {
                            springHolder.job = scope.launch {
                                animate(
                                    typeConverter = Offset.VectorConverter,
                                    initialValue = Offset(knobX, knobY),
                                    targetValue = Offset.Zero,
                                    animationSpec = spring(
                                        dampingRatio = Spring.DampingRatioMediumBouncy,
                                        stiffness = Spring.StiffnessMedium,
                                    ),
                                ) { value, _ ->
                                    if (!active) {
                                        knobX = value.x
                                        knobY = value.y
                                    }
                                }
                            }
                        } else {
                            knobX = 0f
                            knobY = 0f
                        }
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        // Frosted glass inner thumb knob (`.joy .k`)
        Box(
            modifier = Modifier
                .offset { IntOffset(knobX.roundToInt(), knobY.roundToInt()) }
                .graphicsLayer {
                    val s = knobScaleState.value
                    scaleX = s
                    scaleY = s
                }
                .size(knobSizeDp.dp)
                .clip(CircleShape)
                .background(if (active) Color(0x78FFFFFF) else Color(0x52FFFFFF))
                .border(width = 0.85.dp, brush = knobRim, shape = CircleShape),
        )
    }
}

/**
 * Apple Liquid Glass circular scroll wheel (bottom-right) ported 1:1 from `android-v2.html`
 * (`.wheel.glass.dk` + `.wheel::before` + `.wheel .a`), tuned to airy light-gray idle
 * translucency matching the unactivated fullscreen capsule.
 */
@Composable
private fun VirtualScrollWheel(
    outerSizeDp: Float,
    onScrollStart: () -> Unit,
    onWheelStep: (delta: Int, horizontal: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val currentOnScrollStart by rememberUpdatedState(onScrollStart)
    val currentOnWheelStep by rememberUpdatedState(onWheelStep)
    val haptics = LocalHapticFeedback.current

    var activeDir by remember { mutableStateOf<ScrollWheelDir?>(null) }
    var dirEpoch by remember { mutableIntStateOf(0) }

    val wheelAlphaState = animateFloatAsState(
        targetValue = if (activeDir != null) 0.90f else 0.36f,
        animationSpec = tween(160),
        label = "scrollWheelAlpha",
    )

    fun emitStep(dir: ScrollWheelDir) {
        when (dir) {
            ScrollWheelDir.Up -> currentOnWheelStep(120, false)
            ScrollWheelDir.Down -> currentOnWheelStep(-120, false)
            ScrollWheelDir.Left -> currentOnWheelStep(-120, true)
            ScrollWheelDir.Right -> currentOnWheelStep(120, true)
        }
    }

    LaunchedEffect(activeDir, dirEpoch) {
        val dir = activeDir ?: return@LaunchedEffect
        val epoch = dirEpoch
        delay(230L)
        while (activeDir == dir && dirEpoch == epoch) {
            emitStep(dir)
            delay(75L)
        }
    }

    // Airy light-gray translucent glass matching idle floating capsule lightness
    val glassFill = Brush.verticalGradient(
        listOf(Color(0x5C4C505E), Color(0x4A2B2E38)),
    )
    val glassRim = Brush.linearGradient(
        0.0f to Color(0x5CFFFFFF),
        0.35f to Color(0x1EFFFFFF),
        0.65f to Color(0x0DFFFFFF),
        1.0f to Color(0x2BFFFFFF),
    )

    Box(
        modifier = modifier
            .size(outerSizeDp.dp)
            .graphicsLayer { alpha = wheelAlphaState.value }
            .clip(CircleShape)
            .background(glassFill)
            .border(width = 0.85.dp, brush = glassRim, shape = CircleShape)
            .semantics { contentDescription = "Scroll wheel" }
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val cx = size.width * 0.5f
                    val cy = size.height * 0.5f
                    val outerR = minOf(cx, cy)
                    val innerR = outerR * 0.42f

                    fun resolveDir(pos: Offset): ScrollWheelDir? {
                        val dx = pos.x - cx
                        val dy = pos.y - cy
                        val dist = hypot(dx.toDouble(), dy.toDouble()).toFloat()
                        if (dist < innerR * 0.62f || dist > outerR * 1.18f) return null
                        return if (abs(dy) >= abs(dx)) {
                            if (dy < 0f) ScrollWheelDir.Up else ScrollWheelDir.Down
                        } else {
                            if (dx < 0f) ScrollWheelDir.Left else ScrollWheelDir.Right
                        }
                    }

                    val initialDir = resolveDir(down.position)
                    if (initialDir == null) {
                        down.consume()
                        do {
                            val ev = awaitPointerEvent()
                            ev.changes.forEach { it.consume() }
                        } while (ev.changes.any { it.pressed })
                        return@awaitEachGesture
                    }

                    down.consume()
                    currentOnScrollStart()
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    activeDir = initialDir
                    dirEpoch++
                    emitStep(initialDir)

                    val pointerId = down.id
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == pointerId } ?: break
                            change.consume()
                            if (!change.pressed) break
                            val nextDir = resolveDir(change.position)
                            if (nextDir != activeDir) {
                                activeDir = nextDir
                                if (nextDir != null) {
                                    dirEpoch++
                                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                    emitStep(nextDir)
                                }
                            }
                        }
                    } finally {
                        activeDir = null
                    }
                }
            },
    ) {
        Spacer(
            modifier = Modifier
                .fillMaxSize()
                .drawWithCache {
                    val cx = size.width * 0.5f
                    val cy = size.height * 0.5f
                    val centerOffset = Offset(cx, cy)
                    val outerR = minOf(cx, cy)
                    val innerR = outerR * 0.42f
                    val midR = (outerR + innerR) * 0.5f
                    val ringW = outerR - innerR
                    val spotR = ringW * 0.44f
                    val sheenBrush = Brush.verticalGradient(
                        0.0f to Color(0x22FFFFFF),
                        0.26f to Color.Transparent,
                    )
                    val innerStroke = Stroke(width = 0.9.dp.toPx())
                    val arm = 3.8.dp.toPx()
                    val depth = 2.6.dp.toPx()
                    val chevStroke = Stroke(
                        width = 2.1.dp.toPx(),
                        cap = StrokeCap.Round,
                        join = StrokeJoin.Round,
                    )
                    val chevrons = listOf(
                        ScrollWheelDir.Up,
                        ScrollWheelDir.Down,
                        ScrollWheelDir.Left,
                        ScrollWheelDir.Right,
                    ).map { dir ->
                        val center = when (dir) {
                            ScrollWheelDir.Up -> Offset(cx, cy - midR)
                            ScrollWheelDir.Down -> Offset(cx, cy + midR)
                            ScrollWheelDir.Left -> Offset(cx - midR, cy)
                            ScrollWheelDir.Right -> Offset(cx + midR, cy)
                        }
                        val path = Path().apply {
                            when (dir) {
                                ScrollWheelDir.Up -> {
                                    moveTo(center.x - arm, center.y + depth * 0.55f)
                                    lineTo(center.x, center.y - depth * 0.95f)
                                    lineTo(center.x + arm, center.y + depth * 0.55f)
                                }
                                ScrollWheelDir.Down -> {
                                    moveTo(center.x - arm, center.y - depth * 0.55f)
                                    lineTo(center.x, center.y + depth * 0.95f)
                                    lineTo(center.x + arm, center.y - depth * 0.55f)
                                }
                                ScrollWheelDir.Left -> {
                                    moveTo(center.x + depth * 0.55f, center.y - arm)
                                    lineTo(center.x - depth * 0.95f, center.y)
                                    lineTo(center.x + depth * 0.55f, center.y + arm)
                                }
                                ScrollWheelDir.Right -> {
                                    moveTo(center.x - depth * 0.55f, center.y - arm)
                                    lineTo(center.x + depth * 0.95f, center.y)
                                    lineTo(center.x - depth * 0.55f, center.y + arm)
                                }
                            }
                        }
                        ScrollChevronGeometry(dir = dir, center = center, path = path)
                    }

                    onDrawBehind {
                        val pressedDir = activeDir

                        // Top specular sheen matching `.glass::before`
                        drawCircle(brush = sheenBrush)

                        // Recessed center circle: soft airy mist so it stays light over white pages
                        drawCircle(
                            color = Color(0x24000000),
                            radius = innerR,
                            center = centerOffset,
                        )
                        drawCircle(
                            color = Color(0x29FFFFFF),
                            radius = innerR,
                            center = centerOffset,
                            style = innerStroke,
                        )

                        // 4 sleek SF-style chevrons (`.wheel .a`) with soft frosted press pill
                        for (chev in chevrons) {
                            val pressed = pressedDir == chev.dir
                            if (pressed) {
                                drawCircle(
                                    color = Color(0x38FFFFFF),
                                    radius = spotR,
                                    center = chev.center,
                                )
                            }
                            drawPath(
                                path = chev.path,
                                color = if (pressed) Color.White else Color(0xE8FFFFFF),
                                style = chevStroke,
                            )
                        }
                    }
                },
        )
    }
}

/**
 * One tappable slot on the fullscreen capsule. `g` (0 idle → 1 touched) grows it slightly.
 * `active` gives it a soft accent tint (or a neutral one for the `⋯` menu).
 */
@Composable
private fun CapsuleItem(
    g: Float,
    contentDescription: String,
    active: Boolean = false,
    neutralActive: Boolean = false,
    horizontalPadding: Dp = 10.dp,
    onClick: () -> Unit,
    content: @Composable () -> Unit,
) {
    val bg by animateColorAsState(
        targetValue = when {
            !active -> Color.Transparent
            neutralActive -> Color(0x29FFFFFF)
            else -> RcInk.accent
        },
        animationSpec = tween(160),
        label = "capsuleItemBg",
    )
    Box(
        modifier = Modifier
            .height((30f + 4f * g).dp)
            .widthIn(min = (32f + 6f * g).dp)
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .semantics { this.contentDescription = contentDescription }
            .liquidPress(pressedScale = 0.9f, onClick = onClick)
            .padding(horizontal = horizontalPadding * (0.9f + 0.1f * g)),
        contentAlignment = Alignment.Center,
    ) {
        content()
    }
}

@Composable
private fun CapsuleDivider() {
    Box(
        modifier = Modifier
            .padding(horizontal = 2.dp)
            .width(0.5.dp)
            .height(20.dp)
            .background(Color(0x2EFFFFFF)),
    )
}

/** Live FPS + RTT badge (never intercepts touch). Reads [liveStats] here so its 4 Hz updates recompose only the badge. */
@Composable
private fun StatsHudBadge(liveStats: State<LiveStats>, modifier: Modifier = Modifier) {
    val stats = liveStats.value
    val hudText = buildString {
        if (stats.fps > 0) append("${stats.fps} fps")
        if (stats.rttMs > 0) {
            if (isNotEmpty()) append(" · ")
            append("${stats.rttMs} ms")
        }
    }
    if (hudText.isEmpty()) return
    Box(
        modifier = modifier
            .displayCutoutPadding()
            .padding(start = 12.dp, top = 12.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(Color(0x730E1014))
            .border(0.5.dp, Color(0x2BFFFFFF), RoundedCornerShape(999.dp))
            .padding(horizontal = 9.dp, vertical = 4.dp),
    ) {
        Text(
            text = hudText,
            color = Color(0xE6FFFFFF),
            style = TextStyle(
                fontSize = 11.5.sp,
                fontWeight = FontWeight.Medium,
                fontFeatureSettings = "tnum",
            ),
            maxLines = 1,
        )
    }
}

@Composable
private fun MenuHairline() {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(0.5.dp)
            .background(RcInk.hairline),
    )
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
    val (clampedX, clampedY) = clampPanOffset(rawPanX, rawPanY, targetZoom, cw, ch, sw, sh)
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
private const val MIN_CURSOR_BOX_DP = 16f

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
    val maxX = ((vr.first * scale - cw).coerceAtLeast(0f)) * 0.5f
    val maxY = ((vr.second * scale - ch).coerceAtLeast(0f)) * 0.5f
    return px.coerceIn(-maxX, maxX) to py.coerceIn(-maxY, maxY)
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
): Pair<Float, Float>? {
    val (baseW, baseH) = computeVideoRect(cw, ch, sw, sh) ?: return null
    // Exact mirror of GlVideoSurfaceView.drawFrame() & fragment shader uVideoRect math
    val scaledW = baseW * scale
    val scaledH = baseH * scale
    val left = cw * 0.5f + px - scaledW * 0.5f
    val top = ch * 0.5f + py - scaledH * 0.5f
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
