package com.rc.android.ui

import android.view.PointerIcon as AndroidPointerIcon

import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.PixelCopy
import android.view.Surface
import android.view.SurfaceView
import android.view.ViewTreeObserver
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.zIndex
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.pointerInteropFilter
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.viewmodel.compose.viewModel
import com.rc.android.nativebridge.RcNative
import com.rc.android.input.KbmOverlaySnapshot
import com.rc.android.input.ExternalMouseState
import com.rc.android.input.GameMouseCapture
import com.rc.android.input.GameMouseCursor
import com.rc.android.input.KbmBlankTapMode
import com.rc.android.input.KbmCameraMode
import com.rc.android.input.KbmControl
import com.rc.android.input.KbmGyroMode
import com.rc.android.input.KbmImportErrorCode
import com.rc.android.input.KbmImportResult
import com.rc.android.input.KbmPillPos
import com.rc.android.input.KbmPillPositions
import com.rc.android.input.KbmProfile
import org.json.JSONObject
import com.rc.android.input.VirtualGamepadLayoutConfig
import com.rc.android.input.VirtualGamepadLayoutStore
import com.rc.android.input.VirtualKbmGyroController
import com.rc.android.input.VirtualKbmHapticsPlayer
import com.rc.android.input.VirtualKbmTemplates
import com.rc.android.input.gameMouseCursor
import com.rc.android.input.isExternalPointerEvent
import com.rc.android.input.isTouchpadPinch
import com.rc.android.model.AppLayer
import com.rc.android.model.CursorGlyph
import com.rc.android.model.FeedbackPrefs
import com.rc.android.model.GDRIVER_FAILED
import com.rc.android.model.GDRIVER_INSTALLED
import com.rc.android.model.GDRIVER_INSTALLING
import com.rc.android.model.GDRIVER_UNKNOWN
import com.rc.android.model.HINT_ELEVATED
import com.rc.android.model.HINT_LOCKED
import com.rc.android.model.HINT_MAC_PERMISSION
import com.rc.android.model.HINT_NO_DISPLAY
import com.rc.android.model.HINT_RDP
import com.rc.android.model.HostCursor
import com.rc.android.model.LiveStats
import com.rc.android.model.QualityPrefs
import com.rc.android.model.RcUiState
import com.rc.android.model.SessionPhase
import com.rc.android.model.StreamMeta
import com.rc.android.model.TouchMode
import com.rc.android.model.VDRIVER_INSTALLED
import com.rc.android.state.ImeTargetEvent
import com.rc.android.state.RcViewModel
import com.rc.android.video.GlVideoSurfaceView
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.resume
import kotlin.math.roundToInt


// Restrict live zoom reads to the two existing overlays whose size/label depends on it.
// Cursor positions still read the live transform during placement/drawing.
@Composable
private fun ViewportZoom(zoom: State<Float>, content: @Composable (Float) -> Unit) {
    content(zoom.value)
}

internal fun offscreenCursorCenter(
    host: HostCursor,
    localX: Float,
    localY: Float,
    size: IntSize,
    stream: StreamMeta,
    scale: Float,
    panX: Float,
    panY: Float,
): Pair<Float, Float>? {
    val cw = size.width.toFloat()
    val ch = size.height.toFloat()
    val pos = mapStreamToScreen(
        if (host.visible) host.normX else localX,
        if (host.visible) host.normY else localY,
        cw, ch, stream.width, stream.height, scale, panX, panY,
    ) ?: return null
    if (pos.x >= 0f && pos.x < cw && pos.y >= 0f && pos.y < ch) return null
    return mapScreenToStream(Offset(cw / 2, ch / 2), cw, ch, stream.width, stream.height, scale, panX, panY)
}

// MainActivity draws these scrims in the same window, so they don't cause focus loss.
@Composable
private fun transferScrimVisible(vm: RcViewModel): Boolean =
    vm.sharedItems.collectAsState().value != null || vm.textPreview.collectAsState().value != null

@Composable
private fun FullscreenPointerHoverBox(
    vm: RcViewModel,
    hostToScreen: Float,
    mouseToRemote: Boolean,
    mouseCursor: GameMouseCursor,
    modifier: Modifier,
) {
    val context = LocalContext.current
    val density = LocalDensity.current
    val arrowGlyph by remember(vm) {
        vm.cursorVisual.map { it.arrowGlyph }.distinctUntilChanged()
    }.collectAsState(initial = vm.cursorVisual.value.arrowGlyph)
    val currentCursorGlyph by remember(vm) {
        vm.cursorVisual.map { it.cursorGlyphs[it.currentCursorId] }.distinctUntilChanged()
    }.collectAsState(initial = vm.cursorVisual.value.let { it.cursorGlyphs[it.currentCursorId] })

    val hiddenMousePointerIcon = remember(context) {
        val nativeIcon = runCatching {
            val emptyBmp = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
            AndroidPointerIcon.create(emptyBmp, 0f, 0f)
        }.getOrElse {
            AndroidPointerIcon.getSystemIcon(context, AndroidPointerIcon.TYPE_NULL)
        }
        PointerIcon(nativeIcon)
    }
    val pointerIconCache = remember(hostToScreen, density.density) {
        mutableMapOf<CursorGlyph, PointerIcon>()
    }
    fun buildHostPointerIcon(glyph: CursorGlyph?): PointerIcon {
        if (glyph == null || hostToScreen <= 0f) return PointerIcon.Default
        pointerIconCache[glyph]?.let { return it }
        val minCursorSidePx = with(density) { MIN_CURSOR_BOX_DP.dp.toPx() }
        val rect = computeCursorOverlayRect(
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
        val targetW = rect.drawW.coerceIn(1, 256)
        val targetH = rect.drawH.coerceIn(1, 256)
        val icon = runCatching {
            val src = glyph.bitmap.asAndroidBitmap()
            val bmp = if (src.width == targetW && src.height == targetH) {
                src
            } else {
                Bitmap.createScaledBitmap(src, targetW, targetH, true)
            }
            val hotX = (glyph.hotX * (targetW.toFloat() / glyph.width.coerceAtLeast(1)))
                .coerceIn(0f, (targetW - 1).toFloat())
            val hotY = (glyph.hotY * (targetH.toFloat() / glyph.height.coerceAtLeast(1)))
                .coerceIn(0f, (targetH - 1).toFloat())
            PointerIcon(AndroidPointerIcon.create(bmp, hotX, hotY))
        }.getOrDefault(PointerIcon.Default)
        if (pointerIconCache.size >= 64) pointerIconCache.clear()
        pointerIconCache[glyph] = icon
        return icon
    }
    val hostArrowPointerIcon = remember(arrowGlyph, pointerIconCache) {
        buildHostPointerIcon(arrowGlyph)
    }
    val currentHostPointerIcon = remember(currentCursorGlyph, hostArrowPointerIcon, pointerIconCache) {
        if (currentCursorGlyph != null) buildHostPointerIcon(currentCursorGlyph) else hostArrowPointerIcon
    }
    val activePointerIcon = when {
        !mouseToRemote -> hostArrowPointerIcon
        mouseCursor == GameMouseCursor.HIDDEN -> hiddenMousePointerIcon
        mouseCursor == GameMouseCursor.NATIVE -> hostArrowPointerIcon
        else -> currentHostPointerIcon
    }
    Box(
        modifier = modifier.pointerHoverIcon(
            activePointerIcon,
            overrideDescendants = mouseToRemote,
        ),
    )
}

internal inline fun toggleThreeFingerKeyboard(
    barOpen: Boolean, autoIme: Boolean, close: () -> Unit, open: (Boolean) -> Unit,
) {
    if (barOpen) close() else open(autoIme)
}

// Non-inline composable boundary keeps large Box subtrees in their own JVM method
// so FullscreenScreen stays well under DEX register limits in debug (D8) builds.
@Composable
private fun BoxScope.FullscreenSection(content: @Composable BoxScope.() -> Unit) = content()

data class FullscreenDeviceActions(
    val onSetTouchMode: (TouchMode) -> Unit,
    val onNativeMultiTouchChange: (Boolean) -> Unit,
    val onSetScrollSpeedPct: (Int) -> Unit = {},
    val onSetTrackpadSensitivityPct: (Int) -> Unit = {},
    val onSetClipboardSyncEnabled: (Boolean) -> Unit = {},
    val onUpdateFeedbackPrefs: ((FeedbackPrefs) -> FeedbackPrefs) -> Unit = {},
    val onResetFeedbackPrefs: () -> Unit = {},
    val onSetGlassTranslucency: (Int, Boolean) -> Unit = { _, _ -> },
    val onSetGlassBlur: (Int, Boolean) -> Unit = { _, _ -> },
    val onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
    val onToggleAudioEnabled: () -> Unit,
    val onToggleHostAudioMute: () -> Unit,
    val onSetAudioLossless: (Boolean) -> Unit,
    val onSetAudioChannels: (Int) -> Unit,
    val onSelectMonitor: (Int) -> Unit,
    val onOpenCreateVirtualDisplay: () -> Unit,
    val onCloseVirtualDisplay: (String) -> Unit,
    val onSetVirtualMain: (Boolean) -> Unit,
    val onSetMonitorDpi: (String, Int) -> Unit,
    val onToggleRememberMonitorDpi: () -> Unit = {},
    val onInstallVirtualDisplayDriver: () -> Unit,
    val onTogglePrivacyScreen: () -> Unit = {},
    val onToggleAutoPrivacy: () -> Unit = {},
    val onSetPrivacyOverlay: (Boolean) -> Unit = {},
    val onToggleLockOnDisconnect: () -> Unit = {},
    val onUnlockNow: () -> Unit = {},
    val onSubmitUnlockPassword: (String, Boolean) -> Unit = { _, _ -> },
)

data class FullscreenKbmBindings(
    val profiles: List<KbmProfile> = emptyList(),
    val pillPositions: KbmPillPositions = KbmPillPositions(),
    val deletedProfileName: String? = null,
    val onToggle: (Boolean) -> Unit = {},
    val onAcknowledgeRiskNotice: () -> Unit = {},
    val onSelectProfile: (String) -> Unit = {},
    val onSetCameraMode: (KbmCameraMode) -> Unit = {},
    val onSetBlankTapMode: (KbmBlankTapMode) -> Unit = {},
    val onSetSensitivity: (Float) -> Unit = {},
    val onSetOpacity: (Float) -> Unit = {},
    val onSetGyroMode: (KbmGyroMode) -> Unit = {},
    val onSetGyroSensitivity: (Float) -> Unit = {},
    val onSavePillPos: (Boolean, KbmPillPos) -> Unit = { _, _ -> },
    val onSaveLayout: (Boolean, List<KbmControl>) -> Unit = { _, _ -> },
    val onCreateProfile: () -> Unit = {},
    val onRenameProfile: (String, String) -> Unit = { _, _ -> },
    val onDuplicateProfile: (String) -> Unit = {},
    val onDeleteProfile: (String) -> Unit = {},
    val onUndoDeleteProfile: () -> Unit = {},
    val onExportShareCode: (KbmProfile) -> String = { "" },
    val onImportShareCode: (String) -> KbmImportResult = { KbmImportResult.Error(KbmImportErrorCode.INVALID_SCHEMA) },
)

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
    deviceActions: FullscreenDeviceActions,
    onTouchFrame: (IntArray) -> Unit,
    onMouseMove: (Float, Float) -> Unit,
    onMouseButton: (Int, Boolean) -> Unit,
    onImeProbe: (Float, Float) -> Long? = { _, _ -> null },
    imeTargets: SharedFlow<ImeTargetEvent>? = null,
    onRegisterImeInvalidation: ((() -> Unit)?) -> Unit = {},
    onRegisterHardwareKeyGate: ((() -> Boolean)?) -> Unit = {},
    onRegisterExternalGenericMotion: (((MotionEvent) -> Boolean)?) -> Unit = {},
    externalMouseState: ExternalMouseState = remember { ExternalMouseState() },
    gameMouse: GameMouseCapture? = null,
    onWheel: (Int, Boolean) -> Unit,
    onSendKey: (Int, Boolean) -> Unit,
    onShowToast: (String) -> Unit,
    onToggleVirtualGamepad: (Boolean) -> Unit = {},
    onVirtualGamepadState: (Int, Int, Int, Int, Int, Int, Int) -> Unit = { _, _, _, _, _, _, _ -> },
    onInstallGamepadDriver: () -> Unit = {},
    onDismissGamepadDriverBanner: () -> Unit = {},
    kbm: FullscreenKbmBindings = FullscreenKbmBindings(),
    onSurfaceReady: (Surface) -> Unit,
    onSurfaceDestroyed: (Surface) -> Unit,
    initialInputBarOpen: Boolean = false,
    onFirstRealFrameRendered: (() -> Unit)? = null,
    onRegisterHeroExitCapture: ((((Bitmap?) -> Unit) -> Unit)?) -> Unit = {},
    heroTransitionActive: Boolean = false,
) {
    val zh = LocalUiChinese.current
    val config = LocalConfiguration.current
    val density = LocalDensity.current
    val vm = viewModel<RcViewModel>()
    val fileTransfers by RcViewModel.visibleFileTransfers.collectAsState()
    var fsSendTextOpen by remember { mutableStateOf(false) }
    val fsFilePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        state.activeDevice?.id?.let { vm.sendFiles(it, uris) }
    }
    val cursorVisibility by remember(vm) {
        vm.cursorVisual.map { it.cursorVisible to it.cursorHiddenSeq }.distinctUntilChanged()
    }.collectAsState(initial = vm.cursorVisual.value.let { it.cursorVisible to it.cursorHiddenSeq })
    val cursorVisible = cursorVisibility.first
    val cursorHiddenSeq = cursorVisibility.second
    val imeInsets = WindowInsets.ime
    val imeTargetInsets = WindowInsets.imeAnimationTarget
    // Floating keyboards take no bottom inset, so their visibility has to come from the
    // insets' visible state rather than their height. Track whether the current IME session
    // ever had a docked bottom inset so the 1-frame tail of a docked hide animation (where
    // imeBottom reaches 0 before isImeVisible flips false) does not bounce imeTargetVisible.
    val imeShown = WindowInsets.isImeVisible
    val imeHasBottom by remember(imeInsets, density) {
        derivedStateOf { imeInsets.getBottom(density) > 0 }
    }
    var hadDockedImeHeight by remember { mutableStateOf(false) }
    if (imeHasBottom) {
        hadDockedImeHeight = true
    } else if (!imeShown) {
        hadDockedImeHeight = false
    }
    val imeTargetVisible by remember(imeInsets, imeTargetInsets, density, imeShown) {
        derivedStateOf {
            imeTargetInsets.getBottom(density) > 0 ||
                (imeShown && !imeHasBottom && !hadDockedImeHeight)
        }
    }

    val hasHardwareKeyboard = config.keyboard == Configuration.KEYBOARD_QWERTY &&
        config.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO

    var lastCapsuleTouchMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var capsuleDimmed by remember { mutableStateOf(false) }
    var surfaceEpoch by remember { mutableIntStateOf(0) }
    var liveSurface by remember { mutableStateOf<LiveInputSurface?>(null) }
    val overlay = remember { mutableStateOf(KbmOverlaySnapshot()) }
    var snapJob by remember { mutableStateOf<Job?>(null) }
    var snapFinalize by remember { mutableStateOf<(() -> Unit)?>(null) }
    fun stopMotion() {
        liveSurface?.brake()
        val snapping = snapJob?.isActive == true
        snapJob?.cancel()
        snapJob = null
        if (snapping) snapFinalize?.invoke()
        snapFinalize = null
    }
    var inputBarOpen by remember { mutableStateOf(initialInputBarOpen) }
    var morphImeMode by remember { mutableStateOf(MorphImeMode.None) }
    var pcKeyboardOpen by remember { mutableStateOf(false) }
    var directImeView by remember { mutableStateOf<RemoteDirectImeView?>(null) }
    var draftEditText by remember { mutableStateOf<MorphDraftEditText?>(null) }
    var directImeShowToken by remember { mutableIntStateOf(0) }
    val handoff = remember(state.sessionToken) { ImeTapHandoff() }
    var autoOwner by remember(state.sessionToken) { mutableStateOf<ImeTargetEvent?>(null) }
    fun invalidateIme() {
        handoff.invalidate()
        RcNative.dispatch("auto_ime_invalidate") { put("token", state.sessionToken) }
    }
    fun manualIme() {
        handoff.invalidate()
        autoOwner = null
        RcNative.dispatch("auto_ime_dismiss") { put("token", state.sessionToken) }
    }
    fun discardBeforeRemoteClick() {
        if (morphImeMode == MorphImeMode.Direct) {
            directImeView?.discardComposing(restartIme = true)
        }
    }
    var morphPosResetTick by remember { mutableIntStateOf(0) }
    var imeEverShownForBar by remember { mutableStateOf(false) }
    var kbDraftText by remember { mutableStateOf("") }
    val morphCtx = LocalContext.current
    val hostComposeView = LocalView.current
    val tapTextAutoImeEnabled = state.feedbackPrefs.tapTextAutoIme
    DisposableEffect(handoff, tapTextAutoImeEnabled) {
        onRegisterImeInvalidation(if (tapTextAutoImeEnabled) ::invalidateIme else null)
        onDispose { onRegisterImeInvalidation(null) }
    }
    var barOpenedManually by remember { mutableStateOf(initialInputBarOpen) }

    fun hideAllIme() {
        directImeView?.discardComposing(restartIme = false)
        directImeView?.hideKeyboard()
        draftEditText?.hideKeyboard()
    }

    fun closeAutoIme(previous: ImeTargetEvent?) {
        if (previous == null) return
        morphImeMode = MorphImeMode.None
        if (previous.openedBar) inputBarOpen = false
        hideAllIme()
    }

    fun resetAutoIme(clearDismissed: Boolean = true) {
        val previous = autoOwner
        handoff.invalidate()
        autoOwner = null
        RcNative.dispatch("auto_ime_setup") {
            put("token", state.sessionToken); put("enabled", tapTextAutoImeEnabled)
            put("bar_open", inputBarOpen); put("clear_dismissed", clearDismissed)
        }
        closeAutoIme(previous)
    }

    val sendNativeFrame by rememberUpdatedState(onTouchFrame)
    val currentFeedbackPrefs by rememberUpdatedState(state.feedbackPrefs)
    val viewConfiguration = LocalViewConfiguration.current
    val nativeTapTracker = remember(viewConfiguration.touchSlop) {
        NativeTapTracker(touchSlopPx = viewConfiguration.touchSlop)
    }
    val nativeInput = remember(hostComposeView) {
        NativeTouchInput(
            schedule = { hostComposeView.postOnAnimation(it) },
            send = { frame ->
                if ((1 until frame.size step 4).any { frame[it] == 1 }) discardBeforeRemoteClick()
                sendNativeFrame(frame)
            },
            scheduleDelayed = { r, ms -> hostComposeView.postDelayed(r, ms) },
            cancelDelayed = { r -> hostComposeView.removeCallbacks(r) },
            onHoldHaptic = { playTouchHaptic(morphCtx, currentFeedbackPrefs.nativeTouchHaptic) },
        )
    }
    // A Mac host has its own shortcut catalogue, order and custom keys; a Windows host keeps MorphKeyStore's.
    val morphKeys = morphKeySet(state.hostMac)
    var customMorphKeys by remember(morphKeys) { mutableStateOf(morphKeys.loadCustomKeys(morphCtx)) }
    var morphOrder by remember(morphKeys) { mutableStateOf(morphKeys.loadOrder(morphCtx, customMorphKeys)) }
    var morphWidthPct by remember { mutableIntStateOf(MorphKeyStore.loadWidthPct(morphCtx)) }
    var morphWidthPctInitialized by remember { mutableStateOf(false) }
    LaunchedEffect(morphWidthPct) {
        if (!morphWidthPctInitialized) {
            morphWidthPctInitialized = true
            return@LaunchedEffect
        }
        delay(250L)
        MorphKeyStore.saveWidthPct(morphCtx, morphWidthPct)
    }
    var onboardingResetTick by remember { mutableIntStateOf(0) }
    var touchTutorialVisible by remember { mutableStateOf(false) }
    var kbTutorialVisible by remember { mutableStateOf(false) }
    var gamepadTutorialVisible by remember { mutableStateOf(false) }
    val isPortrait = config.orientation == Configuration.ORIENTATION_PORTRAIT
    val kbmProfiles = remember(kbm.profiles) {
        kbm.profiles.ifEmpty { VirtualKbmTemplates.builtinProfiles() }
    }
    val activeKbmProfile = remember(kbmProfiles, state.virtualKbmActiveProfileId) {
        kbmProfiles.find { it.id == state.virtualKbmActiveProfileId } ?: kbmProfiles.first()
    }
    var kbmOpacityPreview by remember(activeKbmProfile.id, menuExpanded) { mutableStateOf<Float?>(null) }
    val previewKbmProfile = remember(activeKbmProfile, kbmOpacityPreview) {
        val opacity = kbmOpacityPreview
        if (opacity != null) activeKbmProfile.copy(opacity = opacity) else activeKbmProfile
    }
    var kbmEditing by key(state.sessionToken, state.activeDevice?.id, activeKbmProfile.id) {
        rememberSaveable { mutableStateOf(false) }
    }
    var kbmTesting by remember { mutableStateOf(false) }
    var pendingKbmEnableAction by remember { mutableStateOf<(() -> Unit)?>(null) }
    fun requestEnableVirtualKbm(action: () -> Unit) {
        if (state.virtualKbmRiskNoticeAcknowledged) {
            action()
        } else {
            pendingKbmEnableAction = action
        }
    }
    val capsuleAtTopCenterState = remember { mutableStateOf(true) }
    val kbmOpen by rememberUpdatedState(state.virtualKbmOpen && state.layer == AppLayer.Fullscreen)
    val kbmHapticsPlayer = remember(morphCtx) { VirtualKbmHapticsPlayer(morphCtx) }
    LaunchedEffect(kbmOpen) {
        if (!kbmOpen) { kbmEditing = false; kbmTesting = false }
    }
    val connectedToken = state.sessionToken.takeIf { state.sessionPhase == SessionPhase.Connected && it != 0L }
    val gyroController = remember(morphCtx, connectedToken) {
        VirtualKbmGyroController(morphCtx, connectedToken) { liveSurface?.canFeed == true }
    }
    var displayRotation by remember(hostComposeView) {
        mutableIntStateOf(hostComposeView.display?.rotation ?: Surface.ROTATION_0)
    }
    LaunchedEffect(config.orientation, hostComposeView) {
        displayRotation = hostComposeView.display?.rotation ?: Surface.ROTATION_0
    }
    DisposableEffect(morphCtx, hostComposeView) {
        val dm = morphCtx.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        val refreshRotation = {
            displayRotation = hostComposeView.display?.rotation ?: Surface.ROTATION_0
        }
        refreshRotation()
        val listener = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(displayId: Int) = Unit
            override fun onDisplayRemoved(displayId: Int) = Unit
            override fun onDisplayChanged(displayId: Int) {
                val currentDisplayId = hostComposeView.display?.displayId
                if (currentDisplayId == null || displayId == currentDisplayId) {
                    refreshRotation()
                }
            }
        }
        dm?.registerDisplayListener(listener, null)
        onDispose {
            dm?.unregisterDisplayListener(listener)
        }
    }
    val lifecycleOwner = LocalLifecycleOwner.current
    var resumed by remember(lifecycleOwner) { mutableStateOf(lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) }
    DisposableEffect(gyroController, lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_RESUME -> { resumed = true; surfaceEpoch++; gyroController.start() }
                Lifecycle.Event.ON_PAUSE -> {
                    resetAutoIme()
                    resumed = false
                    liveSurface?.close()
                    gyroController.stop()
                }
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        if (lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) {
            gyroController.start()
        }
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            gyroController.stop()
        }
    }
    val hasTransferScrim = transferScrimVisible(vm)
    var gamepadEditing by remember { mutableStateOf(false) }
    var unlockDialogOpen by remember(state.remoteLocked, state.activeDevice?.id) { mutableStateOf(false) }
    val lockOverlayVisible = state.remoteLocked && state.remoteCanUnlock &&
        ((state.hintCode == HINT_LOCKED && !state.hasFirstFrame) || unlockDialogOpen)
    val inputUi = state.interactiveVideo && !menuExpanded && !kbmEditing && !gamepadEditing &&
        !lockOverlayVisible && !hasTransferScrim && !fsSendTextOpen && !vm.viewerInPip.value &&
        pendingKbmEnableAction == null && !touchTutorialVisible && !kbTutorialVisible && !gamepadTutorialVisible
    val currentInputUi by rememberUpdatedState(inputUi)
    val gyroAllowed = kbmOpen && inputUi && state.sessionPhase == SessionPhase.Connected &&
        LocalWindowInfo.current.isWindowFocused && activeKbmProfile.gyroMode != KbmGyroMode.OFF
    val gyroMode = activeKbmProfile.gyroMode
    val sensitivity = activeKbmProfile.gyroSensitivity
    val gyroActive = liveSurface != null && gyroAllowed && !overlay.value.effectiveCursorUnlocked &&
        (gyroMode == KbmGyroMode.ALWAYS || overlay.value.isAimingOrFiring)
    LaunchedEffect(gyroController, gyroActive, sensitivity, displayRotation) {
        gyroController.updateConfig(gyroActive, sensitivity, displayRotation)
    }
    var externalMouseActive by remember { mutableStateOf(false) }
    var gameMouseHost by remember { mutableStateOf<GlVideoSurfaceView?>(null) }
    val gameMouseHostAttached = gameMouseHost != null
    var pendingManualMouseCapture by remember(gameMouse, state.activeDevice?.id, state.currentMonitorIndex) {
        mutableStateOf(false)
    }
    var gameMouseArmedOnMenuOpen by remember(gameMouse, state.activeDevice?.id, state.currentMonitorIndex) {
        mutableStateOf(false)
    }
    LaunchedEffect(menuExpanded) {
        if (menuExpanded) {
            gameMouseArmedOnMenuOpen = gameMouse?.armed == true
        }
    }
    val menuTransitionState = remember { MutableTransitionState(menuExpanded) }
    menuTransitionState.targetState = menuExpanded
    // If enter is reversed before it settles, both states may already be false during exit.
    val menuHiddenIdle = !menuExpanded && !menuTransitionState.currentState &&
        !menuTransitionState.targetState && menuTransitionState.isIdle
    val gameMouseAvailable = gameMouse != null && state.layer == AppLayer.Fullscreen &&
        state.sessionPhase == SessionPhase.Connected && LocalWindowInfo.current.isWindowFocused &&
        state.hasFirstFrame && !inputBarOpen && !imeShown && !state.createDisplayOpen &&
        !state.virtualGamepadOpen && !state.virtualKbmOpen && !kbmEditing &&
        !touchTutorialVisible && !kbTutorialVisible && !gamepadTutorialVisible && !hasTransferScrim
    val gameMouseActive = gameMouse?.armed == true ||
        pendingManualMouseCapture ||
        (menuExpanded && gameMouseArmedOnMenuOpen) ||
        (state.remoteRelativeMouse && gameMouse?.absoluteFallback != true)
    LaunchedEffect(
        gameMouse, gameMouseAvailable, menuExpanded, menuHiddenIdle, gameMouseHostAttached,
        state.remoteRelativeMouse, externalMouseActive, gameMouse?.armed, cursorVisible,
    ) {
        if (!gameMouseAvailable) {
            pendingManualMouseCapture = false
            gameMouseArmedOnMenuOpen = false
            gameMouse?.releaseTransient()
        } else if (menuExpanded) {
            gameMouse?.releaseTransient()
        } else if (menuHiddenIdle && gameMouseHostAttached) {
            if (pendingManualMouseCapture || gameMouseArmedOnMenuOpen) {
                pendingManualMouseCapture = false
                gameMouseArmedOnMenuOpen = false
                gameMouse?.start {
                    onShowToast(
                        if (!zh) "Mouse capture unavailable in this window; switch to fullscreen and retry"
                        else "当前窗口未获鼠标捕获，请切回全屏重试"
                    )
                }
            } else {
                val hasMouse = externalMouseActive || com.rc.android.input.hasPhysicalExternalMouse()
                gameMouse?.syncRemote(state.remoteRelativeMouse, hasMouse, available = true, cursorVisible = cursorVisible)
            }
        }
    }
    var gameMouseNoticeShown by remember(state.activeDevice?.id) { mutableStateOf(false) }
    LaunchedEffect(gameMouse?.granted) {
        if (gameMouse?.granted == true && !gameMouseNoticeShown) {
            gameMouseNoticeShown = true
            onShowToast(
                if (!zh) "Game mouse active · Hold Esc 1s to release"
                else "游戏视角已开启 · 长按 Esc 1 秒释放鼠标",
            )
        }
    }
    LaunchedEffect(state.sessionPhase) {
        if (state.sessionPhase != SessionPhase.Connected) {
            externalMouseActive = false
            gameMouseNoticeShown = false
            gameMouse?.resetSession()
        }
    }
    DisposableEffect(gameMouse, state.activeDevice?.id) { onDispose { gameMouse?.resetSession() } }
    DisposableEffect(gameMouse, state.activeDevice?.id, state.currentMonitorIndex) {
        onDispose {
            externalMouseActive = false
            gameMouse?.releaseTransient()
        }
    }
    BackHandler(enabled = pendingManualMouseCapture || gameMouse?.armed == true) {
        pendingManualMouseCapture = false
        gameMouse?.releaseByUser()
    }

    var everConnected by remember { mutableStateOf(false) }
    var wasReconnect by remember { mutableStateOf(false) }
    LaunchedEffect(state.sessionPhase) {
        if (state.sessionPhase == SessionPhase.Connected) {
            everConnected = true
        } else if (everConnected) {
            wasReconnect = true
        }
    }
    LaunchedEffect(
        state.sessionPhase,
        state.hasFirstFrame,
        wasReconnect,
        menuExpanded,
        inputBarOpen,
        state.virtualGamepadOpen,
        state.virtualKbmOpen,
        state.createDisplayOpen,
        onboardingResetTick,
    ) {
        if (state.sessionPhase == SessionPhase.Connected &&
            state.hasFirstFrame &&
            !wasReconnect &&
            !menuExpanded &&
            !inputBarOpen &&
            !state.virtualGamepadOpen &&
            !state.virtualKbmOpen &&
            !state.createDisplayOpen &&
            !touchTutorialVisible &&
            OnboardingStore.shouldShow(OnboardingModule.FullscreenTouch)
        ) {
            delay(420L)
            if (OnboardingStore.shouldShow(OnboardingModule.FullscreenTouch)) {
                touchTutorialVisible = true
            }
        }
    }
    fun closeInputBar() {
        manualIme()
        onMenuExpandedChange(false)
        inputBarOpen = false
        morphImeMode = MorphImeMode.None
        pcKeyboardOpen = false
        hideAllIme()
    }

    fun openInputBar(withDirectIme: Boolean) {
        manualIme()
        onMenuExpandedChange(false)
        if (state.virtualGamepadOpen) onToggleVirtualGamepad(false)
        if (state.virtualKbmOpen) {
            kbm.onToggle(false)
        }
        barOpenedManually = true
        inputBarOpen = true
        pcKeyboardOpen = false
        if (withDirectIme) {
            morphImeMode = MorphImeMode.Direct
            imeEverShownForBar = false
            directImeShowToken++
        } else {
            morphImeMode = MorphImeMode.None
        }
    }

    /** Tapping ⌨ opens Level-2 bar + Direct system IME in one step, or closes both back to Level-1. */
    fun toggleKeyboard() {
        if (inputBarOpen) closeInputBar() else openInputBar(withDirectIme = true)
    }

    fun handleThreeFingerKeyboard() =
        toggleThreeFingerKeyboard(inputBarOpen, state.feedbackPrefs.threeFingerAutoIme, ::closeInputBar, ::openInputBar)

    // Where the user last tapped in direct-touch mode (stream coords), so the picture can be
    // pushed up to keep that spot above the keyboard.
    var lastTapNormX by remember { mutableFloatStateOf(0.5f) }
    var lastTapNormY by remember { mutableFloatStateOf(0.5f) }

    var keyboard by remember(vm) { mutableStateOf<KeyboardBinding?>(null) }
    val inputToken = connectedToken.takeIf { inputUi }
    DisposableEffect(hostComposeView, lifecycleOwner, inputToken, state.sessionPhase, state.hostMac, state.keyboardEpoch, state.nativeInputForeground) {
        var resumed = lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)
        fun bind() {
            val t = inputToken ?: return
            if (keyboard != null) return
            val next = KeyboardBinding(t, {
                resumed && hostComposeView.hasWindowFocus() && vm.keyboardAllowed(t) && vm.interactiveVideo() &&
                    vm.ui.value.keyboardEpoch == state.keyboardEpoch
            }, RcNative::dispatchJson, { token, scan, down -> RcNative.nativeFeedKey(token, scan, down) },
                { token, value -> RcNative.nativeFeedText(token, value) })
            if (next.setup(state.hostMac)) {
                keyboard = next
                vm.bindInput(next)
            }
        }
        fun unbind(focusLost: Boolean = false) {
            val old = keyboard ?: return
            when {
                focusLost -> old.forgetReleased()
                !currentInputUi && vm.keyboardAllowed(old.token) -> vm.releaseAllInput()
                else -> old.releaseAll()
            }
            old.retire()
            keyboard = null
            vm.bindInput(null)
        }
        val listener = ViewTreeObserver.OnWindowFocusChangeListener { focused ->
            if (focused) { surfaceEpoch++; bind() } else {
                unbind(focusLost = true)
                externalMouseActive = false
                invalidateIme()
                liveSurface?.close()
                nativeTapTracker.cancel()
                nativeInput.cancel()
            }
        }
        val lifecycleObserver = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_RESUME -> { resumed = true; bind() }
                Lifecycle.Event.ON_PAUSE -> { unbind(!hostComposeView.hasWindowFocus()); resumed = false }
                else -> Unit
            }
        }
        val observer = hostComposeView.viewTreeObserver
        observer.addOnWindowFocusChangeListener(listener)
        lifecycleOwner.lifecycle.addObserver(lifecycleObserver)
        bind()
        onDispose {
            val current = if (observer.isAlive) observer else hostComposeView.viewTreeObserver
            current.removeOnWindowFocusChangeListener(listener)
            lifecycleOwner.lifecycle.removeObserver(lifecycleObserver)
            unbind(!hostComposeView.hasWindowFocus())
        }
    }

    fun pressModifier(scan: Int): KeyPress? { stopMotion(); return keyboard?.press(scan) }
    fun releaseModifier(scan: Int, canceled: Boolean, press: KeyPress): Boolean {
        stopMotion()
        return keyboard?.release(scan, canceled, press) == true
    }
    fun releaseArmedModifiers() { keyboard?.releaseArmed() }
    LaunchedEffect(pcKeyboardOpen) { if (!pcKeyboardOpen) keyboard?.collapse() }

    val directBinding = keyboard.takeIf {
        inputBarOpen && morphImeMode == MorphImeMode.Direct && !menuExpanded && LocalWindowInfo.current.isWindowFocused
    }
    var directRoute by remember { mutableStateOf<Pair<KeyboardBinding, Long>?>(null) }
    DisposableEffect(directBinding) {
        directRoute = directBinding?.takeIf { it.available }?.let { b ->
            b.editor("open_direct")?.let { b to it }
        }
        onDispose {
            directImeView?.discardComposing(restartIme = false)
            directBinding?.editor("hide")
            directRoute = null
        }
    }

    fun sendCommitted(binding: KeyboardBinding, gen: Long, kind: Int, text: String) =
        binding.commit(gen) { RcNative.imeEdit(binding.token, gen, kind, text) }

    var videoContainerSize by remember { mutableStateOf(IntSize.Zero) }
    val viewport = remember { ViewportTransformState() }
    var zoomScale by viewport.zoom
    var panX by viewport.panX
    var panY by viewport.panY

    var cursorNormX by remember { mutableFloatStateOf(0.5f) }
    var cursorNormY by remember { mutableFloatStateOf(0.5f) }

    val scope = rememberCoroutineScope()

    val tapPos = remember { mutableStateOf<Offset?>(null) }
    var tapIsRight by remember { mutableStateOf(false) }
    val rippleProgress = remember { Animatable(1f) }

    fun triggerRipple(pos: Offset, isRight: Boolean = false) {
        tapPos.value = pos
        tapIsRight = isRight
        scope.launch {
            rippleProgress.snapTo(0f)
            rippleProgress.animateTo(1f, tween(210, easing = FastOutSlowInEasing))
        }
    }

    val longPressAnchor = remember { mutableStateOf<Offset?>(null) }
    val longPressProgress = remember { Animatable(0f) }
    var ringDeadline by remember { mutableLongStateOf(0L) }
    LaunchedEffect(ringDeadline) {
        longPressProgress.snapTo(0f)
        if (ringDeadline != 0L) {
            val isDirect = state.touchMode == TouchMode.Direct
            val length = if (isDirect) 300L else MobileUiTokens.Gesture.touchpadLongPressMs
            val ringLead = if (isDirect) 100L else 250L
            delay((ringDeadline - length + ringLead - android.os.SystemClock.uptimeMillis()).coerceAtLeast(0L))
            longPressProgress.animateTo(1f, tween((ringDeadline - android.os.SystemClock.uptimeMillis()).coerceAtLeast(0L).toInt(),
                easing = LinearEasing))
        }
    }

    val directHoldArmedPos = remember { mutableStateOf<Offset?>(null) }
    val directDragPos = remember { mutableStateOf<Offset?>(null) }
    fun onPinchEnded() {
        if (zoomScale <= 1f || zoomScale > 1.04f) return
        val start = AutoFocusViewport(zoomScale, panX, panY)
        snapJob?.cancel()
        snapFinalize = {
            zoomScale = 1f
            panX = 0f
            panY = 0f
        }
        snapJob = scope.launch {
            val startNanos = withFrameNanos { it }
            do {
                val t = withFrameNanos { ((it - startNanos) / 160_000_000f).coerceAtMost(1f) }
                val remaining = (1f - t) * (1f - t) * (1f + 2f * t)
                zoomScale = 1f + (start.zoomScale - 1f) * remaining
                panX = start.panX * remaining
                panY = start.panY * remaining
            } while (t < 1f)
            snapFinalize = null
        }
    }

    // The "hold reached" buzz: a heavy click the hand clearly feels, unlike the light
    // long-press haptic some phones barely play.
    val context = LocalContext.current
    val isGamepadCompact = config.screenWidthDp < 560
    var gamepadLayout by remember(isGamepadCompact) {
        mutableStateOf(VirtualGamepadLayoutStore.load(context, isGamepadCompact))
    }
    fun updateGamepadLayout(next: VirtualGamepadLayoutConfig) {
        gamepadLayout = next
        VirtualGamepadLayoutStore.save(context, isGamepadCompact, next)
    }

    val menuPage = ControlCenterPage.entries.firstOrNull { it.wire == state.controlPage } ?: ControlCenterPage.Root
    fun openControlCenter(page: ControlCenterPage = ControlCenterPage.Root) = vm.openPage(state.sessionToken, page.wire)
    LaunchedEffect(menuExpanded) {
        if (menuExpanded) {
            gamepadEditing = false
            kbmEditing = false
            kbmTesting = false
        }
    }
    LaunchedEffect(state.virtualGamepadOpen) {
        if (!state.virtualGamepadOpen) {
            gamepadEditing = false
        }
    }
    // No gamepad driver on a Mac host: never leave the virtual gamepad up there.
    LaunchedEffect(state.hostMac, state.virtualGamepadOpen) {
        if (state.hostMac && state.virtualGamepadOpen) onToggleVirtualGamepad(false)
    }
    BackHandler(enabled = menuExpanded) { vm.backPage(state.sessionToken) }
    BackHandler(enabled = gamepadEditing && !menuExpanded) {
        gamepadEditing = false
    }
    BackHandler(enabled = state.virtualGamepadOpen && gamepadLayout.pureGamepadMode && !gamepadEditing && !menuExpanded) {
        updateGamepadLayout(gamepadLayout.copy(pureGamepadMode = false))
    }


    // Set once the user touches the screen: from then on window updates from the PC no longer
    // re-frame the view or move the cursor back to the window's centre. Reset per window/monitor.
    // (A plain state, not keyed, so gesture handlers that outlive a window switch still see it.)
    val nativeMode = state.nativeMultiTouch && state.hostSupportsMultiTouch && state.touchMode == TouchMode.Direct &&
        state.sessionPhase == SessionPhase.Connected
    // Removing a surface, opening the controls or changing display must end the gesture on its old target.
    val nativeInteractive = nativeMode && inputToken != null && !state.virtualKbmOpen && resumed
    val probeContext = state.feedbackPrefs.tapTextAutoIme &&
        state.layer == AppLayer.Fullscreen && state.sessionPhase == SessionPhase.Connected &&
        state.hasFirstFrame && !hasHardwareKeyboard && !externalMouseActive &&
        !state.remoteRelativeMouse && gameMouse?.armed != true && !state.virtualGamepadOpen &&
        !state.virtualKbmOpen && !menuExpanded && !state.createDisplayOpen && pendingKbmEnableAction == null &&
        !touchTutorialVisible && !kbTutorialVisible && !gamepadTutorialVisible && !hasTransferScrim &&
        state.hintCode != HINT_NO_DISPLAY && state.hintCode != HINT_RDP && state.hintCode != HINT_MAC_PERMISSION
    val canProbe by rememberUpdatedState {
        probeContext && hostComposeView.hasWindowFocus() &&
            lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) &&
            keyboard?.let { it.available && !it.anyActive } == true && !pcKeyboardOpen &&
            (morphImeMode == MorphImeMode.None || autoOwner != null)
    }
    DisposableEffect(
        state.activeDevice?.id,
        state.currentMonitorIndex,
        state.monitors.getOrNull(state.currentMonitorIndex)?.id,
        state.activeWindow?.hwnd,
        state.touchMode,
        nativeMode,
        state.sessionPhase,
        state.layer,
        state.virtualGamepadOpen,
        state.virtualKbmOpen,
        state.remoteRelativeMouse,
        hasHardwareKeyboard,
    ) {
        onDispose { resetAutoIme() }
    }
    LaunchedEffect(state.feedbackPrefs.tapTextAutoIme) {
        if (!state.feedbackPrefs.tapTextAutoIme) resetAutoIme(clearDismissed = true)
    }
    LaunchedEffect(probeContext) {
        // A transient menu or tutorial is not evidence that the user left a dismissed field.
        if (!probeContext) resetAutoIme(clearDismissed = false)
    }
    val currentImeTargetVisible by rememberUpdatedState(imeTargetVisible)
    LaunchedEffect(state.sessionToken, state.sessionPhase, tapTextAutoImeEnabled, inputBarOpen) {
        RcNative.dispatch("auto_ime_setup") {
            put("token", state.sessionToken); put("enabled", tapTextAutoImeEnabled); put("bar_open", inputBarOpen)
        }
    }
    LaunchedEffect(imeTargets, handoff) {
        imeTargets?.collect { event ->
            if (event.token != state.sessionToken) return@collect
            if (event.seq == 0L) {
                resetAutoIme()
            } else if (handoff.take(event.seq) && canProbe()) {
                val previous = autoOwner
                val owner = event.takeIf { it.open }
                autoOwner = owner
                if (owner != null && previous == null) {
                    if (owner.openedBar) barOpenedManually = false
                    inputBarOpen = true
                    pcKeyboardOpen = false
                    morphImeMode = MorphImeMode.Direct
                    imeEverShownForBar = false
                    directImeShowToken++
                } else if (owner != null) {
                    if (!shouldSkipRedundantDirectImeShow(
                            imeVisible = currentImeTargetVisible,
                            hasLiveConnection = directImeView?.hasLiveConnection == true,
                        )
                    ) {
                        directImeShowToken++
                    }
                } else {
                    closeAutoIme(previous)
                }
            }
        }
    }

    val touchStreamAspect = if (state.streamMeta.width > 0 && state.streamMeta.height > 0) {
        state.streamMeta.width.toDouble() / state.streamMeta.height
    } else null
    DisposableEffect(nativeInput, nativeTapTracker, nativeInteractive, state.currentMonitorIndex, touchStreamAspect, videoContainerSize) {
        onDispose {
            nativeTapTracker.cancel()
            nativeInput.cancel()
        }
    }
    var userAdjustedViewport by remember { mutableStateOf(false) }
    var imeLiftSuppressed by remember { mutableStateOf(false) }
    LaunchedEffect(nativeMode, state.activeWindow?.hwnd, state.currentMonitorIndex) {
        userAdjustedViewport = nativeMode
        if (nativeMode) { zoomScale = 1f; panX = 0f; panY = 0f; imeLiftSuppressed = false }
    }

    fun applyInitialWindowFocus(size: IntSize) {
        if (nativeMode || size.width <= 0 || size.height <= 0) return
        if (userAdjustedViewport) {
            val (x, y) = clampPanOffset(
                panX, panY, zoomScale, size.width.toFloat(), size.height.toFloat(),
                state.streamMeta.width, state.streamMeta.height,
            )
            panX = x
            panY = y
            return
        }
        val win = state.activeWindow
        if (win == null || !win.hasBounds || win.monitor != state.currentMonitorIndex) {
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
        if (state.layer != AppLayer.Fullscreen) return@LaunchedEffect
        applyInitialWindowFocus(videoContainerSize)
    }

    LaunchedEffect(state.activeWindow?.hwnd) {
        if (state.layer != AppLayer.Fullscreen) return@LaunchedEffect
        val win = state.activeWindow
        if (win != null && win.hasBounds) {
            cursorNormX = (win.rx + win.rw * 0.5f).coerceIn(0f, 1f)
            cursorNormY = (win.ry + win.rh * 0.5f).coerceIn(0f, 1f)
        } else {
            cursorNormX = 0.5f
            cursorNormY = 0.5f
        }
    }

    // Dual isolated IME modes (Direct vs Draft) + independent PC Full Keyboard.
    LaunchedEffect(inputBarOpen, morphImeMode, pcKeyboardOpen) {
        if (inputBarOpen && morphImeMode != MorphImeMode.None && !pcKeyboardOpen) {
            imeEverShownForBar = false
        }
        if (!inputBarOpen) {
            val hadIme = morphImeMode != MorphImeMode.None ||
                directImeView?.hasFocus() == true ||
                draftEditText?.hasFocus() == true
            pcKeyboardOpen = false
            morphImeMode = MorphImeMode.None
            if (hadIme) {
                hideAllIme()
            }
            keyboard?.releaseAll()
        }
    }

    // Synchronized 1-step dismiss: when the user hides the Android System IME (Back key or IME hide button)
    // while in Direct or Draft mode, collapse both the IME and Level-2/3 capsule immediately on frame 0.
    LaunchedEffect(imeTargetVisible, inputBarOpen, morphImeMode, hasHardwareKeyboard) {
        if (!inputBarOpen || morphImeMode == MorphImeMode.None || hasHardwareKeyboard) return@LaunchedEffect
        if (imeTargetVisible) {
            imeEverShownForBar = true
        } else if (imeEverShownForBar) {
            if (inputBarOpen && morphImeMode != MorphImeMode.None && !currentImeTargetVisible) {
                closeInputBar()
            }
        }
    }

    // Back dismisses the input bar and system IME / PC keyboard in one step back to Level-1 capsule.
    BackHandler(enabled = inputBarOpen && !menuExpanded) {
        closeInputBar()
    }

    LaunchedEffect(lastCapsuleTouchMs, menuExpanded, inputBarOpen) {
        if (menuExpanded || inputBarOpen) {
            capsuleDimmed = false
        } else {
            // Wake only for a fresh capsule tap; touching the remote screen immediately dims/tucks it away.
            if (System.currentTimeMillis() - lastCapsuleTouchMs < 400L) capsuleDimmed = false
            delay(3_500L)
            capsuleDimmed = true
        }
    }

    val capsuleAlphaState = animateFloatAsState(
        targetValue = if (capsuleDimmed && !menuExpanded && !inputBarOpen) 0.78f else 1f,
        animationSpec = tween(220),
        label = "capsuleAlpha",
    )
    var pcKbHeightPx by remember { mutableIntStateOf(0) }
    var videoCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var barInVideo by remember { mutableStateOf<Rect?>(null) }

    // Unified viewport lift for both System IME (Direct mode) and built-in PC Full Keyboard:
    // - Draft box typing does not violently jump the remote desktop.
    // - Only lifts when the focused cursor is actually covered by the bottom keyboard.
    // - Move only as far as needed, accounting for the top MorphKeyBar.
    val liftMarginPx = with(density) { 20.dp.toPx() }
    var lastDirectLiftAnchor by remember { mutableStateOf<Offset?>(null) }
    LaunchedEffect(morphImeMode, imeHasBottom, pcKeyboardOpen) {
        imeLiftSuppressed = false
        if (morphImeMode == MorphImeMode.Direct) {
            snapshotFlow {
                autoOwner?.let { Offset(it.x, it.y) } ?: Offset(
                    if (state.touchMode == TouchMode.Direct) lastTapNormX else cursorNormX,
                    if (state.touchMode == TouchMode.Direct) lastTapNormY else cursorNormY,
                )
            }.collect { lastDirectLiftAnchor = it }
        } else if (!imeHasBottom) {
            lastDirectLiftAnchor = null
        }
    }
    val rawImeLiftY = remember(
        imeInsets, density,
        liftMarginPx,
        state.touchMode,
        state.streamMeta.width,
        state.streamMeta.height,
    ) {
        derivedStateOf {
            if (imeLiftSuppressed) return@derivedStateOf 0f
            val imeCovered = if (morphImeMode == MorphImeMode.Direct ||
                (morphImeMode == MorphImeMode.None && lastDirectLiftAnchor != null)
            ) imeInsets.getBottom(density) else 0
            val coveredPx = maxOf(
                imeCovered,
                if (pcKeyboardOpen) pcKbHeightPx else 0,
            )
            val bar = barInVideo.takeIf { inputBarOpen }
            if ((coveredPx <= 0 && bar == null) || videoContainerSize.height <= 0) {
                0f
            } else {
                val anchor = lastDirectLiftAnchor
                val focusNormX = anchor?.x ?: if (state.touchMode == TouchMode.Direct) lastTapNormX else cursorNormX
                val focusNormY = anchor?.y ?: if (state.touchMode == TouchMode.Direct) lastTapNormY else cursorNormY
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
                curScreen?.let { RcNative.imeLift(it.x, it.y, ch, coveredPx, liftMarginPx, bar != null,
                    bar?.left ?: 0f, bar?.top ?: 0f, bar?.right ?: 0f, bar?.bottom ?: 0f) } ?: 0f
            }
        }
    }
    // Insets already animate. Sample their current position during placement and input mapping.
    val imeLift by rememberUpdatedState(rawImeLiftY)

    val currentState by rememberUpdatedState(state)
    val currentMenuExpanded by rememberUpdatedState(menuExpanded)
    val touchTrackpad = state.touchMode == TouchMode.Trackpad && !externalMouseActive
    // Absolute moves also come from hardware mice, so only override Hidden on genuine touch trackpad motion.
    var trackpadMoved by remember { mutableStateOf(false) }
    LaunchedEffect(cursorVisible, cursorHiddenSeq, touchTrackpad, gameMouse?.armed) {
        trackpadMoved = false
    }
    var heldMouseButtons by remember { mutableStateOf(0) }
    val currentOnMouseMove by rememberUpdatedState(onMouseMove)
    val currentOnMouseButton by rememberUpdatedState { btn: Int, down: Boolean ->
        if (!down || keyboard?.begin(false) == true) {
            val bit = 1 shl btn.coerceIn(0, 4)
            heldMouseButtons = if (down) heldMouseButtons or bit else heldMouseButtons and bit.inv()
            if (down) discardBeforeRemoteClick()
            onMouseButton(btn, down)
        }
    }
    val sendImeProbe by rememberUpdatedState(onImeProbe)
    val currentOnWheel by rememberUpdatedState { delta: Int, horizontal: Boolean ->
        if (keyboard?.begin(false) == true) onWheel(delta, horizontal)
    }

    // IMPORTANT: Always compute panY + imeLiftY inside a function reading Compose MutableState/State
    // directly rather than capturing a stale local `val` into `pointerInput` closures!
    fun liveEffectivePanY(): Float = panY + imeLift.value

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

    fun liveMapToStream(offset: Offset, clamp: Boolean = true): Pair<Float, Float>? = mapScreenToStream(
        offset = offset,
        cw = videoContainerSize.width.toFloat(),
        ch = videoContainerSize.height.toFloat(),
        sw = currentState.streamMeta.width,
        sh = currentState.streamMeta.height,
        scale = zoomScale,
        px = panX,
        py = liveEffectivePanY(),
        clamp = clamp,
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

    fun recoverTrackpadCursor(beforeWheel: Boolean) {
        val st = currentState
        if (st.touchMode != TouchMode.Trackpad || externalMouseActive || gameMouse?.armed == true || heldMouseButtons != 0) return
        val (x, y) = offscreenCursorCenter(
            hostCursor.value, cursorNormX, cursorNormY, videoContainerSize, st.streamMeta,
            zoomScale, panX, liveEffectivePanY(),
        ) ?: return
        cursorNormX = x
        cursorNormY = y
        // Moves and clicks send their own position. Never send a move while a deferred tap can still be cancelled.
        if (beforeWheel) currentOnMouseMove(x, y)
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
        val vr = computeVideoRect(cw, ch, currentState.streamMeta.width, currentState.streamMeta.height) ?: return null
        val maxX = maxOf(0f, (vr.first * zoomScale - cw) * 0.5f)
        val maxY = maxOf(0f, (vr.second * zoomScale - ch) * 0.5f)
        val nx = (panX + dx).coerceIn(minOf(-maxX, panX), maxOf(maxX, panX))
        val ny = (panY + dy).coerceIn(minOf(-maxY, panY), maxOf(maxY, panY))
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

    val mouseActions = remember(density, hostCursor) {
        ExternalMouseActions(
            liveMapToStream = ::liveMapToStream,
            setCursorNorm = { x, y -> cursorNormX = x; cursorNormY = y },
            setLastTapNorm = { x, y -> lastTapNormX = x; lastTapNormY = y },
            onMouseMove = { x, y -> currentOnMouseMove(x, y) },
            onMouseButton = { b, d -> currentOnMouseButton(b, d) },
            edgeAutoPan = ::edgeAutoPan,
            onCancelScrollFling = ::stopMotion,
            onExternalMouseActiveChange = { externalMouseActive = it },
            onCapsuleDimmed = { capsuleDimmed = true },
            onUserAdjustedViewport = { userAdjustedViewport = true },
            onReleaseModifiers = ::releaseArmedModifiers,
            onWheel = { delta, horizontal -> currentOnWheel(delta, horizontal) },
        )
    }

    val mouseCursor = gameMouseCursor(
        gameMouse?.armed == true,
        state.remoteRelativeMouse,
        gameMouse?.absoluteFallback == true,
        cursorVisible,
        touchTrackpad,
        trackpadMoved,
    )
    val hostToScreen = if (videoContainerSize.width > 0 && videoContainerSize.height > 0) {
        hostDesktopToScreenScale(
            cw = videoContainerSize.width.toFloat(),
            ch = videoContainerSize.height.toFloat(),
            sw = state.streamMeta.width,
            sh = state.streamMeta.height,
            monitor = state.monitors.getOrNull(state.currentMonitorIndex),
            zoom = 1f,
        )
    } else {
        0f
    }

    val mouseUiReady = keyboard != null && inputUi && !inputBarOpen && gameMouse?.armed != true
    val currentMouseUiReady by rememberUpdatedState(mouseUiReady)
    val pointerConfig = ViewConfiguration.get(context)
    val pointerHandler = remember(externalMouseState, pointerConfig) {
        ExternalPointerHandler(externalMouseState, pointerConfig.scaledHorizontalScrollFactor, pointerConfig.scaledVerticalScrollFactor)
    }
    DisposableEffect(onRegisterExternalGenericMotion, pointerHandler, mouseActions, keyboard, gameMouse) {
        onRegisterExternalGenericMotion { ev ->
            val kbReady = keyboard?.available == true
            val captured = gameMouse?.granted == true
            pointerHandler.onGenericMotionEvent(ev, canForwardPointer = kbReady && currentMouseUiReady,
                canForwardWheel = kbReady && currentInputUi, gameMouseGranted = captured,
                videoCoords = videoCoords, actions = mouseActions)
        }
        onDispose { onRegisterExternalGenericMotion(null) }
    }
    DisposableEffect(onRegisterHardwareKeyGate) {
        onRegisterHardwareKeyGate { keyboard?.available == true && morphImeMode != MorphImeMode.Draft }
        onDispose { onRegisterHardwareKeyGate(null) }
    }
    LaunchedEffect(mouseUiReady, pointerHandler) {
        if (!mouseUiReady) {
            pointerHandler.reset()
            if (gameMouse?.armed != true) externalMouseState.releaseAll(currentOnMouseButton)
        }
    }

    DisposableEffect(externalMouseState) {
        onDispose {
            externalMouseState.releaseAll(currentOnMouseButton)
        }
    }

    var kbmBounds by remember(kbmOpen) { mutableStateOf<Rect?>(null) }
    val surfaceUi = inputUi && gameMouse?.armed != true && !(state.virtualGamepadOpen && gamepadLayout.pureGamepadMode)
    val focused = LocalWindowInfo.current.isWindowFocused
    val interactive = surfaceUi && resumed && focused && state.nativeInputForeground &&
        state.layer == AppLayer.Fullscreen && state.sessionPhase == SessionPhase.Connected &&
        inputToken != null && inputToken == state.sessionToken
    val currentUi by rememberUpdatedState(surfaceUi)
    var touchImeGeneration by remember(handoff) { mutableStateOf<Long?>(null) }
    val liveGeometry by rememberUpdatedState<() -> SurfaceViewData?> {
        val sz = videoContainerSize
        val safe = if (kbmOpen) kbmBounds else Rect(0f, 0f, sz.width.toFloat(), sz.height.toFloat())
        val meta = currentState.streamMeta
        val video = computeVideoRect(sz.width.toFloat(), sz.height.toFloat(), meta.width, meta.height)
        if (video == null || safe == null || safe.width <= 0f || safe.height <= 0f) null
        else SurfaceViewData(sz, video, zoomScale, Offset(panX, panY), imeLift.value,
            Offset(cursorNormX, cursorNormY), vm.cursorVisual.value.cursorMetaKind in 1..2, safe, touchImeGeneration != handoff.generation || !canProbe())
    }
    val profile = activeKbmProfile.takeIf { kbmOpen }
    var pinchEnded by remember { mutableStateOf(false) }
    val touchpadPinching = remember { booleanArrayOf(false) }
    val applyFrame by rememberUpdatedState<(FloatArray, JSONObject, KbmOverlaySnapshot, Int) -> Unit> { values, raw, snap, cue ->
        val d = density.density
        val cursor = raw.getJSONObject("cursor")
        val x = cursor.getDouble("x").toFloat()
        val y = cursor.getDouble("y").toFloat()
        if (x != cursorNormX || y != cursorNormY) vm.hideHostCursor()
        if (state.touchMode == TouchMode.Trackpad && (x != cursorNormX || y != cursorNormY)) {
            trackpadMoved = true
            vm.trackpadRevealedCursor()
        }
        cursorNormX = x; cursorNormY = y
        val nextZoom = values[0]
        val nextPanX = values[1] * d
        val nextPanY = values[2] * d
        val viewportMoved = kotlin.math.abs(nextZoom - zoomScale) > 0.0005f ||
            kotlin.math.abs(nextPanX - panX) > 0.25f ||
            kotlin.math.abs(nextPanY - panY) > 0.25f
        val activeLift = if (viewportMoved && nextZoom > 1.02f && !imeLiftSuppressed) imeLift.value else 0f
        if (activeLift != 0f) {
            imeLiftSuppressed = true
            val (_, absorbedY) = liveClampPan(nextPanX, nextPanY + activeLift, nextZoom)
            zoomScale = nextZoom; panX = nextPanX; panY = absorbedY
            liveSurface?.syncView()
        } else {
            if (nextZoom <= 1.02f) imeLiftSuppressed = false
            zoomScale = nextZoom; panX = nextPanX; panY = nextPanY
        }
        overlay.value = snap
        fun point(p: Pair<Float, Float>?) = p?.let { Offset(it.first * d, it.second * d) }
        fun anchor(p: Offset?) = if (p != null && state.touchMode == TouchMode.Trackpad)
            liveStreamToScreen(x, y) else p
        directHoldArmedPos.value = anchor(point(snap.holdDp))
        directDragPos.value = point(snap.directDragDp)
        val pending = raw.optJSONArray("pending_hold")
        longPressAnchor.value = anchor(pending?.getJSONObject(0)?.let {
            Offset(it.getDouble("x").toFloat()*d, it.getDouble("y").toFloat()*d)
        })
        ringDeadline = pending?.getLong(1) ?: 0L
        kbmHapticsPlayer.playCoreCue(cue, currentFeedbackPrefs, state.touchMode, raw.getBoolean("hold_cue"))
        if (pinchEnded) { pinchEnded = false; onPinchEnded() }
    }
    val inputPatch by rememberUpdatedState<(JSONObject) -> Unit> { p ->
        when (p.getString("op")) {
            "retire_preedit" -> discardBeforeRemoteClick()
            "confirmed_tap", "click_feedback" -> {
                val x = p.getDouble("x").toFloat(); val y = p.getDouble("y").toFloat()
                val right = p.getString("op") == "click_feedback"
                if (!right) {
                    lastTapNormX = x; lastTapNormY = y
                    imeLiftSuppressed = false
                    if (!p.isNull("seq") && canProbe()) handoff.send(touchImeGeneration) { p.getLong("seq") }
                }
                liveStreamToScreen(x, y)?.let { triggerRipple(it, right) }
            }
            "pinch_ended" -> pinchEnded = true
            "toggle_keyboard" -> handleThreeFingerKeyboard()
        }
    }
    val geometryReady = videoContainerSize.width > 0 && videoContainerSize.height > 0 &&
        (!kbmOpen || kbmBounds?.let { it.width > 0 && it.height > 0 } == true)
    DisposableEffect(interactive, geometryReady, surfaceEpoch, inputToken, state.keyboardEpoch, state.activeDevice?.id,
        state.currentMonitorIndex, state.monitors.getOrNull(state.currentMonitorIndex)?.id, state.activeWindow?.hwnd,
        state.touchMode, nativeMode, profile, density.density, viewConfiguration.touchSlop) {
        val t = inputToken
        val owner = if (interactive && geometryReady) LiveInputSurface(t, hostComposeView,
            density.density, {
                val now = vm.ui.value
                vm.keyboardAllowed(t) && hostComposeView.hasWindowFocus() && lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) &&
                    currentUi && vm.interactiveVideo() &&
                    now.currentMonitorIndex == state.currentMonitorIndex &&
                    now.monitors.getOrNull(now.currentMonitorIndex)?.id == state.monitors.getOrNull(state.currentMonitorIndex)?.id &&
                    now.activeWindow?.hwnd == state.activeWindow?.hwnd &&
                    now.touchMode == state.touchMode && now.keyboardEpoch == state.keyboardEpoch &&
                    now.virtualKbmOpen == state.virtualKbmOpen && now.virtualKbmActiveProfileId == state.virtualKbmActiveProfileId &&
                    now.activeDevice?.id == state.activeDevice?.id
            }, { liveGeometry() }, { v, r, s, c -> applyFrame(v, r, s, c) }, { inputPatch(it) })
            .takeIf { it.bind(state.touchMode, viewConfiguration.touchSlop, profile) } else null
        vm.liveSurface = owner
        liveSurface = owner
        onDispose {
            vm.liveSurface = null
            liveSurface = null
            owner?.close()
            handoff.invalidate()
            overlay.value = KbmOverlaySnapshot()
            longPressAnchor.value = null; directHoldArmedPos.value = null; directDragPos.value = null
            ringDeadline = 0L; pinchEnded = false
        }
    }
    LaunchedEffect(liveSurface) {
        val owner = liveSurface ?: return@LaunchedEffect
        snapshotFlow { liveGeometry() }.collect { owner.syncView() }
    }
    LaunchedEffect(liveSurface, kbmOpen, state.remoteRelativeMouse) {
        if (kbmOpen) liveSurface?.cursor(JSONObject().put("relative", state.remoteRelativeMouse))
    }

    var videoSurfaceView by remember { mutableStateOf<SurfaceView?>(null) }
    var backdropBitmap by remember { mutableStateOf<ImageBitmap?>(null) }
    val pixelCopyThread = remember {
        HandlerThread("rc-backdrop-copy", Process.THREAD_PRIORITY_BACKGROUND).apply { start() }
    }
    val pixelCopyHandler = remember(pixelCopyThread) { Handler(pixelCopyThread.looper) }
    val heroMainHandler = remember { Handler(Looper.getMainLooper()) }
    DisposableEffect(pixelCopyThread) {
        onDispose {
            backdropBitmap = null
            pixelCopyThread.quitSafely()
        }
    }
    DisposableEffect(onRegisterHeroExitCapture, pixelCopyHandler) {
        onRegisterHeroExitCapture { onResult ->
            val sv = videoSurfaceView
            if (sv == null ||
                sv.holder?.surface?.isValid != true ||
                sv.width <= 0 ||
                sv.height <= 0 ||
                viewport.isZoomed ||
                currentState.activeWindow != null
            ) {
                onResult(null)
                return@onRegisterHeroExitCapture
            }
            val svW = sv.width
            val svH = sv.height
            val sw = currentState.streamMeta.width
            val sh = currentState.streamMeta.height
            val srcRect = if (sw > 0 && sh > 0) {
                val streamAspect = sw.toFloat() / sh.toFloat()
                val viewAspect = svW.toFloat() / svH.toFloat()
                val (vidW, vidH) = if (viewAspect > streamAspect) {
                    (svH * streamAspect) to svH.toFloat()
                } else {
                    svW.toFloat() to (svW / streamAspect)
                }
                val left = ((svW - vidW) * 0.5f).roundToInt().coerceIn(0, (svW - 1).coerceAtLeast(0))
                val top = ((svH - vidH) * 0.5f).roundToInt().coerceIn(0, (svH - 1).coerceAtLeast(0))
                val right = (left + vidW.roundToInt().coerceAtLeast(1)).coerceIn(left + 1, svW)
                val bottom = (top + vidH.roundToInt().coerceAtLeast(1)).coerceIn(top + 1, svH)
                android.graphics.Rect(left, top, right, bottom)
            } else {
                android.graphics.Rect(0, 0, svW, svH)
            }
            val srcW = srcRect.width().coerceAtLeast(1)
            val srcH = srcRect.height().coerceAtLeast(1)
            val maxDim = maxOf(srcW, srcH)
            val scale = if (maxDim > 720) 720f / maxDim else 1f
            val bw = (srcW * scale).roundToInt().coerceAtLeast(1)
            val bh = (srcH * scale).roundToInt().coerceAtLeast(1)
            val bmp = try {
                Bitmap.createBitmap(bw, bh, Bitmap.Config.ARGB_8888)
            } catch (_: Throwable) {
                onResult(null)
                return@onRegisterHeroExitCapture
            }
            val delivered = AtomicBoolean(false)
            val timeout = Runnable {
                if (delivered.compareAndSet(false, true)) {
                    heroMainHandler.post { onResult(null) }
                }
            }
            pixelCopyHandler.postDelayed(timeout, 40L)
            try {
                PixelCopy.request(
                    sv,
                    srcRect,
                    bmp,
                    { result ->
                        pixelCopyHandler.removeCallbacks(timeout)
                        if (delivered.compareAndSet(false, true)) {
                            val out = if (result == PixelCopy.SUCCESS) bmp else null
                            heroMainHandler.post { onResult(out) }
                        }
                    },
                    pixelCopyHandler,
                )
            } catch (_: Throwable) {
                pixelCopyHandler.removeCallbacks(timeout)
                if (delivered.compareAndSet(false, true)) {
                    heroMainHandler.post { onResult(null) }
                }
            }
        }
        onDispose {
            onRegisterHeroExitCapture(null)
        }
    }
    val isStreaming = state.layer == AppLayer.Fullscreen &&
        state.sessionPhase == SessionPhase.Connected &&
        state.hasFirstFrame
    val backdropNeeded = isStreaming && (
        menuTransitionState.currentState ||
            menuTransitionState.targetState ||
            (!kbmEditing && !inputBarOpen)
        )
    LaunchedEffect(videoSurfaceView, menuExpanded, backdropNeeded) {
        val sv = videoSurfaceView
        if (sv == null || !backdropNeeded) return@LaunchedEffect
        val buffers = arrayOfNulls<Bitmap>(2)
        var bufIdx = 0
        while (isActive) {
            val w = sv.width
            val h = sv.height
            val surface = sv.holder?.surface
            if (surface != null && surface.isValid && w > 0 && h > 0) {
                val tw = (w / 5).coerceAtLeast(1)
                val th = (h / 5).coerceAtLeast(1)
                val existing = buffers[bufIdx]
                val target = if (existing != null && !existing.isRecycled && existing.width == tw && existing.height == th) {
                    existing
                } else {
                    Bitmap.createBitmap(tw, th, Bitmap.Config.ARGB_8888).also { buffers[bufIdx] = it }
                }
                val copyResult = suspendCancellableCoroutine<Int> { cont ->
                    // Post PixelCopy.request onto the background HandlerThread: on Android 13,
                    // PixelCopy.request synchronously waits on RenderThread before posting the callback.
                    val posted = pixelCopyHandler.post {
                        if (!cont.isActive) return@post
                        if (!surface.isValid) {
                            cont.resume(PixelCopy.ERROR_SOURCE_INVALID)
                            return@post
                        }
                        try {
                            PixelCopy.request(
                                surface,
                                target,
                                { result -> if (cont.isActive) cont.resume(result) },
                                pixelCopyHandler,
                            )
                        } catch (_: IllegalArgumentException) {
                            if (cont.isActive) cont.resume(PixelCopy.ERROR_SOURCE_INVALID)
                        }
                    }
                    if (!posted && cont.isActive) cont.resume(PixelCopy.ERROR_UNKNOWN)
                }
                if (copyResult == PixelCopy.SUCCESS) {
                    backdropBitmap = target.asImageBitmap()
                    bufIdx = (bufIdx + 1) and 1
                }
            }
            delay(if (menuExpanded) 66L else 350L)
        }
    }

    var rootSizePx by remember { mutableStateOf(IntSize.Zero) }
    Box(Modifier.fillMaxSize().onSizeChanged { rootSizePx = it }) {
        // Fullscreen Edge-to-Edge Canvas (unified across portrait, landscape, and tablet)
        Box(
            modifier = Modifier
                .fillMaxSize()
                .onGloballyPositioned { videoCoords = it }
                .onSizeChanged { newSize ->
                    videoContainerSize = newSize
                    applyInitialWindowFocus(newSize)
                },
        ) {
            FullscreenSection {
            ViewportVideoSurface(
                streamWidth = state.streamMeta.width,
                streamHeight = state.streamMeta.height,
                onSurfaceReady = onSurfaceReady,
                onSurfaceDestroyed = onSurfaceDestroyed,
                onVideoViewChanged = { view ->
                    if (view == null) gameMouseHost?.let { gameMouse?.detachHost(it) }
                    else gameMouse?.attachHost(view)
                    gameMouseHost = view
                },
                onSurfaceViewReady = { videoSurfaceView = it },
                onFirstRealFrameRendered = onFirstRealFrameRendered,
                readViewport = { AutoFocusViewport(zoomScale, panX, liveEffectivePanY()) },
                modifier = Modifier.fillMaxSize(),
            )
            Box(Modifier.fillMaxSize()) {
                // The cursor pill and toolbar are siblings above this canvas, never a second input receiver.
                FullscreenPointerHoverBox(vm, hostToScreen, mouseUiReady, mouseCursor, Modifier.fillMaxSize().pointerInteropFilter { ev ->
                    val action = ev.actionMasked
                    if (menuExpanded && action == MotionEvent.ACTION_DOWN) {
                        onMenuExpandedChange(false)
                        return@pointerInteropFilter true
                    }
                    if ((action == MotionEvent.ACTION_CANCEL && pointerHandler.ownsCanvasGesture) || isExternalPointerEvent(ev)) {
                        if (action == MotionEvent.ACTION_DOWN) touchpadPinching[0] = ev.isTouchpadPinch()
                        val pinching = touchpadPinching[0] || ev.isTouchpadPinch()
                        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) touchpadPinching[0] = false
                        if (!pinching) return@pointerInteropFilter pointerHandler.onCanvasTouchEvent(ev, keyboard?.available == true && mouseUiReady, mouseActions)
                        // A classified pinch keeps the original gesture route below.
                    }
                    if (pointerHandler.onSyntheticTouchWheel(
                            ev = ev,
                            canForward = interactive && keyboard?.available == true && mouseUiReady && gameMouse?.granted != true,
                            density = context.resources.displayMetrics.density,
                            actions = mouseActions,
                        )
                    ) return@pointerInteropFilter true
                    if (action == MotionEvent.ACTION_DOWN && ev.isFromSource(InputDevice.SOURCE_TOUCHSCREEN) &&
                        ev.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER) externalMouseActive = false
                    if (!interactive || liveSurface == null) false
                    else if (nativeInteractive && ev.isFromSource(InputDevice.SOURCE_TOUCHSCREEN) &&
                        ev.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER) {
                                val downNorm = if (action == MotionEvent.ACTION_DOWN) {
                                    liveMapToStream(Offset(ev.x, ev.y), false)
                                } else {
                                    null
                                }
                                when (action) {
                                    MotionEvent.ACTION_DOWN -> {
                                        val modMask = KeyEvent.META_ALT_MASK or KeyEvent.META_CTRL_MASK or
                                            KeyEvent.META_META_MASK or KeyEvent.META_SHIFT_MASK
                                        nativeTapTracker.onDown(
                                            x = ev.x,
                                            y = ev.y,
                                            timeMs = ev.eventTime,
                                            pointerCount = ev.pointerCount,
                                            isFinger = ev.isFromSource(InputDevice.SOURCE_TOUCHSCREEN) &&
                                                ev.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER,
                                            hasModifiers = (ev.metaState and modMask) != 0,
                                            norm = downNorm,
                                            gesture = handoff.generation.takeIf { canProbe() },
                                        )
                                    }
                                    MotionEvent.ACTION_MOVE -> nativeTapTracker.onMove(ev.x, ev.y, ev.pointerCount)
                                    MotionEvent.ACTION_UP -> Unit
                                    else -> nativeTapTracker.cancel()
                                }
                                val handled = nativeInput.motion(ev, ::liveMapToStream)
                                if (handled) {
                                    if (action == MotionEvent.ACTION_DOWN && downNorm != null) {
                                        capsuleDimmed = true
                                    } else if (action == MotionEvent.ACTION_UP) {
                                        val canceled = Build.VERSION.SDK_INT >= 33 &&
                                            (ev.flags and MotionEvent.FLAG_CANCELED) != 0
                                        if (canceled) {
                                            nativeTapTracker.cancel()
                                        } else {
                                            val tap = nativeTapTracker.onUp(
                                                x = ev.x,
                                                y = ev.y,
                                                timeMs = ev.eventTime,
                                                pointerCount = ev.pointerCount,
                                                norm = liveMapToStream(Offset(ev.x, ev.y), true),
                                            )
                                            if (tap != null) {
                                                lastTapNormX = tap.norm.x
                                                lastTapNormY = tap.norm.y
                                                if (canProbe()) {
                                                    handoff.send(tap.gesture) {
                                                        sendImeProbe(tap.norm.x, tap.norm.y)
                                                    }
                                                }
                                            }
                                        }
                                    }
                                } else {
                                    nativeTapTracker.cancel()
                                }
                                handled
                    } else {
                        if (action == MotionEvent.ACTION_DOWN) {
                            val mods = KeyEvent.META_ALT_MASK or KeyEvent.META_CTRL_MASK or KeyEvent.META_META_MASK or KeyEvent.META_SHIFT_MASK
                            touchImeGeneration = handoff.generation.takeIf { ev.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER &&
                                ev.metaState and mods == 0 && canProbe() }
                            if (ev.getToolType(0) == MotionEvent.TOOL_TYPE_STYLUS || ev.getToolType(0) == MotionEvent.TOOL_TYPE_ERASER)
                                vm.hideHostCursor()
                            if (!(ev.pointerCount == 1 && ev.getToolType(0) == MotionEvent.TOOL_TYPE_UNKNOWN)) {
                                capsuleDimmed = true
                                userAdjustedViewport = true
                                if (snapJob?.isActive == true) { snapJob?.cancel(); snapFinalize?.invoke(); snapFinalize = null }
                                recoverTrackpadCursor(beforeWheel = false)
                            }
                        }
                        liveSurface?.motion(ev) { p -> liveMapToStream(p, true) } == true
                    }
                })
                if (kbmOpen && !kbmEditing && (!menuExpanded || kbmOpacityPreview != null)) {
                    VirtualKbmOverlay(
                        profile = previewKbmProfile,
                        snapshot = overlay,
                        onToggleCursor = { liveSurface?.cursor("toggle") },
                        onBounds = { c ->
                            videoCoords?.takeIf { it.isAttached }?.let { parent ->
                                val origin = parent.localPositionOf(c, Offset.Zero)
                                kbmBounds = Rect(origin.x, origin.y, origin.x + c.size.width, origin.y + c.size.height)
                            }
                        },
                        zh = zh,
                        isPortrait = isPortrait,
                        pillPos = kbm.pillPositions.forOrientation(isPortrait),
                        onSavePillPos = { kbm.onSavePillPos(isPortrait, it) },
                        capsuleAtTopCenter = capsuleAtTopCenterState.value,
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
            ViewportZoom(viewport.zoom) { scale ->
                FullscreenCursorOverlay(
                    mouseCursor = mouseCursor,
                    state = state,
                    cursorVisualFlow = vm.cursorVisual,
                    externalMouseActive = externalMouseActive,
                    hostCursor = hostCursor,
                    videoContainerSize = videoContainerSize,
                    zoomScale = scale,
                    cursorNormX = { cursorNormX },
                    cursorNormY = { cursorNormY },
                    liveStreamToScreen = ::liveStreamToScreen,
                )
            }
            FullscreenTapRippleOverlay(
                touchMode = state.touchMode,
                tapPos = tapPos,
                tapIsRight = tapIsRight,
                rippleProgress = rippleProgress,
                longPressAnchor = longPressAnchor,
                longPressProgress = longPressProgress,
                directHoldArmedPos = directHoldArmedPos,
                directDragPos = directDragPos,
            )

            if (state.hintCode == HINT_NO_DISPLAY) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(Color(0xCC0B0C10)),
                    contentAlignment = Alignment.Center,
                ) {
                    if (state.hostMac && state.vdriverStatus != VDRIVER_INSTALLED) {
                        MacNoDisplayHintContent(compact = false)
                    } else {
                        NoDisplayHintContent(
                            vdriverStatus = state.vdriverStatus,
                            vdriverError = state.vdriverError,
                            compact = false,
                            onInstallDriver = deviceActions.onInstallVirtualDisplayDriver,
                            onOpenCreate = deviceActions.onOpenCreateVirtualDisplay,
                        )
                    }
                }
            } else if (state.hintCode == HINT_RDP || state.hintCode == HINT_MAC_PERMISSION) {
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
                        textAlign = TextAlign.Center,
                        modifier = Modifier
                            .widthIn(max = 420.dp)
                            .padding(horizontal = 24.dp),
                    )
                }
            } else if (lockOverlayVisible) {
                val hasSaved = state.activeDevice?.id?.let { state.unlockVaultMeta.containsKey(it) } == true
                val deviceName = state.activeDevice?.name?.takeIf { it.isNotBlank() }
                val focusManager = LocalFocusManager.current
                val noFontPadding = remember { PlatformTextStyle(includeFontPadding = false) }
                var typedSecret by remember(state.remoteLocked) { mutableStateOf("") }
                var saveSecret by remember(state.remoteLocked) { mutableStateOf(false) }
                var showSecret by remember(state.remoteLocked) { mutableStateOf(false) }
                var inputFocused by remember { mutableStateOf(false) }
                val canSubmit = !state.unlockBusy && typedSecret.isNotEmpty()
                val submit: () -> Unit = {
                    if (canSubmit) {
                        focusManager.clearFocus()
                        val s = typedSecret
                        typedSecret = ""
                        deviceActions.onSubmitUnlockPassword(s, saveSecret)
                    }
                }
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(Color.Black.copy(alpha = 0.56f))
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                        ) {
                            if (unlockDialogOpen) unlockDialogOpen = false
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    LiquidGlassSheetContent(
                        title = MobileUiStrings.securityUnlockComputer(zh),
                        onDismiss = {
                            if (unlockDialogOpen) unlockDialogOpen = false else onReturnToHub()
                        },
                        darkOverlay = true,
                        modifier = Modifier
                            .widthIn(max = 380.dp)
                            .padding(horizontal = 20.dp)
                            .imePadding(),
                    ) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .verticalScroll(rememberScrollState()),
                            verticalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            if (deviceName != null) {
                                Text(
                                    text = deviceName,
                                    color = DarkRcPalette.label2,
                                    fontSize = 13.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            val fieldShape = RoundedCornerShape(12.dp)
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .heightIn(min = 46.dp)
                                    .clip(fieldShape)
                                    .background(DarkRcPalette.bgField)
                                    .border(
                                        width = if (inputFocused) 1.dp else 0.75.dp,
                                        color = if (inputFocused) {
                                            DarkRcPalette.accent.copy(alpha = 0.55f)
                                        } else {
                                            DarkRcPalette.chipBorder
                                        },
                                        shape = fieldShape,
                                    )
                                    .padding(start = 14.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Box(
                                    modifier = Modifier.weight(1f),
                                    contentAlignment = Alignment.CenterStart,
                                ) {
                                    if (typedSecret.isEmpty()) {
                                        Text(
                                            text = MobileUiStrings.securityEnterUnlockPassword(zh),
                                            color = DarkRcPalette.label3,
                                            style = TextStyle(
                                                fontSize = 14.5.sp,
                                                platformStyle = noFontPadding,
                                            ),
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    BasicTextField(
                                        value = typedSecret,
                                        onValueChange = { typedSecret = it.replace("\n", "") },
                                        singleLine = true,
                                        enabled = !state.unlockBusy,
                                        visualTransformation = if (showSecret) {
                                            VisualTransformation.None
                                        } else {
                                            PasswordVisualTransformation()
                                        },
                                        keyboardOptions = KeyboardOptions(
                                            keyboardType = KeyboardType.Password,
                                            imeAction = ImeAction.Done,
                                        ),
                                        keyboardActions = KeyboardActions(onDone = { submit() }),
                                        textStyle = TextStyle(
                                            color = DarkRcPalette.label,
                                            fontSize = 14.5.sp,
                                            platformStyle = noFontPadding,
                                        ),
                                        cursorBrush = SolidColor(DarkRcPalette.accent),
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .onFocusChanged { inputFocused = it.isFocused },
                                    )
                                }
                                Box(
                                    modifier = Modifier
                                        .size(32.dp)
                                        .clip(CircleShape)
                                        .liquidPress(pressedScale = 0.9f) { showSecret = !showSecret },
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Icon(
                                        imageVector = if (showSecret) {
                                            Icons.Rounded.VisibilityOff
                                        } else {
                                            Icons.Rounded.Visibility
                                        },
                                        contentDescription = if (showSecret) {
                                            if (!zh) "Hide" else "隐藏"
                                        } else {
                                            if (!zh) "Show" else "显示"
                                        },
                                        tint = DarkRcPalette.label2,
                                        modifier = Modifier.size(18.dp),
                                    )
                                }
                            }
                            if (!state.unlockError.isNullOrBlank()) {
                                Text(
                                    text = state.unlockError,
                                    color = DarkRcPalette.red,
                                    fontSize = 12.5.sp,
                                )
                            }
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .heightIn(min = 40.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween,
                            ) {
                                Text(
                                    text = MobileUiStrings.securityRememberPassword(zh),
                                    color = DarkRcPalette.label,
                                    style = TextStyle(
                                        fontSize = 14.5.sp,
                                        fontWeight = FontWeight.Medium,
                                        platformStyle = noFontPadding,
                                    ),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                RcSwitch(
                                    checked = saveSecret,
                                    onCheckedChange = { if (!state.unlockBusy) saveSecret = it },
                                    darkOverlay = true,
                                )
                            }
                            if (hasSaved) {
                                LiquidSheetButton(
                                    text = MobileUiStrings.securityUnlockWithSavedPassword(zh),
                                    onClick = deviceActions.onUnlockNow,
                                    primary = true,
                                    enabled = !state.unlockBusy,
                                    busy = state.unlockBusy,
                                    darkOverlay = true,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                LiquidSheetButton(
                                    text = MobileUiStrings.securityUnlockWithEnteredPassword(zh),
                                    onClick = submit,
                                    primary = false,
                                    enabled = canSubmit,
                                    busy = false,
                                    darkOverlay = true,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            } else {
                                LiquidSheetButton(
                                    text = MobileUiStrings.securityUnlock(zh),
                                    onClick = submit,
                                    primary = true,
                                    enabled = canSubmit,
                                    busy = state.unlockBusy,
                                    darkOverlay = true,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                        }
                    }
                }
            }
            }
        }

        val chromeAlphaState = animateFloatAsState(
            targetValue = if (heroTransitionActive) 0f else 1f,
            animationSpec = tween(if (heroTransitionActive) 90 else 150, easing = IosNavEasing),
            label = "fsChromeAlpha",
        )
        Box(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer { alpha = chromeAlphaState.value },
        ) {
        FullscreenSection {
        // Optional lightweight live FPS + RTT HUD badge in Fullscreen (never intercepts touch)
        if (state.quality.showStatsHud && !kbmEditing) {
            StatsHudBadge(liveStats, Modifier.align(Alignment.TopStart), vpnActive = state.proxyVpnActive)
        }

        // Virtual Gamepad overlay: sits ABOVE the remote video canvas so lockTouch / pureGamepadMode
        // shields & black OLED backdrop cover only the video canvas, and BELOW the floating capsule /
        // Control Center so controls are never blocked or hidden.
        AnimatedVisibility(
            visible = state.virtualGamepadOpen && !menuExpanded && !state.hostMac,
            enter = fadeIn(tween(160)),
            exit = fadeOut(tween(130)),
            modifier = Modifier.fillMaxSize(),
        ) {
            VirtualGamepadOverlay(
                onStateChange = onVirtualGamepadState,
                editing = gamepadEditing,
                onEditingChange = { gamepadEditing = it },
                layout = gamepadLayout,
                onLayoutChange = { updateGamepadLayout(it) },
            )
        }

        AnimatedVisibility(
            visible = state.virtualKbmOpen && kbmEditing && !menuExpanded,
            enter = fadeIn(tween(160)),
            exit = fadeOut(tween(130)),
            modifier = Modifier.fillMaxSize(),
        ) {
            key(state.sessionToken, state.activeDevice?.id, activeKbmProfile.id) {
                VirtualKbmEditor(
                    ownerToken = state.sessionToken,
                    deviceId = state.activeDevice?.id,
                    touchMode = state.touchMode,
                    profile = activeKbmProfile,
                    isPortrait = isPortrait,
                    isTesting = kbmTesting,
                    zh = zh,
                    pillPos = kbm.pillPositions.forOrientation(isPortrait),
                    onSavePillPos = { kbm.onSavePillPos(isPortrait, it) },
                    capsuleAtTopCenter = capsuleAtTopCenterState.value,
                    onToggleTest = { kbmTesting = !kbmTesting },
                    onDone = { controls ->
                        kbm.onSaveLayout(isPortrait, controls)
                        kbmTesting = false
                        kbmEditing = false
                    },
                    onCancel = {
                        kbmTesting = false
                        kbmEditing = false
                    },
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }

        CompositionLocalProvider(LocalVideoBackdrop provides backdropBitmap) {
        // Subtle translucent tap-outside scrim for floating Control Center
        AnimatedVisibility(
            visibleState = menuTransitionState,
            enter = fadeIn(tween(180)),
            exit = fadeOut(tween(140)),
            modifier = Modifier.fillMaxSize(),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(Color(0x0A0A0E16))
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                    ) {
                        capsuleDimmed = true
                        onMenuExpandedChange(false)
                    },
            )
        }

        val capCfg = LocalConfiguration.current
        val capLandscape = capCfg.orientation == Configuration.ORIENTATION_LANDSCAPE
        val fallbackScreenW = with(density) { capCfg.screenWidthDp.dp.toPx() }
        val fallbackScreenH = with(density) { capCfg.screenHeightDp.dp.toPx() }
        val screenW = (if (rootSizePx.width > 0) rootSizePx.width.toFloat() else fallbackScreenW).coerceAtLeast(1f)
        val screenH = (if (rootSizePx.height > 0) rootSizePx.height.toFloat() else fallbackScreenH).coerceAtLeast(1f)
        val layoutDirection = LocalLayoutDirection.current
        val cutoutInsets = WindowInsets.displayCutout
        val edgePadPx = with(density) { 2.dp.toPx() }
        var capsuleAvoidCutout by remember(context) {
            mutableStateOf(CapsuleLayoutStore.isAvoidCutout(context))
        }
        // Fullscreen hides system bars via applySystemBars; reading statusBars/navigationBars
        // here only picks up 1-2 transient frames when returning from non-immersive system
        // pickers (e.g. file chooser), causing the capsule and overlays to bounce vertically.
        val leftSafePx = if (capsuleAvoidCutout) {
            maxOf(cutoutInsets.getLeft(density, layoutDirection).toFloat(), edgePadPx)
        } else {
            edgePadPx
        }
        val rightSafePx = if (capsuleAvoidCutout) {
            maxOf(cutoutInsets.getRight(density, layoutDirection).toFloat(), edgePadPx)
        } else {
            edgePadPx
        }
        val topSafePx = maxOf(
            cutoutInsets.getTop(density).toFloat(),
            with(density) { 3.dp.toPx() },
        )
        val bottomSafePx = maxOf(
            cutoutInsets.getBottom(density).toFloat(),
            with(density) { 4.dp.toPx() },
        )
        var edgeAutoHide by remember(context) {
            mutableStateOf(CapsuleLayoutStore.isEdgeAutoHide(context))
        }
        var capsuleSize by remember(context) {
            mutableStateOf(CapsuleLayoutStore.loadCapsuleSize(context))
        }
        var morphWidthPreviewActive by remember(menuExpanded, menuPage) { mutableStateOf(false) }
        val previewMorphBar = menuExpanded && menuPage == ControlCenterPage.KeyboardShortcuts && morphWidthPreviewActive
        val controlCenterAlpha by animateFloatAsState(
            targetValue = if (previewMorphBar) 0.16f else 1f,
            animationSpec = tween(150),
            label = "controlCenterPreviewAlpha",
        )
        var morphMeasured by remember { mutableStateOf(IntSize.Zero) }
        val popoverTopPadDpState = remember { mutableStateOf(52.dp) }
        val popoverTopPadding = remember {
            object : PaddingValues by PaddingValues(0.dp) {
                override fun calculateTopPadding(): Dp = popoverTopPadDpState.value
            }
        }

        if (!kbmEditing) {
            ViewportZoom(viewport.badgeZoom) { scale ->
                FullscreenCapsuleOverlay(
                    state = state,
                    screenW = screenW,
                    screenH = screenH,
                    leftSafePx = leftSafePx,
                    rightSafePx = rightSafePx,
                    topSafePx = topSafePx,
                    bottomSafePx = bottomSafePx,
                    capsuleAlphaState = capsuleAlphaState,
                    capsuleDimmed = capsuleDimmed,
                    edgeAutoHide = edgeAutoHide,
                    capsuleSize = capsuleSize,
                    menuExpanded = menuExpanded,
                    menuPage = menuPage,
                    inputBarOpen = inputBarOpen,
                    previewMorphBar = previewMorphBar,
                    zoomScale = scale,
                    popoverTopPadDpState = popoverTopPadDpState,
                    capsuleAtTopCenterState = capsuleAtTopCenterState,
                    onTouchCapsule = {
                        stopMotion()
                        lastCapsuleTouchMs = System.currentTimeMillis()
                    },
                    onUndimCapsule = {
                        stopMotion()
                        lastCapsuleTouchMs = System.currentTimeMillis()
                        capsuleDimmed = false
                    },
                    onReturnToHub = onReturnToHub,
                    onSetTouchMode = { mode ->
                        stopMotion()
                        deviceActions.onSetTouchMode(mode)
                    },
                    onShowToast = onShowToast,
                    onResetZoom = {
                        userAdjustedViewport = true
                        imeLiftSuppressed = false
                        zoomScale = 1f
                        panX = 0f
                        panY = 0f
                    },
                    onToggleKeyboard = ::toggleKeyboard,
                    onToggleOrientation = onToggleOrientation,
                    onMenuExpandedChange = onMenuExpandedChange,
                    onOpenControlCenter = ::openControlCenter,
                )
            }
        }

        // Non-blocking lock/screensaver or elevated-window pill (video & input stay active)
        val showLockedPill = state.hintCode == HINT_LOCKED && state.hasFirstFrame && !lockOverlayVisible
        val showElevatedPill = state.hintCode == HINT_ELEVATED && state.hintMessage.isNotBlank()
        var lastLockedPill by remember { mutableStateOf(false) }
        if (showLockedPill || showElevatedPill) {
            lastLockedPill = showLockedPill
        }
        AnimatedVisibility(
            visible = (showLockedPill || showElevatedPill) && !kbmEditing && !gamepadEditing && !menuExpanded && !inputBarOpen,
            enter = fadeIn(tween(160)),
            exit = fadeOut(tween(130)),
            modifier = Modifier
                .align(Alignment.TopCenter)
                .padding(popoverTopPadding)
                .padding(horizontal = 16.dp),
        ) {
            val canUnlockAction = lastLockedPill && state.remoteLocked && state.remoteCanUnlock
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier
                    .widthIn(max = 460.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(Color(0xD91A1610))
                    .border(0.75.dp, Color(0x80FFC865), RoundedCornerShape(999.dp))
                    .padding(
                        start = if (lastLockedPill) 12.dp else 14.dp,
                        end = if (canUnlockAction) 6.dp else if (lastLockedPill) 12.dp else 14.dp,
                        top = if (canUnlockAction) 5.dp else 7.dp,
                        bottom = if (canUnlockAction) 5.dp else 7.dp,
                    ),
            ) {
                if (lastLockedPill) {
                    val useSavedUnlock = state.activeDevice?.id?.let { state.unlockVaultMeta.containsKey(it) } == true &&
                        state.unlockError.isNullOrBlank()
                    Icon(
                        imageVector = Icons.Rounded.Lock,
                        contentDescription = null,
                        tint = Color(0xFFFFD480),
                        modifier = Modifier.size(14.dp),
                    )
                    Text(
                        text = MobileUiStrings.securityLockedOrScreensaver(zh),
                        color = Color(0xFFFFD480),
                        fontSize = 12.sp,
                        lineHeight = 16.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                    )
                    if (canUnlockAction) {
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(Color(0xFFFFD480))
                                .clickable(enabled = !state.unlockBusy) {
                                    if (useSavedUnlock) deviceActions.onUnlockNow() else unlockDialogOpen = true
                                }
                                .padding(horizontal = 10.dp, vertical = 4.dp),
                        ) {
                            Text(
                                text = if (useSavedUnlock) {
                                    MobileUiStrings.securityUnlockAction(zh)
                                } else {
                                    MobileUiStrings.securityPasswordPrompt(zh)
                                },
                                color = Color(0xFF1A1610),
                                fontSize = 12.sp,
                                lineHeight = 14.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                            )
                        }
                    }
                } else {
                    Text(
                        text = state.hintMessage,
                        color = Color(0xFFFFD480),
                        fontSize = 12.sp,
                        lineHeight = 16.sp,
                        fontWeight = FontWeight.Medium,
                        textAlign = TextAlign.Center,
                    )
                }
            }
        }

        // Apple iOS 26 Dark Liquid Glass Control Center (universally clamped & centered via BoxWithConstraints)
        AnimatedVisibility(
            visibleState = menuTransitionState,
            enter = fadeIn(tween(180)) + scaleIn(
                initialScale = 0.94f,
                transformOrigin = TransformOrigin.Center,
                animationSpec = spring(
                    dampingRatio = 0.78f,
                    stiffness = 420f,
                ),
            ),
            exit = fadeOut(tween(140)) + scaleOut(
                targetScale = 0.95f,
                transformOrigin = TransformOrigin.Center,
                animationSpec = tween(140),
            ),
            modifier = Modifier
                .fillMaxSize()
                .zIndex(2f)
                .alpha(controlCenterAlpha),
        ) {
            FullscreenControlCenterPopover(
                state = state,
                liveStats = liveStats,
                menuPage = menuPage,
                onClose = { onMenuExpandedChange(false) },
                gameMouseActive = gameMouseActive,
                onToggleGameMouse = if (!gameMouseAvailable) null else ({
                    if (gameMouseActive) {
                        gameMouseArmedOnMenuOpen = false
                        pendingManualMouseCapture = false
                        gameMouse?.releaseByUser()
                    } else {
                        gameMouseNoticeShown = false
                        gameMouseArmedOnMenuOpen = true
                        pendingManualMouseCapture = true
                        onMenuExpandedChange(false)
                    }
                }),
                onSetClipboardSyncEnabled = deviceActions.onSetClipboardSyncEnabled,
                onNavigate = { vm.openPage(state.sessionToken, it.wire) },
                gamepadLayout = gamepadLayout,
                onGamepadLayoutChange = { updateGamepadLayout(it) },
                onSelectMonitor = { idx ->
                    deviceActions.onSelectMonitor(idx)
                },
                onOpenCreateVirtualDisplay = {
                    onMenuExpandedChange(false)
                    deviceActions.onOpenCreateVirtualDisplay()
                },
                onCloseVirtualDisplay = deviceActions.onCloseVirtualDisplay,
                onSetVirtualMain = deviceActions.onSetVirtualMain,
                onSetMonitorDpi = deviceActions.onSetMonitorDpi,
                onToggleRememberMonitorDpi = deviceActions.onToggleRememberMonitorDpi,
                onUpdateQuality = deviceActions.onUpdateQuality,
                onToggleAudioEnabled = deviceActions.onToggleAudioEnabled,
                onEditVolume = { generation, control, stage, value -> vm.editVolume(state.sessionToken, generation, control, stage, value) },
                onToggleHostAudioMute = deviceActions.onToggleHostAudioMute,
                onSetAudioLossless = deviceActions.onSetAudioLossless,
                onSetAudioChannels = deviceActions.onSetAudioChannels,
                onToggleVirtualGamepad = { next ->
                    if (next && inputBarOpen) {
                        inputBarOpen = false
                        morphImeMode = MorphImeMode.None
                        directImeView?.hideKeyboard()
                    }
                    onToggleVirtualGamepad(next)
                },
                onStartEditGamepadLayout = {
                    if (state.gamepadDriverStatus == GDRIVER_UNKNOWN) {
                        onToggleVirtualGamepad(true)
                    } else {
                        if (inputBarOpen) {
                            inputBarOpen = false
                            morphImeMode = MorphImeMode.None
                            directImeView?.hideKeyboard()
                        }
                        onMenuExpandedChange(false)
                        onToggleVirtualGamepad(true)
                        gamepadEditing = true
                    }
                },
                onInstallGamepadDriver = onInstallGamepadDriver,
                activeKbmProfile = activeKbmProfile,
                kbmProfiles = kbmProfiles,
                deletedKbmProfileName = kbm.deletedProfileName,
                onToggleVirtualKbm = { next ->
                    if (next) {
                        requestEnableVirtualKbm {
                            if (inputBarOpen) {
                                inputBarOpen = false
                                morphImeMode = MorphImeMode.None
                                directImeView?.hideKeyboard()
                            }
                            kbm.onToggle(true)
                        }
                    } else {
                        kbm.onToggle(false)
                    }
                },
                onSelectKbmProfile = kbm.onSelectProfile,
                onSetKbmCameraMode = kbm.onSetCameraMode,
                onSetKbmBlankTapMode = kbm.onSetBlankTapMode,
                onSetKbmSensitivity = kbm.onSetSensitivity,
                onSetKbmOpacity = kbm.onSetOpacity,
                onPreviewKbmOpacity = { kbmOpacityPreview = it },
                hasGyroscope = gyroController.hasGyroscope,
                onSetKbmGyroMode = kbm.onSetGyroMode,
                onSetKbmGyroSensitivity = kbm.onSetGyroSensitivity,
                onStartEditKbmLayout = {
                    requestEnableVirtualKbm {
                        if (inputBarOpen) {
                            inputBarOpen = false
                            morphImeMode = MorphImeMode.None
                            directImeView?.hideKeyboard()
                        }
                        onMenuExpandedChange(false)
                        kbm.onToggle(true)
                        kbmTesting = false
                        kbmEditing = true
                    }
                },
                onCreateKbmProfile = kbm.onCreateProfile,
                onRenameKbmProfile = kbm.onRenameProfile,
                onDuplicateKbmProfile = kbm.onDuplicateProfile,
                onDeleteKbmProfile = kbm.onDeleteProfile,
                onUndoDeleteKbmProfile = kbm.onUndoDeleteProfile,
                onExportKbmShareCode = kbm.onExportShareCode,
                onImportKbmShareCode = kbm.onImportShareCode,
                onTogglePrivacyScreen = deviceActions.onTogglePrivacyScreen,
                onToggleAutoPrivacy = deviceActions.onToggleAutoPrivacy,
                onSetPrivacyOverlay = deviceActions.onSetPrivacyOverlay,
                onToggleLockOnDisconnect = deviceActions.onToggleLockOnDisconnect,
                onUnlockNow = {
                    val hasSaved = state.activeDevice?.id?.let { state.unlockVaultMeta.containsKey(it) } == true
                    if (hasSaved && state.unlockError.isNullOrBlank()) {
                        deviceActions.onUnlockNow()
                    } else {
                        onMenuExpandedChange(false)
                        unlockDialogOpen = true
                    }
                },
                onSendCtrlAltDel = if (state.hostMac) {
                    {
                        // A Mac has no Ctrl+Alt+Del: its counterpart is Force Quit, ⌥⌘Esc (Alt+Ctrl+Esc).
                        onSendKey(MacScan.OPTION, true)
                        onSendKey(MacScan.COMMAND, true)
                        onSendKey(Scan.ESC, true)
                        onSendKey(Scan.ESC, false)
                        onSendKey(MacScan.COMMAND, false)
                        onSendKey(MacScan.OPTION, false)
                        onShowToast(MobileUiStrings.securityFsSentForceQuitMac(zh))
                    }
                } else {
                    {
                        onSendKey(Scan.CTRL, true)
                        onSendKey(Scan.ALT, true)
                        onSendKey(Scan.DELETE, true)
                        onSendKey(Scan.DELETE, false)
                        onSendKey(Scan.ALT, false)
                        onSendKey(Scan.CTRL, false)
                        onShowToast(MobileUiStrings.securityFsSentCtrlAltDel(zh))
                    }
                },
                onDisconnect = {
                    onMenuExpandedChange(false)
                    onDisconnect()
                },
                edgeAutoHide = edgeAutoHide,
                onNativeMultiTouchChange = deviceActions.onNativeMultiTouchChange,
                onSetScrollSpeedPct = deviceActions.onSetScrollSpeedPct,
                onSetTrackpadSensitivityPct = deviceActions.onSetTrackpadSensitivityPct,
                onUpdateFeedbackPrefs = deviceActions.onUpdateFeedbackPrefs,
                onResetFeedbackPrefs = deviceActions.onResetFeedbackPrefs,
                onSetGlassTranslucency = deviceActions.onSetGlassTranslucency,
                onSetGlassBlur = deviceActions.onSetGlassBlur,
                onToggleEdgeAutoHide = { next ->
                    edgeAutoHide = next
                    CapsuleLayoutStore.setEdgeAutoHide(context, next)
                },
                capsuleSize = capsuleSize,
                onCapsuleSizeChange = { next ->
                    capsuleSize = next
                    CapsuleLayoutStore.saveCapsuleSize(context, next)
                },
                capsuleAvoidCutout = capsuleAvoidCutout,
                onCapsuleAvoidCutoutChange = { next ->
                    capsuleAvoidCutout = next
                    CapsuleLayoutStore.setAvoidCutout(context, next)
                },
                morphOrder = morphOrder,
                onMorphOrderChange = { next ->
                    morphOrder = next
                    morphKeys.saveOrder(context, next)
                },
                customMorphKeys = customMorphKeys,
                onAddCustomMorphKey = { created ->
                    val nextCustom = customMorphKeys + created
                    customMorphKeys = nextCustom
                    morphKeys.saveCustomKeys(context, nextCustom)
                    val nextOrder = morphOrder + created.id
                    morphOrder = nextOrder
                    morphKeys.saveOrder(context, nextOrder)
                    onShowToast(if (!zh) "Added ${created.labelEn}" else "已添加 ${created.labelEn}")
                },
                onDeleteCustomMorphKey = { id ->
                    val nextCustom = customMorphKeys.filter { it.id != id }
                    customMorphKeys = nextCustom
                    morphKeys.saveCustomKeys(context, nextCustom)
                    if (id in morphOrder) {
                        val nextOrder = morphOrder.filter { it != id }.ifEmpty { morphKeys.defaultIds }
                        morphOrder = nextOrder
                        morphKeys.saveOrder(context, nextOrder)
                    }
                },
                morphWidthPct = morphWidthPct,
                onMorphWidthPctChange = { next ->
                    morphWidthPct = next
                },
                onMorphWidthPreviewActiveChange = { active ->
                    morphWidthPreviewActive = active
                },
                onResetMorphShortcuts = {
                    morphOrder = morphKeys.defaultIds
                    morphKeys.saveOrder(context, morphKeys.defaultIds)
                    morphWidthPct = DEFAULT_MORPH_WIDTH_PCT
                    MorphKeyStore.clearWidthPct(context)
                    MorphKeyStore.clearPos(context, capLandscape)
                    morphPosResetTick++
                    onShowToast(if (!zh) "Shortcuts, width & position reset" else "已恢复默认快捷键、宽度与位置")
                },
                fileTransfers = fileTransfers,
                onSendFiles = { fsFilePicker.launch(arrayOf("*/*")) },
                onOpenRemoteFileDir = {
                    RcNative.openFileTransferDir()
                    onMenuExpandedChange(false)
                },
                onCancelTransfer = { vm.cancelFileTransfer(it) },
                onRetryTransfer = { vm.retryFileTransfer(it) },
                onDismissTransfer = vm::dismissFileTransfer,
                onReplayTouchDemo = {
                    onMenuExpandedChange(false)
                    touchTutorialVisible = true
                },
                onResetOnboarding = {
                    OnboardingStore.resetAll()
                    wasReconnect = false
                    onboardingResetTick++
                    onShowToast(if (!zh) "All tutorials reset" else "已重置全部教学提示")
                },
                onShowToast = onShowToast,
            )
        }

        SendTextDialog(
            targetName = if (fsSendTextOpen) state.activeDevice?.name else null,
            onSend = { text ->
                val peer = state.activeDevice?.id ?: return@SendTextDialog false
                vm.sendText(peer, text)
            },
            onDismiss = { fsSendTextOpen = false },
        )

        // Left-Thumb Pan Joystick (Trackpad mode only when zoomed in; Direct mode pans directly with 1 finger)
        // Hold center motionless for 1s to drag anywhere.
        val isLandscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
        val joySizeDp = if (isLandscape) 100f else 98f
        val wheelSizeDp = if (isLandscape) 102f else 100f
        val wheelSidePad = if (isLandscape) 22.dp else 18.dp
        val wheelBottomPad = if (isLandscape) 26.dp else 32.dp
        val wheelPosPrefs = remember(context) {
            context.getSharedPreferences("rc_wheel_pos", Context.MODE_PRIVATE)
        }
        val orientKey = if (isLandscape) "land" else "port"

        val joySizePx = with(density) { joySizeDp.dp.toPx() }
        val joyBaseX = with(density) { wheelSidePad.toPx() }.coerceAtLeast(edgePadPx)
        val joyBaseY = (screenH - joySizePx - with(density) { wheelBottomPad.toPx() }).coerceAtLeast(topSafePx)
        val joyMinOffX = (edgePadPx - joyBaseX).coerceAtMost(0f)
        val joyMaxOffX = (screenW - joySizePx - edgePadPx - joyBaseX).coerceAtLeast(0f)
        val joyMinOffY = (topSafePx - joyBaseY).coerceAtMost(0f)
        val joyMaxOffY = (screenH - joySizePx - bottomSafePx - joyBaseY).coerceAtLeast(0f)
        var panNormOff by remember(isLandscape) {
            mutableStateOf(
                Offset(
                    wheelPosPrefs.getFloat("pan_${orientKey}_x", 0f),
                    wheelPosPrefs.getFloat("pan_${orientKey}_y", 0f),
                ),
            )
        }
        var panDragging by remember { mutableStateOf(false) }
        var panLiveOffPx by remember(isLandscape) { mutableStateOf(Offset.Zero) }
        var panDragStartFingerRoot by remember { mutableStateOf(Offset.Zero) }
        var panDragStartOffset by remember { mutableStateOf(Offset.Zero) }
        val panEffectiveOffPx = if (panDragging) {
            panLiveOffPx
        } else {
            Offset(
                (panNormOff.x * screenW).coerceIn(joyMinOffX, joyMaxOffX),
                (panNormOff.y * screenH).coerceIn(joyMinOffY, joyMaxOffY),
            )
        }
        AnimatedVisibility(
            visible = state.feedbackPrefs.showPanWheel && viewport.isZoomed && state.touchMode == TouchMode.Trackpad && !menuExpanded && !state.virtualGamepadOpen && !state.virtualKbmOpen,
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
                .offset { IntOffset(panEffectiveOffPx.x.roundToInt(), panEffectiveOffPx.y.roundToInt()) }
                .displayCutoutPadding()
                .padding(start = wheelSidePad, bottom = wheelBottomPad),
        ) {
            var lastJoyMouseSyncMs by remember { mutableLongStateOf(0L) }
            VirtualPanJoystick(
                modifier = Modifier.systemGestureExclusion(),
                outerSizeDp = joySizeDp,
                dragging = panDragging,
                onPanVelocity = { nx, ny, dtSec ->
                    stopMotion()
                    val cw = videoContainerSize.width.toFloat().coerceAtLeast(1f)
                    val ch = videoContainerSize.height.toFloat().coerceAtLeast(1f)
                    val maxSpeed = maxOf(cw, ch) * 0.92f
                    val dx = -nx * maxSpeed * dtSec
                    val dy = -ny * maxSpeed * dtSec
                    if (dx != 0f || dy != 0f) {
                        userAdjustedViewport = true
                        val prevPanX = panX
                        val activeLift = if (zoomScale > 1.02f && !imeLiftSuppressed) imeLift.value else 0f
                        val basePanY = if (activeLift != 0f) {
                            imeLiftSuppressed = true
                            panY + activeLift
                        } else {
                            panY
                        }
                        val (cx, cy) = liveClampPan(prevPanX + dx, basePanY + dy, zoomScale)
                        panX = cx
                        panY = cy

                        val st = currentState
                        if (st.touchMode == TouchMode.Trackpad) {
                            // The cursor keeps its spot on the phone screen: the PC desktop slides
                            // under it, so it moves across the desktop by the same amount as the view.
                            val nowMs = SystemClock.uptimeMillis()
                            val actualDx = cx - prevPanX
                            val actualDy = cy - basePanY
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
                onCenterDragStart = { fingerRoot ->
                    stopMotion()
                    panDragStartFingerRoot = fingerRoot
                    panDragStartOffset = panEffectiveOffPx
                    panLiveOffPx = panEffectiveOffPx
                    panDragging = true
                },
                onCenterDrag = { fingerRoot ->
                    val nextX = (panDragStartOffset.x + (fingerRoot.x - panDragStartFingerRoot.x))
                        .coerceIn(joyMinOffX, joyMaxOffX)
                    val nextY = (panDragStartOffset.y + (fingerRoot.y - panDragStartFingerRoot.y))
                        .coerceIn(joyMinOffY, joyMaxOffY)
                    panLiveOffPx = Offset(nextX, nextY)
                },
                onCenterDragEnd = {
                    val nx = if (screenW > 1f) panLiveOffPx.x / screenW else 0f
                    val ny = if (screenH > 1f) panLiveOffPx.y / screenH else 0f
                    panNormOff = Offset(nx, ny)
                    wheelPosPrefs.edit()
                        .putFloat("pan_${orientKey}_x", nx)
                        .putFloat("pan_${orientKey}_y", ny)
                        .apply()
                    panDragging = false
                },
            )
        }

        // Hollow Concentric Scroll Wheel (Click-Wheel style) anchored at Bottom-Right in both modes:
        // Tap = 1 scroll step, hold = steady constant-speed continuous scroll (up/down/left/right);
        // hold center motionless for 1s to drag anywhere.
        var wheelNormOff by remember(isLandscape) {
            mutableStateOf(
                Offset(
                    wheelPosPrefs.getFloat("scroll_${orientKey}_x", 0f),
                    wheelPosPrefs.getFloat("scroll_${orientKey}_y", 0f),
                ),
            )
        }
        var wheelDragging by remember { mutableStateOf(false) }
        var wheelLiveOffPx by remember(isLandscape) { mutableStateOf(Offset.Zero) }
        var wheelDragStartFingerRoot by remember { mutableStateOf(Offset.Zero) }
        var wheelDragStartOffset by remember { mutableStateOf(Offset.Zero) }
        val wheelSizePx = with(density) { wheelSizeDp.dp.toPx() }
        val wheelBaseX = (screenW - wheelSizePx - with(density) { wheelSidePad.toPx() }).coerceAtLeast(edgePadPx)
        val wheelBaseY = (screenH - wheelSizePx - with(density) { wheelBottomPad.toPx() }).coerceAtLeast(topSafePx)
        val wheelMinOffX = (edgePadPx - wheelBaseX).coerceAtMost(0f)
        val wheelMaxOffX = (screenW - wheelSizePx - edgePadPx - wheelBaseX).coerceAtLeast(0f)
        val wheelMinOffY = (topSafePx - wheelBaseY).coerceAtMost(0f)
        val wheelMaxOffY = (screenH - wheelSizePx - bottomSafePx - wheelBaseY).coerceAtLeast(0f)
        val wheelEffectiveOffPx = if (wheelDragging) {
            wheelLiveOffPx
        } else {
            Offset(
                (wheelNormOff.x * screenW).coerceIn(wheelMinOffX, wheelMaxOffX),
                (wheelNormOff.y * screenH).coerceIn(wheelMinOffY, wheelMaxOffY),
            )
        }
        AnimatedVisibility(
            visible = state.feedbackPrefs.showScrollWheel && !menuExpanded && !state.virtualGamepadOpen && !state.virtualKbmOpen && !nativeMode,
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
                .offset { IntOffset(wheelEffectiveOffPx.x.roundToInt(), wheelEffectiveOffPx.y.roundToInt()) }
                .displayCutoutPadding()
                .padding(end = wheelSidePad, bottom = wheelBottomPad),
        ) {
            VirtualScrollWheel(
                // Even if dragged to the joystick's edge, the two exclusions total at most 200dp.
                modifier = Modifier.systemGestureExclusion { coordinates ->
                    val size = coordinates.size
                    Rect(0f, 0f, size.width.toFloat(), minOf(size.height.toFloat(), 100f * density.density))
                },
                outerSizeDp = wheelSizeDp,
                dragging = wheelDragging,
                onScrollStart = {
                    stopMotion()
                    // In direct touch mode, align the remote cursor with the last tapped pane
                    // so Windows routes wheel events to that exact scrollable region.
                    if (currentState.touchMode == TouchMode.Direct) {
                        currentOnMouseMove(lastTapNormX, lastTapNormY)
                    } else {
                        recoverTrackpadCursor(beforeWheel = true)
                    }
                },
                onWheelStep = { delta, horizontal ->
                    currentOnWheel(delta, horizontal)
                },
                onCenterDragStart = { fingerRoot ->
                    stopMotion()
                    wheelDragStartFingerRoot = fingerRoot
                    wheelDragStartOffset = wheelEffectiveOffPx
                    wheelLiveOffPx = wheelEffectiveOffPx
                    wheelDragging = true
                },
                onCenterDrag = { fingerRoot ->
                    val nextX = (wheelDragStartOffset.x + (fingerRoot.x - wheelDragStartFingerRoot.x))
                        .coerceIn(wheelMinOffX, wheelMaxOffX)
                    val nextY = (wheelDragStartOffset.y + (fingerRoot.y - wheelDragStartFingerRoot.y))
                        .coerceIn(wheelMinOffY, wheelMaxOffY)
                    wheelLiveOffPx = Offset(nextX, nextY)
                },
                onCenterDragEnd = {
                    val nx = if (screenW > 1f) wheelLiveOffPx.x / screenW else 0f
                    val ny = if (screenH > 1f) wheelLiveOffPx.y / screenH else 0f
                    wheelNormOff = Offset(nx, ny)
                    wheelPosPrefs.edit()
                        .putFloat("scroll_${orientKey}_x", nx)
                        .putFloat("scroll_${orientKey}_y", ny)
                        .apply()
                    wheelDragging = false
                },
            )
        }

        val showGamepadDriverBanner = !menuExpanded &&
            !state.gamepadDriverBannerDismissed &&
            state.gamepadDriverStatus != GDRIVER_UNKNOWN &&
            state.gamepadDriverStatus != GDRIVER_INSTALLED &&
            (state.virtualGamepadOpen ||
                state.physicalGamepadCount > 0 ||
                state.gamepadDriverStatus == GDRIVER_INSTALLING ||
                state.gamepadDriverStatus == GDRIVER_FAILED)
        GamepadDriverBanner(
            visible = showGamepadDriverBanner && !state.hostMac,
            status = state.gamepadDriverStatus,
            error = state.gamepadDriverError,
            onInstall = onInstallGamepadDriver,
            onDismiss = onDismissGamepadDriverBanner,
            modifier = Modifier
                .align(Alignment.TopCenter)
                .displayCutoutPadding()
                .padding(top = 60.dp, start = 14.dp, end = 14.dp),
        )

        // P3 Morphing Capsule Keyboard (in-place morph from main capsule + independent bottom PC keyboard + customizer)
        val screenHDp = config.screenHeightDp.toFloat()
        val compactKeys = screenHDp < 480f
        val isWideMorph = capLandscape || config.screenWidthDp >= 560
        var morphSavedPos by remember(capLandscape, morphPosResetTick) {
            mutableStateOf(MorphKeyStore.loadPos(context, capLandscape))
        }
        var morphCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }
        var morphGrabRect by remember { mutableStateOf<Rect?>(null) }
        var morphDraftRect by remember { mutableStateOf<Rect?>(null) }
        var morphKeysRect by remember { mutableStateOf<Rect?>(null) }
        var morphDragging by remember { mutableStateOf(false) }
        var morphDragPos by remember { mutableStateOf(Offset.Zero) }

        val morphPadPx = with(density) { 8.dp.toPx() }
        val morphW = morphMeasured.width.toFloat().coerceAtLeast(1f)
        val morphH = morphMeasured.height.toFloat().coerceAtLeast(with(density) { 44.dp.toPx() })
        val maxMorphX = (screenW - morphW - morphPadPx).coerceAtLeast(morphPadPx)
        fun maxMorphY(): Float {
            val reserved = maxOf(imeInsets.getBottom(density), if (pcKeyboardOpen) pcKbHeightPx else 0)
            return (screenH - reserved - morphH - morphPadPx).coerceAtLeast(topSafePx)
        }
        val defaultMorphX = ((screenW - morphW) / 2f).coerceIn(morphPadPx, maxMorphX)
        fun curMorphX() = if (morphDragging) morphDragPos.x else morphSavedPos?.let {
            (it.x * screenW - morphW / 2f).coerceIn(morphPadPx, maxMorphX)
        } ?: defaultMorphX
        fun curMorphY() = if (morphDragging) morphDragPos.y else morphSavedPos?.let {
            (it.y * screenH - morphH / 2f).coerceIn(topSafePx, maxMorphY())
        } ?: topSafePx
        val latestCurMorphPos by rememberUpdatedState { Offset(curMorphX(), curMorphY()) }
        val latestMaxMorphX by rememberUpdatedState(maxMorphX)
        val latestMaxMorphY by rememberUpdatedState { maxMorphY() }
        val latestMorphW by rememberUpdatedState(morphW)
        val latestMorphH by rememberUpdatedState(morphH)
        val latestScreenW by rememberUpdatedState(screenW)
        val latestScreenH by rememberUpdatedState(screenH)
        val latestTopSafePx by rememberUpdatedState(topSafePx)
        val latestIsLandscape by rememberUpdatedState(capLandscape)
        val capDragSlopPx = with(density) { 8.dp.toPx() }

        val morphBinding = keyboard.takeUnless { previewMorphBar }
        fun hitMorphShortcut(def: MorphShortcutDef) {
            val binding = morphBinding?.takeIf { it.available } ?: return
            manualIme()
            val scan = def.modifierScan
            if (scan != null) {
                binding.press(scan)?.let { binding.release(scan, false, it) }
            } else binding.shortcut(def.scan, def.mods)
        }

        val availableMorphWidthDp = (config.screenWidthDp - 16).coerceAtLeast(240)
        val morphMaxWidthDp = if (isWideMorph) {
            (availableMorphWidthDp * (morphWidthPct / 100f))
                .roundToInt()
                .coerceIn(minOf(360, availableMorphWidthDp), availableMorphWidthDp)
                .dp
        } else {
            availableMorphWidthDp.dp
        }
        AnimatedVisibility(
            visible = (inputBarOpen && !menuExpanded) || previewMorphBar,
            enter = fadeIn(tween(180, easing = FastOutSlowInEasing)) +
                scaleIn(initialScale = 0.92f, animationSpec = tween(180, easing = FastOutSlowInEasing)),
            exit = fadeOut(tween(140, easing = FastOutSlowInEasing)) +
                scaleOut(targetScale = 0.92f, animationSpec = tween(140, easing = FastOutSlowInEasing)),
            modifier = Modifier
                .then(
                    if (previewMorphBar) {
                        Modifier
                            .zIndex(3f)
                            .align(Alignment.BottomCenter)
                            .padding(
                                bottom = with(density) {
                                    WindowInsets.displayCutout.getBottom(density).toDp()
                                } + 8.dp,
                            )
                    } else {
                        Modifier.offset {
                            IntOffset(
                                curMorphX().roundToInt(),
                                curMorphY().roundToInt(),
                            )
                        }
                    },
                )
                .widthIn(max = morphMaxWidthDp)
                .onSizeChanged { morphMeasured = it }
                .then(
                    if (previewMorphBar) {
                        Modifier
                    } else {
                        Modifier.onGloballyPositioned {
                            morphCoords = it
                            barInVideo = videoCoords?.takeIf { coords -> coords.isAttached }?.localBoundingBoxOf(it)
                        }
                    },
                )
                .then(
                    if (previewMorphBar) {
                        Modifier
                    } else {
                        Modifier.pointerInput(Unit) {
                            awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                        manualIme()
                        val sc = morphCoords?.takeIf { it.isAttached } ?: return@awaitEachGesture
                        val downRoot = sc.localToRoot(down.position)
                        val isGrab = morphGrabRect?.contains(downRoot) == true
                        if (!isGrab) {
                            // Never hijack Draft Box (scroll/paste/select) or shortcut keys (300ms repeat/scroll).
                            if (morphDraftRect?.contains(downRoot) == true) return@awaitEachGesture
                            if (morphKeysRect?.contains(downRoot) == true) return@awaitEachGesture
                        }
                        val pid = down.id
                        var lastRoot = downRoot
                        if (isGrab) {
                            // 0ms instant drag on top grab bar, armed as soon as finger slides > 6dp
                            // (never steals a stationary tap or accidentally hides the IME).
                            val grabSlopPx = with(density) { 6.dp.toPx() }
                            var started = false
                            while (true) {
                                val ev = awaitPointerEvent(PointerEventPass.Initial)
                                val ch = ev.changes.firstOrNull { it.id == pid } ?: break
                                if (!ch.pressed) break
                                val cc = morphCoords?.takeIf { it.isAttached } ?: break
                                lastRoot = cc.localToRoot(ch.position)
                                if ((lastRoot - downRoot).getDistance() >= grabSlopPx) {
                                    ch.consume()
                                    started = true
                                    break
                                }
                            }
                            if (!started) return@awaitEachGesture
                        } else {
                            val aborted = withTimeoutOrNull(200L) {
                                while (true) {
                                    val ev = awaitPointerEvent(PointerEventPass.Initial)
                                    val ch = ev.changes.firstOrNull { it.id == pid } ?: return@withTimeoutOrNull true
                                    if (!ch.pressed) return@withTimeoutOrNull true
                                    val cc = morphCoords?.takeIf { it.isAttached } ?: return@withTimeoutOrNull true
                                    lastRoot = cc.localToRoot(ch.position)
                                    if ((lastRoot - downRoot).getDistance() > capDragSlopPx) return@withTimeoutOrNull true
                                }
                                @Suppress("UNREACHABLE_CODE") true
                            } ?: false
                            if (aborted) return@awaitEachGesture
                        }
                        val start = latestCurMorphPos()
                        morphDragging = true
                        morphImeMode = MorphImeMode.None
                        hideAllIme()
                        val startFinger = lastRoot
                        morphDragPos = start
                        playTouchHaptic(context, currentFeedbackPrefs.uiHaptic)
                        try {
                            while (true) {
                                val ev = awaitPointerEvent(PointerEventPass.Initial)
                                val ch = ev.changes.firstOrNull { it.id == pid } ?: break
                                ch.consume()
                                if (!ch.pressed) break
                                val cc = morphCoords?.takeIf { it.isAttached } ?: continue
                                val cur = cc.localToRoot(ch.position)
                                val nx = (start.x + (cur.x - startFinger.x)).coerceIn(morphPadPx, latestMaxMorphX)
                                val ny = (start.y + (cur.y - startFinger.y)).coerceIn(latestTopSafePx, latestMaxMorphY())
                                morphDragPos = Offset(nx, ny)
                            }
                        } finally {
                            val saved = Offset(
                                ((morphDragPos.x + latestMorphW / 2f) / latestScreenW).coerceIn(0.05f, 0.95f),
                                ((morphDragPos.y + latestMorphH / 2f) / latestScreenH).coerceIn(0.05f, 0.95f),
                            )
                            morphSavedPos = saved
                            MorphKeyStore.savePos(context, latestIsLandscape, saved)
                            morphDragging = false
                        }
                    }
                        }
                    },
                ),
        ) {
            MorphKeyboardBar(
                isWide = isWideMorph,
                isPhoneLandscape = capLandscape && screenHDp < 500f,
                isEn = !zh,
                draftText = kbDraftText,
                onDraftTextChange = { kbDraftText = it },
                imeMode = if (previewMorphBar) MorphImeMode.None else morphImeMode,
                pcKeyboardOpen = if (previewMorphBar) false else pcKeyboardOpen,
                dragging = if (previewMorphBar) false else morphDragging,
                shortcutOrder = morphOrder,
                customKeys = customMorphKeys,
                modStates = if (previewMorphBar) emptyMap() else keyboard?.states.orEmpty(),
                onDraftEditTextReady = { draftEditText = it },
                onBackToCapsule = {
                    if (previewMorphBar) return@MorphKeyboardBar
                    closeInputBar()
                },
                onBackToShortcuts = {
                    manualIme()
                    // Wide takeover [⚡]: collapse back to shortcut single-row, hide IME, keep draft!
                    morphImeMode = MorphImeMode.None
                    hideAllIme()
                },
                onFocusDraftInput = {
                    manualIme()
                    pcKeyboardOpen = false
                    morphImeMode = MorphImeMode.Draft
                    draftEditText?.showKeyboard()
                    directImeView?.releaseFocus()
                },
                onDraftFocusChanged = { focused ->
                    if (focused) {
                        manualIme()
                        pcKeyboardOpen = false
                        morphImeMode = MorphImeMode.Draft
                        directImeView?.releaseFocus()
                    }
                },
                onToggleDirectIme = {
                    manualIme()
                    if (morphImeMode == MorphImeMode.Direct) {
                        morphImeMode = MorphImeMode.None
                        hideAllIme()
                    } else {
                        pcKeyboardOpen = false
                        morphImeMode = MorphImeMode.Direct
                        imeEverShownForBar = false
                        directImeShowToken++
                    }
                },
                onSendDraft = { text, withEnter ->
                    val binding = keyboard
                    if (previewMorphBar || binding?.available != true || draftEditText?.hasPreedit == true) false else {
                        val g = binding.editor("focus_draft")
                        val sent = g != null && sendCommitted(binding, g,
                            if (withEnter) RcNative.IME_SEND_DRAFT_ENTER else RcNative.IME_SEND_DRAFT, text) != null
                        if (directRoute != null) {
                            directRoute = binding.editor("open_direct")?.let { binding to it }
                        } else if (g != null) binding.editor("hide")
                        sent
                    }
                },
                onClearDraft = {
                    kbDraftText = ""
                    if (morphImeMode == MorphImeMode.Draft) {
                        draftEditText?.showKeyboard()
                    }
                },
                onEmptyBackspace = {
                    if (!previewMorphBar) keyboard?.shortcut(Scan.BACKSPACE)
                },
                onHitShortcut = ::hitMorphShortcut,
                inputBinding = morphBinding,
                onModifierDown = if (previewMorphBar) null else ::pressModifier,
                onModifierUp = if (previewMorphBar) null else ::releaseModifier,
                onTogglePcKeyboard = {
                    manualIme()
                    pcKeyboardOpen = !pcKeyboardOpen
                    if (pcKeyboardOpen) {
                        morphImeMode = MorphImeMode.None
                        hideAllIme()
                    }
                },
                onGrabBoundsChanged = { rect -> morphGrabRect = rect },
                onDraftBoxBoundsChanged = { rect -> morphDraftRect = rect },
                onKeysStripBoundsChanged = { rect -> morphKeysRect = rect },
                maxWidthDp = morphMaxWidthDp,
                macHost = state.hostMac,
            )
        }

        // Module 3: First-open MorphKeyboardBar spotlight tutorial
        LaunchedEffect(inputBarOpen, barOpenedManually, menuExpanded, morphImeMode, imeShown, touchTutorialVisible, onboardingResetTick) {
            if (barOpenedManually && inputBarOpen && !menuExpanded && morphImeMode == MorphImeMode.None && !imeShown && !touchTutorialVisible && !kbTutorialVisible) {
                if (OnboardingStore.shouldShow(OnboardingModule.MorphKeyboard)) {
                    delay(260L)
                    if (barOpenedManually && inputBarOpen && !menuExpanded && morphImeMode == MorphImeMode.None && !imeShown && OnboardingStore.shouldShow(OnboardingModule.MorphKeyboard)) {
                        kbTutorialVisible = true
                    }
                }
            }
        }
        // Module 4: First-open Virtual Gamepad teaching overlay
        LaunchedEffect(state.virtualGamepadOpen, menuExpanded, gamepadEditing, touchTutorialVisible, onboardingResetTick) {
            if (state.virtualGamepadOpen && !menuExpanded && !gamepadEditing && !touchTutorialVisible && !gamepadTutorialVisible) {
                if (OnboardingStore.shouldShow(OnboardingModule.VirtualGamepad)) {
                    delay(280L)
                    if (state.virtualGamepadOpen && !menuExpanded && !gamepadEditing && OnboardingStore.shouldShow(OnboardingModule.VirtualGamepad)) {
                        gamepadTutorialVisible = true
                    }
                }
            }
        }

        AnimatedVisibility(
            visible = kbTutorialVisible && inputBarOpen && !menuExpanded && !imeShown,
            enter = fadeIn(tween(180)),
            exit = fadeOut(tween(140)),
            modifier = Modifier.fillMaxSize(),
        ) {
            MorphKeyboardTutorialOverlay(
                isEn = !zh,
                barBottomDp = with(density) { (curMorphY() + morphH).toDp() } + 10.dp,
                onDismiss = {
                    kbTutorialVisible = false
                    OnboardingStore.markSeen(OnboardingModule.MorphKeyboard)
                },
            )
        }

        AnimatedVisibility(
            visible = gamepadTutorialVisible && state.virtualGamepadOpen && !menuExpanded && !gamepadEditing,
            enter = fadeIn(tween(180)),
            exit = fadeOut(tween(140)),
            modifier = Modifier.fillMaxSize(),
        ) {
            VirtualGamepadTutorialOverlay(
                isEn = !zh,
                onDismiss = {
                    gamepadTutorialVisible = false
                    OnboardingStore.markSeen(OnboardingModule.VirtualGamepad)
                },
            )
        }

        // Module 2: Vivid animated full-screen touch gesture tutorial
        AnimatedVisibility(
            visible = touchTutorialVisible && !menuExpanded,
            enter = fadeIn(tween(200)),
            exit = fadeOut(tween(150)),
            modifier = Modifier.fillMaxSize(),
        ) {
            FullscreenGestureTutorialOverlay(
                initialMode = state.touchMode,
                isEn = !zh,
                isLandscape = isLandscape,
                onDismiss = {
                    touchTutorialVisible = false
                    OnboardingStore.markSeen(OnboardingModule.FullscreenTouch)
                },
            )
        }

        // Lazy-mount the editor on first direct-keyboard open so Fullscreen entry avoids EditText/IMM inflation.
        val directOpen = inputBarOpen && morphImeMode == MorphImeMode.Direct && !menuExpanded
        var directImeMounted by remember { mutableStateOf(false) }
        if (directOpen && !directImeMounted) {
            directImeMounted = true
        }
        if (directImeMounted) {
            val directAllowed by rememberUpdatedState {
                directRoute?.first?.available == true && directRoute?.first === keyboard && inputBarOpen && morphImeMode == MorphImeMode.Direct && !currentMenuExpanded
            }
            val currentHasHardwareKeyboard by rememberUpdatedState(hasHardwareKeyboard)
            val currentCloseInputBar by rememberUpdatedState(::closeInputBar)
            val directImeListener = remember(handoff) {
                object : RemoteDirectImeView.Listener {
                    override fun onCommitText(text: String): Boolean {
                        invalidateIme()
                        val route = directRoute ?: return false
                        return sendCommitted(route.first, route.second, RcNative.IME_FINALIZE, text) == KeyboardCommit.Chord
                    }

                    override fun onKey(scan: Int) {
                        invalidateIme()
                        directRoute?.first?.shortcut(scan)
                    }

                    override fun onImeHideAnimationStart() {
                        if (inputBarOpen &&
                            morphImeMode != MorphImeMode.None &&
                            !currentHasHardwareKeyboard
                        ) {
                            currentCloseInputBar()
                        }
                    }

                    override fun onBackPressedPreIme() {
                        currentCloseInputBar()
                    }
                }
            }
            AndroidView(
                factory = { ctx ->
                    RemoteDirectImeView(ctx).also {
                        it.isFocusable = false
                        it.listener = directImeListener
                        it.acceptsInput = { directAllowed() }
                        directImeView = it
                    }
                },
                modifier = Modifier.size(1.dp),
            )
        }
        val directWindowFocused = LocalWindowInfo.current.isWindowFocused
        LaunchedEffect(directImeView, directOpen, directImeShowToken, directWindowFocused) {
            val view = directImeView ?: return@LaunchedEffect
            if (directOpen) {
                if (!view.isAttachedToWindow) withFrameNanos { }
                if (directWindowFocused) {
                    view.showKeyboard()
                }
            } else if (view.hasFocus()) {
                view.hideKeyboard()
            }
        }
        DisposableEffect(Unit) {
            onDispose { directImeView?.discardComposing(restartIme = false) }
        }

        // Independent Bottom-Docked PC Full Keyboard (ONLY when user taps 全键盘 inside Morph Bar)
        AnimatedVisibility(
            visible = inputBarOpen && pcKeyboardOpen && !menuExpanded,
            enter = fadeIn(tween(140)) + slideInVertically(tween(160), initialOffsetY = { it / 2 }),
            exit = fadeOut(tween(90)) + slideOutVertically(tween(110), targetOffsetY = { it / 2 }),
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(horizontal = 6.dp, vertical = 4.dp)
                .onSizeChanged { pcKbHeightPx = it.height },
        ) {
            RemoteKeyBar(
                compact = compactKeys,
                modStates = keyboard?.states.orEmpty(),
                onModifierDown = ::pressModifier,
                onModifierUp = ::releaseModifier,
                onKeyDown = { keyboard?.keyDown(it) },
                onKeyRepeat = { scan, press -> keyboard?.repeat(scan, press) },
                onKeyUp = { scan, press -> keyboard?.keyUp(scan, press) },
                onCollapse = { pcKeyboardOpen = false },
                macHost = state.hostMac,
            )
        }

        val riskAction = pendingKbmEnableAction
        if (riskAction != null) {
            AlertDialog(
                onDismissRequest = { pendingKbmEnableAction = null },
                title = { Text(MobileUiStrings.kbmRiskNoticeTitle(zh)) },
                text = { Text(MobileUiStrings.kbmRiskNoticeBody(zh)) },
                confirmButton = {
                    TextButton(
                        onClick = {
                            pendingKbmEnableAction = null
                            kbm.onAcknowledgeRiskNotice()
                            riskAction()
                        },
                    ) {
                        Text(MobileUiStrings.kbmRiskNoticeConfirm(zh))
                    }
                },
                dismissButton = {
                    TextButton(onClick = { pendingKbmEnableAction = null }) {
                        Text(MobileUiStrings.commonCancel(zh))
                    }
                },
            )
        }
        }
        }
        }
    }
}
