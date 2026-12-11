package com.rc.android.ui

import android.content.res.Configuration
import android.os.Build
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.graphics.Bitmap
import android.view.PointerIcon as AndroidPointerIcon
import android.view.Surface
import android.view.ViewTreeObserver
import android.view.inputmethod.InputMethodManager
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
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
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.DesktopMac
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.ScreenRotation
import androidx.compose.material.icons.rounded.Shield
import androidx.compose.material.icons.rounded.SportsEsports
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.CircularProgressIndicator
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
import androidx.compose.ui.draw.scale
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isBackPressed
import androidx.compose.ui.input.pointer.isForwardPressed
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import com.rc.android.input.GameMouseCapture
import com.rc.android.input.GameMouseCursor
import com.rc.android.input.gameMouseCursor
import com.rc.android.input.ExternalMouseButtons
import com.rc.android.input.ExternalMouseState
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.input.pointer.pointerInteropFilter
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.rc.android.input.HapticRole
import com.rc.android.input.HapticStyle
import com.rc.android.input.VirtualGamepadHaptics
import com.rc.android.input.VirtualGamepadLayoutConfig
import com.rc.android.input.VirtualGamepadLayoutStore
import com.rc.android.model.AudioState
import com.rc.android.model.GDRIVER_FAILED
import com.rc.android.model.GDRIVER_INSTALLED
import com.rc.android.model.GDRIVER_INSTALLING
import com.rc.android.model.GDRIVER_NOT_INSTALLED
import com.rc.android.model.GDRIVER_UNKNOWN
import com.rc.android.model.HostCursor
import com.rc.android.model.HINT_MAC_PERMISSION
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

private enum class ControlCenterPage {
    Root,
    Display,
    Quality,
    Audio,
    Gamepad,
    Security,
    KeyboardShortcuts,
    Guide,
}

private enum class ScrollWheelDir {
    Up,
    Down,
    Left,
    Right,
}

internal enum class CapsuleShape(val key: String) {
    Horizontal("h"),
    Vertical("v"),
    ;

    companion object {
        fun fromKey(key: String?): CapsuleShape =
            entries.firstOrNull { it.key == key } ?: Horizontal
    }
}

private enum class CapsuleSnapEdge { Left, Right, Top, Bottom }

internal data class CapsuleLayoutState(
    val nx: Float = 0.5f,
    val ny: Float = 0.06f,
    val shape: CapsuleShape = CapsuleShape.Horizontal,
)

internal object CapsuleLayoutStore {
    private const val PREFS = "rc_fullscreen_capsule"
    private const val KEY_EDGE_AUTO_HIDE = "edge_auto_hide_v2"

    fun isEdgeAutoHide(context: android.content.Context): Boolean =
        context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
            .getBoolean(KEY_EDGE_AUTO_HIDE, false)

    fun setEdgeAutoHide(context: android.content.Context, enabled: Boolean) {
        context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
            .edit().putBoolean(KEY_EDGE_AUTO_HIDE, enabled).apply()
    }

    fun load(context: android.content.Context, landscape: Boolean): CapsuleLayoutState {
        val prefs = context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
        val key = if (landscape) "cap_land_v1" else "cap_port_v1"
        val raw = prefs.getString(key, null) ?: return CapsuleLayoutState(
            nx = 0.5f,
            ny = if (landscape) 0.08f else 0.065f,
            shape = CapsuleShape.Horizontal,
        )
        val parts = raw.split(',')
        if (parts.size < 3) return CapsuleLayoutState()
        return CapsuleLayoutState(
            nx = (parts[0].toFloatOrNull() ?: 0.5f).coerceIn(0f, 1f),
            ny = (parts[1].toFloatOrNull() ?: 0.065f).coerceIn(0f, 1f),
            shape = CapsuleShape.fromKey(parts[2]),
        )
    }

    fun save(context: android.content.Context, landscape: Boolean, st: CapsuleLayoutState) {
        val prefs = context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
        val key = if (landscape) "cap_land_v1" else "cap_port_v1"
        prefs.edit().putString(
            key,
            String.format(java.util.Locale.US, "%.4f,%.4f,%s", st.nx.coerceIn(0f, 1f), st.ny.coerceIn(0f, 1f), st.shape.key),
        ).apply()
    }

    fun loadPanelPos(context: android.content.Context, tag: String, landscape: Boolean): Offset? {
        val prefs = context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
        val raw = prefs.getString("${tag}_${if (landscape) "land" else "port"}_v1", null) ?: return null
        val p = raw.split(',')
        if (p.size < 2) return null
        val nx = p[0].toFloatOrNull() ?: return null
        val ny = p[1].toFloatOrNull() ?: return null
        return Offset(nx.coerceIn(0.05f, 0.95f), ny.coerceIn(0.05f, 0.95f))
    }

    fun savePanelPos(context: android.content.Context, tag: String, landscape: Boolean, pos: Offset) {
        val prefs = context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
        prefs.edit().putString(
            "${tag}_${if (landscape) "land" else "port"}_v1",
            String.format(java.util.Locale.US, "%.4f,%.4f", pos.x.coerceIn(0.05f, 0.95f), pos.y.coerceIn(0.05f, 0.95f)),
        ).apply()
    }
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
    onNativeMultiTouchChange: (Boolean) -> Unit,
    onTouchFrame: (IntArray) -> Unit,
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
    onSetMonitorDpi: (String, Int) -> Unit,
    onToggleRememberMonitorDpi: () -> Unit = {},
    onInstallVirtualDisplayDriver: () -> Unit,
    onTogglePrivacyScreen: () -> Unit = {},
    onToggleAutoPrivacy: () -> Unit = {},
    onToggleLockOnDisconnect: () -> Unit = {},
    onMouseMove: (Float, Float) -> Unit,
    onMouseButton: (Int, Boolean) -> Unit,
    externalMouseState: ExternalMouseState = remember { ExternalMouseState() },
    gameMouse: GameMouseCapture? = null,
    onPen: (Int, Float, Float, Float, Int, Int, Int) -> Unit,
    onWheel: (Int, Boolean) -> Unit,
    onSendText: (String) -> Unit,
    onSendKey: (Int, Boolean) -> Unit,
    onTapKey: (Int) -> Unit,
    onTapChord: (Int, Int) -> Unit,
    onShowToast: (String) -> Unit,
    onToggleVirtualGamepad: (Boolean) -> Unit = {},
    onVirtualGamepadState: (Int, Int, Int, Int, Int, Int, Int) -> Unit = { _, _, _, _, _, _, _ -> },
    onInstallGamepadDriver: () -> Unit = {},
    onDismissGamepadDriverBanner: () -> Unit = {},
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
    var morphImeMode by remember { mutableStateOf(MorphImeMode.None) }
    var pcKeyboardOpen by remember { mutableStateOf(false) }
    var directImeView by remember { mutableStateOf<RemoteDirectImeView?>(null) }
    var morphPosResetTick by remember { mutableIntStateOf(0) }
    var draftTapNonce by remember { mutableIntStateOf(0) }
    var kbDraftField by remember { mutableStateOf(TextFieldValue(MORPH_DRAFT_SENTINEL, TextRange(1))) }
    val morphCtx = LocalContext.current
    val hostComposeView = LocalView.current
    val sendNativeFrame by rememberUpdatedState(onTouchFrame)
    val nativeInput = remember(hostComposeView) {
        NativeTouchInput({ hostComposeView.postOnAnimation(it) }, { sendNativeFrame(it) })
    }
    // A Mac host has its own shortcut catalogue, order and custom keys; a Windows host keeps MorphKeyStore's.
    val morphKeys = morphKeySet(state.hostMac)
    var customMorphKeys by remember(morphKeys) { mutableStateOf(morphKeys.loadCustomKeys(morphCtx)) }
    var morphOrder by remember(morphKeys) { mutableStateOf(morphKeys.loadOrder(morphCtx, customMorphKeys)) }
    var morphWidthPct by remember { mutableIntStateOf(MorphKeyStore.loadWidthPct(morphCtx)) }
    var onboardingResetTick by remember { mutableIntStateOf(0) }
    var touchTutorialVisible by remember { mutableStateOf(false) }
    var kbTutorialVisible by remember { mutableStateOf(false) }
    var gamepadTutorialVisible by remember { mutableStateOf(false) }
    var externalMouseActive by remember { mutableStateOf(false) }
    val gameMouseAvailable = gameMouse != null && state.sessionPhase == SessionPhase.Connected &&
        state.hasFirstFrame && !inputBarOpen && !imeShown && !state.createDisplayOpen &&
        !state.virtualGamepadOpen && !touchTutorialVisible && !kbTutorialVisible && !gamepadTutorialVisible
    LaunchedEffect(gameMouseAvailable, menuExpanded) {
        if (!gameMouseAvailable || menuExpanded) gameMouse?.release()
    }
    LaunchedEffect(state.sessionPhase) {
        if (state.sessionPhase != SessionPhase.Connected) {
            externalMouseActive = false
            gameMouse?.resetSession()
        }
    }
    DisposableEffect(gameMouse, state.activeDevice?.id) { onDispose { gameMouse?.resetSession() } }
    DisposableEffect(gameMouse, state.activeDevice?.id, state.currentMonitorIndex) {
        onDispose {
            externalMouseActive = false
            gameMouse?.releaseByUser()
        }
    }
    BackHandler(enabled = gameMouse?.armed == true) { gameMouse?.releaseByUser() }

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
        state.createDisplayOpen,
        onboardingResetTick,
    ) {
        if (state.sessionPhase == SessionPhase.Connected &&
            state.hasFirstFrame &&
            !wasReconnect &&
            !menuExpanded &&
            !inputBarOpen &&
            !state.virtualGamepadOpen &&
            !state.createDisplayOpen &&
            !touchTutorialVisible &&
            OnboardingStore.shouldShow(morphCtx, OnboardingModule.FullscreenTouch, state.devices.size)
        ) {
            delay(420L)
            if (OnboardingStore.shouldShow(morphCtx, OnboardingModule.FullscreenTouch, state.devices.size)) {
                touchTutorialVisible = true
            }
        }
    }
    val morphFocusRequester = remember { FocusRequester() }
    val keyboardController = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current

    fun forceShowDraftIme() {
        runCatching { morphFocusRequester.requestFocus() }
        keyboardController?.show()
        hostComposeView.post {
            runCatching { morphFocusRequester.requestFocus() }
            keyboardController?.show()
            val imm = morphCtx.getSystemService(android.content.Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.showSoftInput(hostComposeView, InputMethodManager.SHOW_IMPLICIT)
        }
        hostComposeView.postDelayed({
            if (morphImeMode == MorphImeMode.Draft) {
                runCatching { morphFocusRequester.requestFocus() }
                keyboardController?.show()
                val imm = morphCtx.getSystemService(android.content.Context.INPUT_METHOD_SERVICE) as? InputMethodManager
                imm?.showSoftInput(hostComposeView, InputMethodManager.SHOW_IMPLICIT)
            }
        }, 120L)
    }

    /** P3 Morphing Capsule: tapping ⌨ morphs main capsule in-place WITHOUT auto-popping System IME. */
    fun toggleKeyboard() {
        onMenuExpandedChange(false)
        if (inputBarOpen) {
            inputBarOpen = false
            morphImeMode = MorphImeMode.None
            pcKeyboardOpen = false
            directImeView?.hideKeyboard()
            focusManager.clearFocus()
            keyboardController?.hide()
        } else {
            if (state.virtualGamepadOpen) onToggleVirtualGamepad(false)
            inputBarOpen = true
            morphImeMode = MorphImeMode.None
            pcKeyboardOpen = false
        }
    }
    var imeEverShownForBar by remember { mutableStateOf(false) }
    var keyBarBottomPx by remember { mutableIntStateOf(0) }
    // Where the user last tapped in direct-touch mode (stream coords), so the picture can be
    // pushed up to keep that spot above the keyboard.
    var lastTapNormX by remember { mutableFloatStateOf(0.5f) }
    var lastTapNormY by remember { mutableFloatStateOf(0.5f) }

    // Unified modifier state machine (Ctrl/Alt/Shift/Win):
    // - Short tap (<350ms): one-shot Armed toggle (zero premature KeyDown) or Win Start Menu tap
    // - Long press (350ms): haptic buzz + Locked sticky (or Win Armed wait)
    // - Hold + companion key/mouse/wheel: live two-handed HoldChord, released on lift
    val modStates = remember { mutableStateMapOf<Int, ModState>() }
    val currentOnSendKey by rememberUpdatedState(onSendKey)
    val currentOnSendText by rememberUpdatedState(onSendText)
    val currentOnTapKey by rememberUpdatedState(onTapKey)
    val currentHostMac by rememberUpdatedState(state.hostMac)

    val modMachine = remember {
        ModifierStateMachine(
            states = modStates,
            onSendKey = { scan, down -> currentOnSendKey(scan, down) },
            onTapKey = { scan -> currentOnTapKey(scan) },
            onSendText = { text -> currentOnSendText(text) },
            macHost = { currentHostMac },
        )
    }

    fun releaseArmedModifiers() = modMachine.releaseArmed()

    fun releaseAllModifiers() = modMachine.releaseAll()

    fun toggleStickyModifier(scan: Int) {
        modMachine.onModifierDown(scan)
        modMachine.onModifierUp(scan)
    }

    DisposableEffect(hostComposeView, modMachine) {
        // MainActivity sends ReleaseAll on this same window-focus loss. Reset on the UI thread
        // in the focus event itself, not on a later composition after new input could arrive.
        val listener = ViewTreeObserver.OnWindowFocusChangeListener { focused ->
            if (!focused) {
                externalMouseActive = false
                nativeInput.cancel()
                modMachine.resetAfterGlobalRelease()
            }
        }
        val observer = hostComposeView.viewTreeObserver
        observer.addOnWindowFocusChangeListener(listener)
        if (!hostComposeView.hasWindowFocus()) modMachine.resetAfterGlobalRelease()
        onDispose {
            // A floating observer may be merged into the window observer during attach.
            val current = if (observer.isAlive) observer else hostComposeView.viewTreeObserver
            current.removeOnWindowFocusChangeListener(listener)
            releaseAllModifiers()
        }
    }

    fun sendDraftToRemote(text: String, withEnter: Boolean) {
        // When sending a draft without explicit Enter (withEnter = false), strip trailing newlines
        // and send internal newlines as Shift+Enter so we ONLY type text into the remote PC input
        // box without accidentally triggering Enter / auto-submitting in chat apps.
        val body = if (withEnter) text else text.trimEnd('\r', '\n')
        val run = StringBuilder()
        for (ch in body) {
            when (ch) {
                '\r' -> Unit
                '\n' -> {
                    if (run.isNotEmpty()) currentOnSendText(run.toString())
                    run.clear()
                    if (withEnter) {
                        currentOnTapKey(Scan.ENTER)
                    } else {
                        onTapChord(Scan.SHIFT, Scan.ENTER)
                    }
                }
                '\t' -> {
                    if (run.isNotEmpty()) currentOnSendText(run.toString())
                    run.clear()
                    currentOnTapKey(Scan.TAB)
                }
                else -> run.append(ch)
            }
        }
        if (run.isNotEmpty()) currentOnSendText(run.toString())
        if (withEnter) currentOnTapKey(Scan.ENTER)
        releaseArmedModifiers()
    }

    fun sendModifierChordText(text: String) {
        modMachine.fireModifierChordText(text)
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

    var longPressAnchor by remember { mutableStateOf<Offset?>(null) }
    val longPressProgress = remember { Animatable(0f) }
    var longPressRingJob by remember { mutableStateOf<Job?>(null) }
    fun cancelLongPressRing() {
        longPressRingJob?.cancel()
        longPressRingJob = null
        longPressAnchor = null
    }
    fun startLongPressRing(pos: Offset, totalMs: Long = GESTURE_LONG_PRESS_MS) {
        longPressRingJob?.cancel()
        longPressAnchor = pos
        longPressRingJob = scope.launch {
            longPressProgress.snapTo(0f)
            delay(GESTURE_LONG_PRESS_RING_DELAY_MS)
            longPressProgress.animateTo(
                targetValue = 1f,
                animationSpec = tween(
                    durationMillis = (totalMs - GESTURE_LONG_PRESS_RING_DELAY_MS).toInt().coerceAtLeast(1),
                    easing = LinearEasing,
                ),
            )
        }
    }

    var directHoldArmedPos by remember { mutableStateOf<Offset?>(null) }
    var directDragPos by remember { mutableStateOf<Offset?>(null) }
    var scrollFlingJob by remember { mutableStateOf<Job?>(null) }
    fun cancelScrollFling() {
        scrollFlingJob?.cancel()
        scrollFlingJob = null
    }
    val flingOnWheel by rememberUpdatedState(onWheel)
    fun startScrollFling(vxUnitsPerSec: Float, vyUnitsPerSec: Float) {
        scrollFlingJob?.cancel()
        scrollFlingJob = scope.launch {
            var vx = vxUnitsPerSec
            var vy = vyUnitsPerSec
            var accumX = 0f
            var accumY = 0f
            val stepMs = 16L
            val dtSec = stepMs / 1000f
            while (kotlin.math.abs(vx) >= 40f || kotlin.math.abs(vy) >= 40f) {
                delay(stepMs)
                accumX += vx * dtSec
                accumY += vy * dtSec
                if (kotlin.math.abs(accumY) >= 20f) {
                    val step = accumY.toInt()
                    accumY -= step.toFloat()
                    flingOnWheel(step, false)
                }
                if (kotlin.math.abs(accumX) >= 20f) {
                    val step = accumX.toInt()
                    accumX -= step.toFloat()
                    flingOnWheel(step, true)
                }
                vx *= 0.88f
                vy *= 0.88f
            }
        }
    }

    // The "hold reached" buzz: a heavy click the hand clearly feels, unlike the light
    // long-press haptic some phones barely play.
    val context = LocalContext.current
    val isGamepadCompact = config.screenWidthDp < 560
    var gamepadEditing by remember { mutableStateOf(false) }
    var gamepadLayout by remember(isGamepadCompact) {
        mutableStateOf(VirtualGamepadLayoutStore.load(context, isGamepadCompact))
    }
    fun updateGamepadLayout(next: VirtualGamepadLayoutConfig) {
        gamepadLayout = next
        VirtualGamepadLayoutStore.save(context, isGamepadCompact, next)
    }

    var menuPage by remember { mutableStateOf(ControlCenterPage.Root) }
    var pendingMenuPage by remember { mutableStateOf<ControlCenterPage?>(null) }
    fun openControlCenter(page: ControlCenterPage = ControlCenterPage.Root) {
        pendingMenuPage = page
        menuPage = page
        gamepadEditing = false
        onMenuExpandedChange(true)
    }
    LaunchedEffect(menuExpanded) {
        if (menuExpanded) {
            menuPage = pendingMenuPage ?: ControlCenterPage.Root
            pendingMenuPage = null
            gamepadEditing = false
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
    BackHandler(enabled = menuExpanded) {
        if (menuPage != ControlCenterPage.Root) {
            menuPage = ControlCenterPage.Root
        } else {
            onMenuExpandedChange(false)
        }
    }
    BackHandler(enabled = gamepadEditing && !menuExpanded) {
        gamepadEditing = false
    }
    BackHandler(enabled = state.virtualGamepadOpen && gamepadLayout.pureGamepadMode && !gamepadEditing && !menuExpanded) {
        updateGamepadLayout(gamepadLayout.copy(pureGamepadMode = false))
    }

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
    val nativeMode = state.nativeMultiTouch && state.hostSupportsMultiTouch && state.touchMode == TouchMode.Direct &&
        state.sessionPhase == SessionPhase.Connected
    // Removing a surface, opening the controls or changing display must end the gesture on its old target.
    val nativeInteractive = nativeMode && !menuExpanded && !state.createDisplayOpen &&
        !touchTutorialVisible && !kbTutorialVisible && !gamepadTutorialVisible
    DisposableEffect(nativeInteractive, state.currentMonitorIndex,
        state.streamMeta.width, state.streamMeta.height, videoContainerSize) {
        onDispose { nativeInput.cancel() }
    }
    var userAdjustedViewport by remember { mutableStateOf(false) }
    LaunchedEffect(nativeMode, state.activeWindow?.hwnd, state.currentMonitorIndex) {
        userAdjustedViewport = nativeMode
        if (nativeMode) { zoomScale = 1f; panX = 0f; panY = 0f }
    }

    fun applyInitialWindowFocus(size: IntSize) {
        if (nativeMode || size.width <= 0 || size.height <= 0) return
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

    // Dual isolated IME modes (Direct vs Draft) + independent PC Full Keyboard.
    LaunchedEffect(inputBarOpen, morphImeMode, pcKeyboardOpen, draftTapNonce) {
        if (inputBarOpen && morphImeMode != MorphImeMode.None && !pcKeyboardOpen) {
            imeEverShownForBar = false
        }
        if (!inputBarOpen) {
            pcKeyboardOpen = false
            morphImeMode = MorphImeMode.None
            directImeView?.hideKeyboard()
            focusManager.clearFocus()
            keyboardController?.hide()
            releaseAllModifiers()
        }
    }

    // If the user dismisses the Android System IME using its own hide key while in Direct or Draft mode,
    // reset morphImeMode cleanly while keeping the Morph Bar open.
    LaunchedEffect(imeShown, imeTargetVisible, inputBarOpen, morphImeMode, hasHardwareKeyboard, draftTapNonce) {
        if (!inputBarOpen || morphImeMode == MorphImeMode.None || hasHardwareKeyboard) return@LaunchedEffect
        if (imeShown || imeTargetVisible) {
            imeEverShownForBar = true
        }
        if (imeEverShownForBar && !imeTargetVisible) {
            delay(320L)
            if (inputBarOpen && morphImeMode != MorphImeMode.None && !imeTargetVisible) {
                morphImeMode = MorphImeMode.None
                directImeView?.hideKeyboard()
                focusManager.clearFocus()
            }
        }
    }

    // Back closes one layer at a time: Direct/Draft IME -> PC Full Keyboard -> morph back to capsule.
    BackHandler(enabled = inputBarOpen && !menuExpanded) {
        when {
            morphImeMode != MorphImeMode.None -> {
                morphImeMode = MorphImeMode.None
                directImeView?.hideKeyboard()
                focusManager.clearFocus()
                keyboardController?.hide()
            }
            pcKeyboardOpen -> pcKeyboardOpen = false
            else -> {
                inputBarOpen = false
                directImeView?.hideKeyboard()
                focusManager.clearFocus()
                keyboardController?.hide()
            }
        }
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

    val capsuleAlpha by animateFloatAsState(
        targetValue = if (capsuleDimmed && !menuExpanded && !inputBarOpen) 0.62f else 1f,
        animationSpec = tween(220),
        label = "capsuleAlpha",
    )
    // Keep capsule size steady between active & dimmed states to avoid jarring layout jitter.
    val capsuleGrow = 1f
    fun grow(small: Float, big: Float) = small + (big - small) * capsuleGrow

    var pcKbHeightPx by remember { mutableIntStateOf(0) }
    var morphBarHeightPx by remember { mutableIntStateOf(0) }

    // Unified viewport lift for both System IME (Direct mode) and built-in PC Full Keyboard:
    // - Draft box typing does not violently jump the remote desktop.
    // - Only lifts when the focused cursor is actually covered by the bottom keyboard.
    // - Caps lift at 38% of viewport height and accounts for the top MorphKeyBar height.
    val liftMarginPx = with(density) { 20.dp.toPx() }
    // Only lift for System IME in Direct mode (never in Draft or during IME dismiss when mode is None).
    val shouldLiftForIme = imeVisible && morphImeMode == MorphImeMode.Direct
    val coveredPx = maxOf(
        if (shouldLiftForIme) imeBottomPx else 0,
        if (pcKeyboardOpen) pcKbHeightPx else 0,
    )
    val topCoveredPx = if (inputBarOpen) morphBarHeightPx else 0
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
                val maxLiftPx = (ch * 0.38f).coerceAtMost(coveredPx.toFloat())
                when {
                    curScreen == null -> 0f
                    curScreen.y > visibleBottom -> -(curScreen.y - visibleBottom).coerceAtMost(maxLiftPx)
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
    val currentOnMouseButton by rememberUpdatedState { btn: Int, down: Boolean ->
        if (down) modMachine.promoteHeldModifiersForChord()
        onMouseButton(btn, down)
    }
    val currentOnPen by rememberUpdatedState(onPen)
    val currentOnWheel by rememberUpdatedState { delta: Int, horizontal: Boolean ->
        modMachine.promoteHeldModifiersForChord()
        onWheel(delta, horizontal)
    }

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

    fun applyLocalPan(dx: Float, dy: Float) {
        if (zoomScale <= 1.02f) return
        userAdjustedViewport = true
        val (cxPan, cyPan) = liveClampPan(panX + dx, panY + dy, zoomScale)
        panX = cxPan
        panY = cyPan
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

    LaunchedEffect(state.remoteRelativeMouse, externalMouseActive, gameMouseAvailable, menuExpanded, gameMouse?.granted) {
        gameMouse?.syncRemote(
            root = hostComposeView,
            remoteActive = state.remoteRelativeMouse,
            externalMouseActive = externalMouseActive,
            available = gameMouseAvailable && !menuExpanded,
        )
    }
    val mouseCursor = gameMouseCursor(gameMouse?.armed == true, state.remoteRelativeMouse,
        gameMouse?.absoluteFallback == true, state.cursorVisible)
    val hiddenMousePointerIcon = remember(context) {
        val nativeIcon = runCatching {
            val emptyBmp = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
            AndroidPointerIcon.create(emptyBmp, 0f, 0f)
        }.getOrElse {
            AndroidPointerIcon.getSystemIcon(context, AndroidPointerIcon.TYPE_NULL)
        }
        PointerIcon(nativeIcon)
    }

    DisposableEffect(externalMouseState) {
        onDispose {
            externalMouseState.releaseAll(currentOnMouseButton)
        }
    }

    fun Modifier.externalMousePointerInput(): Modifier = this.pointerInput(externalMouseState) {
        awaitPointerEventScope {
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val mouseChange = event.changes.firstOrNull { it.type == PointerType.Mouse } ?: continue
                // Ordinary events still belong to this handler until the OS grants capture.
                if (gameMouse?.granted == true) continue
                val now = SystemClock.uptimeMillis()
                val buttons = ExternalMouseButtons.fromFlags(
                    primary = event.buttons.isPrimaryPressed,
                    secondary = event.buttons.isSecondaryPressed,
                    tertiary = event.buttons.isTertiaryPressed,
                    back = event.buttons.isBackPressed,
                    forward = event.buttons.isForwardPressed,
                )

                fun moveMouseTo(pos: Offset) {
                    liveMapToStream(pos)?.let { (nx, ny) ->
                        cursorNormX = nx
                        cursorNormY = ny
                        lastTapNormX = nx
                        lastTapNormY = ny
                        currentOnMouseMove(nx, ny)
                    }
                }

                when (event.type) {
                    PointerEventType.Enter, PointerEventType.Move -> {
                        if (!externalMouseActive) externalMouseActive = true
                        moveMouseTo(mouseChange.position)
                        externalMouseState.onMove(
                            pressed = mouseChange.pressed,
                            buttons = buttons,
                            nowMs = now,
                            sendMouseButton = currentOnMouseButton,
                        )
                        if (mouseChange.pressed) {
                            event.changes.forEach { it.consume() }
                            edgeAutoPan(mouseChange.position)
                        }
                    }
                    PointerEventType.Exit -> {
                        externalMouseActive = false
                    }
                    PointerEventType.Press -> {
                        externalMouseActive = true
                        event.changes.forEach { it.consume() }
                        capsuleDimmed = true
                        if (morphImeMode == MorphImeMode.Draft) {
                            morphImeMode = MorphImeMode.None
                            focusManager.clearFocus()
                            keyboardController?.hide()
                        }
                        userAdjustedViewport = true
                        if (currentMenuExpanded) {
                            currentOnMenuExpandedChange(false)
                            continue
                        }
                        moveMouseTo(mouseChange.position)
                        externalMouseState.onPress(
                            buttons = buttons,
                            nowMs = now,
                            sendMouseButton = currentOnMouseButton,
                        )
                    }
                    PointerEventType.Release -> {
                        event.changes.forEach { it.consume() }
                        moveMouseTo(mouseChange.position)
                        val stillPressed = event.changes.any { it.type == PointerType.Mouse && it.pressed }
                        externalMouseState.onRelease(
                            stillPressed = stillPressed,
                            buttons = buttons,
                            nowMs = now,
                            sendMouseButton = currentOnMouseButton,
                        )
                        if (!stillPressed) {
                            releaseArmedModifiers()
                        }
                    }
                    else -> {}
                }
            }
        }
    }

    fun Modifier.trackpadGestureInput(
        allowDirectMultiTouch: Boolean,
    ): Modifier = this.pointerInput(allowDirectMultiTouch) {
        val touchSlop = viewConfiguration.touchSlop
        val dragMicroSlopPx = with(density) { 6.dp.toPx() }
        var pendingTapJob: Job? = null
        var directEdgeJob: Job? = null
        var directEdgeDragPos = Offset.Zero

        fun moveDirectMouseTo(pos: Offset) {
            liveMapToStream(pos)?.let { (x, y) ->
                lastTapNormX = x
                lastTapNormY = y
                currentOnMouseMove(x, y)
            }
        }

        fun syncDirectEdgeAutoPan() {
            if (computeEdgeAutoPanTarget(directEdgeDragPos) != null) {
                if (directEdgeJob?.isActive != true) {
                    directEdgeJob = scope.launch {
                        while (true) {
                            delay(16L)
                            if (edgeAutoPan(directEdgeDragPos)) moveDirectMouseTo(directEdgeDragPos) else break
                        }
                    }
                }
            } else {
                directEdgeJob?.cancel()
                directEdgeJob = null
            }
        }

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
                override fun onTwoFingerScrollFling(vxUnitsPerSec: Float, vyUnitsPerSec: Float) {
                    startScrollFling(vxUnitsPerSec, vyUnitsPerSec)
                }
                override fun onTapDragArmedHaptic() {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                }
                override fun onLongPressRightBuzz() {
                    cancelLongPressRing()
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

        val directCtrl = DirectGestureController(
            touchSlop = touchSlop,
            pinchSlopPx = pinchSlopPx,
            densityScale = density.density,
            callbacks = object : DirectCallbacks {
                override fun onMouseTo(pos: Offset) = moveDirectMouseTo(pos)
                override fun sendMouseButton(button: Int, down: Boolean) {
                    currentOnMouseButton(button, down)
                }
                override fun onLocalPan(dx: Float, dy: Float) {
                    applyLocalPan(dx, dy)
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
                override fun onTwoFingerScrollFling(vxUnitsPerSec: Float, vyUnitsPerSec: Float) {
                    startScrollFling(vxUnitsPerSec, vyUnitsPerSec)
                }
                override fun onHoldArmed(pos: Offset) {
                    cancelLongPressRing()
                    directHoldArmedPos = pos
                }
                override fun onHoldCleared() {
                    directHoldArmedPos = null
                }
                override fun onDragHaptic() {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                }
                override fun onDragStarted(pos: Offset) {
                    directEdgeDragPos = pos
                    directDragPos = pos
                    syncDirectEdgeAutoPan()
                }
                override fun onDragMoved(pos: Offset) {
                    directEdgeDragPos = pos
                    directDragPos = pos
                    syncDirectEdgeAutoPan()
                }
                override fun onDragEnded() {
                    directEdgeJob?.cancel()
                    directEdgeJob = null
                    directDragPos = null
                }
                override fun onHoldBuzz() {
                    cancelLongPressRing()
                    holdBuzz()
                }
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

        try {
            awaitEachGesture {
                val firstDown = awaitFirstDown(requireUnconsumed = false)
                if (firstDown.type == PointerType.Mouse || (allowDirectMultiTouch && firstDown.type == PointerType.Touch &&
                    currentState.nativeMultiTouch && currentState.hostSupportsMultiTouch && currentState.touchMode == TouchMode.Direct &&
                    currentState.sessionPhase == SessionPhase.Connected && !currentMenuExpanded)) {
                    return@awaitEachGesture
                }
                firstDown.consume()
                cancelScrollFling()
                cancelLongPressRing()
                directHoldArmedPos = null
                // Touching the picture puts the capsule away at once (small + faded),
                // and immediately blurs the Morph Bar Draft box so dual-focus can never occur.
                // (Direct IME mode stays open so tapping remote PC text boxes works seamlessly.)
                capsuleDimmed = true
                if (morphImeMode == MorphImeMode.Draft) {
                    morphImeMode = MorphImeMode.None
                    focusManager.clearFocus()
                    keyboardController?.hide()
                }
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

                // 2. Direct Touch Mode (unified across all zoom levels):
                //    1-finger tap = immediate left-click, 1-finger swipe = pan canvas,
                //    1-finger hold (250ms) -> lift (<18dp) = right-click, drag (>=18dp) = left-drag / text select.
                val useDirect = allowDirectMultiTouch && currentState.touchMode == TouchMode.Direct

                if (useDirect) {
                    trackpadCtrl.flushPendingTap()
                    directCtrl.onFirstDown(firstDown.position, SystemClock.uptimeMillis())
                    if (directCtrl.mode == DirectGesture.Pending) {
                        startLongPressRing(firstDown.position, DIRECT_LONG_PRESS_MS)
                    }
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
                            val done = directCtrl.onPointerUpdate(pressed, SystemClock.uptimeMillis())
                            if (directCtrl.mode != DirectGesture.Pending) {
                                cancelLongPressRing()
                            }
                            if (done) {
                                break
                            }
                        }
                    } finally {
                        cancelLongPressRing()
                        directEdgeJob?.cancel()
                        directEdgeJob = null
                        directHoldArmedPos = null
                        directDragPos = null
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
                if (trackpadCtrl.mode == PadGesture.Pending) {
                    liveStreamToScreen(cursorNormX, cursorNormY)?.let {
                        startLongPressRing(it, GESTURE_LONG_PRESS_MS)
                    }
                }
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
                        val done = trackpadCtrl.onPointerUpdate(pressed, SystemClock.uptimeMillis())
                        if (trackpadCtrl.mode != PadGesture.Pending) {
                            cancelLongPressRing()
                        }
                        if (done) {
                            break
                        }
                    }
                } finally {
                    cancelLongPressRing()
                    trackpadCtrl.onGestureFinally()
                }
            }
        } finally {
            cancelLongPressRing()
            cancelScrollFling()
            directHoldArmedPos = null
            directDragPos = null
            trackpadCtrl.cancelPendingTap()
        }
    }

    @Composable
    fun CursorOverlay() {
        if (mouseCursor != GameMouseCursor.SESSION) return
        val showLocalCursor = state.touchMode == TouchMode.Trackpad || externalMouseActive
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
        val showOverlay by remember {
            derivedStateOf {
                (tapPos != null && rippleProgress.value < 1f) ||
                    (longPressAnchor != null && longPressProgress.value > 0f) ||
                    directHoldArmedPos != null ||
                    directDragPos != null
            }
        }
        if (!showOverlay) return
        Canvas(modifier = Modifier.fillMaxSize()) {
            val rPos = tapPos
            val rp = rippleProgress.value
            if (rPos != null && rp < 1f) {
                val radius = (6.dp + 16.dp * rp).toPx()
                val alpha = (1f - rp).coerceIn(0f, 1f)
                drawCircle(
                    color = (if (tapIsRight) Color(0xFFFFD60A) else Color.White).copy(alpha = alpha * 0.72f),
                    radius = radius,
                    center = rPos,
                    style = Stroke(width = 1.75.dp.toPx()),
                )
            }
            val lpPos = longPressAnchor
            val lp = longPressProgress.value
            if (lpPos != null && lp > 0f) {
                val ringR = 20.dp.toPx()
                val topLeft = Offset(lpPos.x - ringR, lpPos.y - ringR)
                val arcSize = Size(ringR * 2f, ringR * 2f)
                drawCircle(
                    color = Color(0xFFFFD60A).copy(alpha = 0.22f),
                    radius = ringR,
                    center = lpPos,
                    style = Stroke(width = 2.5.dp.toPx()),
                )
                drawArc(
                    color = Color(0xFFFFD60A).copy(alpha = 0.9f),
                    startAngle = -90f,
                    sweepAngle = 360f * lp.coerceIn(0f, 1f),
                    useCenter = false,
                    topLeft = topLeft,
                    size = arcSize,
                    style = Stroke(width = 2.75.dp.toPx(), cap = StrokeCap.Round),
                )
            }
            val armedPos = directHoldArmedPos
            if (armedPos != null && directDragPos == null) {
                val ringR = 20.dp.toPx()
                drawCircle(
                    color = Color(0xFFFFD60A).copy(alpha = 0.95f),
                    radius = ringR,
                    center = armedPos,
                    style = Stroke(width = 2.5.dp.toPx()),
                )
            }
            val dPos = directDragPos
            if (dPos != null) {
                val ringR = 14.dp.toPx()
                drawCircle(
                    color = Color(0xFF4DA3FF).copy(alpha = 0.24f),
                    radius = ringR,
                    center = dPos,
                )
                drawCircle(
                    color = Color(0xFF4DA3FF).copy(alpha = 0.92f),
                    radius = ringR,
                    center = dPos,
                    style = Stroke(width = 2.dp.toPx()),
                )
            }
        }
    }

    var rootSizePx by remember { mutableStateOf(IntSize.Zero) }
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
            .onSizeChanged { rootSizePx = it },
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
                hideSystemPointer = true,
                modifier = Modifier.fillMaxSize(),
            )
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .pointerHoverIcon(if (mouseCursor == GameMouseCursor.NATIVE) PointerIcon.Default else hiddenMousePointerIcon,
                        overrideDescendants = true)
                    .externalMousePointerInput()
                    .then(if (nativeInteractive) Modifier.pointerInteropFilter { ev ->
                        nativeInput.motion(ev, ::liveMapToStream)
                    } else Modifier)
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
                    if (state.hostMac) {
                        MacNoDisplayHintContent(compact = false)
                    } else {
                        NoDisplayHintContent(
                            vdriverStatus = state.vdriverStatus,
                            vdriverError = state.vdriverError,
                            compact = false,
                            onInstallDriver = onInstallVirtualDisplayDriver,
                            onOpenCreate = onOpenCreateVirtualDisplay,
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

        if (gameMouse?.armed == true) {
            Text(
                text = if (gameMouse.granted) {
                    if (s.isEn) "Release mouse · Esc" else "释放鼠标 · Esc"
                } else if (s.isEn) "Cancel capture" else "取消捕获",
                color = Color.White,
                modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(8.dp)
                    .clip(RoundedCornerShape(16.dp)).background(Color.Black.copy(alpha = 0.65f))
                    .clickable { gameMouse.releaseByUser() }.padding(horizontal = 16.dp, vertical = 10.dp),
            )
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

        // V2 Fluid Draggable Liquid Glass Capsule:
        // Drag immediately via the 6-dot grip or Orb (> 8dp slop), or long-press (320ms) anywhere
        // on the capsule body; tracks finger 1:1 in root coordinates at 120Hz with zero jitter;
        // snaps magnetically to all 4 edges with a smooth spring settle;
        // double-tap the 6-dot grip to cycle Horizontal -> Vertical -> Orb.
        val capCfg = LocalConfiguration.current
        val capLandscape = capCfg.orientation == Configuration.ORIENTATION_LANDSCAPE
        var capState by remember(capLandscape) {
            mutableStateOf(CapsuleLayoutStore.load(context, capLandscape))
        }
        fun updateCapState(next: CapsuleLayoutState) {
            val clamped = next.copy(
                nx = next.nx.coerceIn(0f, 1f),
                ny = next.ny.coerceIn(0f, 1f),
            )
            capState = clamped
            CapsuleLayoutStore.save(context, capLandscape, clamped)
        }
        var capMeasured by remember { mutableStateOf(IntSize.Zero) }
        var capCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }
        var capDragging by remember { mutableStateOf(false) }
        var capDragPos by remember { mutableStateOf(Offset.Zero) }
        var capDragFingerRoot by remember { mutableStateOf(Offset.Zero) }
        var capDragStartFingerRoot by remember { mutableStateOf(Offset.Zero) }
        var capDragStartTopLeft by remember { mutableStateOf(Offset.Zero) }
        var capSnapEdge by remember { mutableStateOf<CapsuleSnapEdge?>(null) }

        val fallbackScreenW = with(density) { capCfg.screenWidthDp.dp.toPx() }
        val fallbackScreenH = with(density) { capCfg.screenHeightDp.dp.toPx() }
        val screenW = (if (rootSizePx.width > 0) rootSizePx.width.toFloat() else fallbackScreenW).coerceAtLeast(1f)
        val screenH = (if (rootSizePx.height > 0) rootSizePx.height.toFloat() else fallbackScreenH).coerceAtLeast(1f)
        val edgePadPx = with(density) { 2.dp.toPx() }
        val topSafePx = with(density) { (if (capLandscape) 3.dp else 28.dp).toPx() }
        val bottomSafePx = with(density) { 4.dp.toPx() }
        val topBottomBandPx = with(density) { 22.dp.toPx() }
        val topBottomCapProximityPx = with(density) { 10.dp.toPx() }
        val sideVerticalGuardPx = with(density) { 36.dp.toPx() }
        val sideFingerThresholdPx = with(density) { 48.dp.toPx() }
        val sideCapProximityPx = with(density) { 14.dp.toPx() }
        val capDragSlopPx = with(density) { 8.dp.toPx() }

        val capW = capMeasured.width.toFloat().coerceAtLeast(with(density) { 42.dp.toPx() })
        val isLandCap = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
        val capH = capMeasured.height.toFloat().coerceAtLeast(with(density) { (if (isLandCap) 34.dp else 38.dp).toPx() })
        val maxCapX = (screenW - capW - edgePadPx).coerceAtLeast(edgePadPx)
        val maxCapY = (screenH - capH - bottomSafePx).coerceAtLeast(topSafePx)
        val baseCapX = (capState.nx * screenW - capW / 2f).coerceIn(edgePadPx, maxCapX)
        val baseCapY = (capState.ny * screenH - capH / 2f).coerceIn(topSafePx, maxCapY)

        val settledCapX by animateFloatAsState(
            targetValue = if (capDragging) capDragPos.x else baseCapX,
            animationSpec = if (capDragging) {
                snap()
            } else {
                spring(
                    dampingRatio = Spring.DampingRatioNoBouncy,
                    stiffness = Spring.StiffnessMediumLow,
                )
            },
            label = "capSettleX",
        )
        val settledCapY by animateFloatAsState(
            targetValue = if (capDragging) capDragPos.y else baseCapY,
            animationSpec = if (capDragging) {
                snap()
            } else {
                spring(
                    dampingRatio = Spring.DampingRatioNoBouncy,
                    stiffness = Spring.StiffnessMediumLow,
                )
            },
            label = "capSettleY",
        )
        val curCapX = if (capDragging) capDragPos.x else settledCapX
        val curCapY = if (capDragging) capDragPos.y else settledCapY

        val latestCapState by rememberUpdatedState(capState)
        val latestIsLandscape by rememberUpdatedState(capLandscape)
        val latestScreenW by rememberUpdatedState(screenW)
        val latestScreenH by rememberUpdatedState(screenH)
        val latestCapW by rememberUpdatedState(capW)
        val latestCapH by rememberUpdatedState(capH)
        val latestMaxCapX by rememberUpdatedState(maxCapX)
        val latestMaxCapY by rememberUpdatedState(maxCapY)
        val latestTopSafePx by rememberUpdatedState(topSafePx)
        val latestCurCapX by rememberUpdatedState(curCapX)
        val latestCurCapY by rememberUpdatedState(curCapY)
        val latestCapDragging by rememberUpdatedState(capDragging)
        val latestUpdateCapState by rememberUpdatedState<(CapsuleLayoutState) -> Unit> { updateCapState(it) }

        fun detectSnapEdge(fingerX: Float, fingerY: Float, capX: Float, capY: Float): CapsuleSnapEdge? {
            val sw = latestScreenW
            val sh = latestScreenH
            val cw = latestCapW
            val ch = latestCapH
            val topSafe = latestTopSafePx
            // Check Top & Bottom first when clearly at top/bottom bezel.
            if (fingerY <= topSafe + topBottomBandPx || capY <= topSafe + topBottomCapProximityPx) {
                return CapsuleSnapEdge.Top
            }
            if (fingerY >= sh - bottomSafePx - topBottomBandPx || (capY + ch) >= sh - bottomSafePx - topBottomCapProximityPx) {
                return CapsuleSnapEdge.Bottom
            }
            // Snap Left/Right as soon as EITHER the capsule's own edge hits the side bezel OR the finger nears the bezel.
            if (fingerY > topSafe + sideVerticalGuardPx && fingerY < sh - bottomSafePx - sideVerticalGuardPx) {
                if (capX <= edgePadPx + sideCapProximityPx || fingerX <= sideFingerThresholdPx) return CapsuleSnapEdge.Left
                if ((capX + cw) >= sw - edgePadPx - sideCapProximityPx || fingerX >= sw - sideFingerThresholdPx) return CapsuleSnapEdge.Right
            }
            return null
        }

        fun beginCapDrag(fingerRoot: Offset) {
            lastCapsuleTouchMs = System.currentTimeMillis()
            val startTopLeft = Offset(
                latestCurCapX.coerceIn(edgePadPx, latestMaxCapX),
                latestCurCapY.coerceIn(latestTopSafePx, latestMaxCapY),
            )
            capDragStartFingerRoot = fingerRoot
            capDragFingerRoot = fingerRoot
            capDragStartTopLeft = startTopLeft
            capDragPos = startTopLeft
            capDragging = true
            capSnapEdge = null
            VirtualGamepadHaptics.playKeyHaptic(
                context = context,
                role = HapticRole.SHOULDER,
                strength = 0.7f,
                style = HapticStyle.CRISP,
                preview = true,
            )
        }

        fun updateCapDrag(fingerRoot: Offset) {
            capDragFingerRoot = fingerRoot
            val nxPx = (capDragStartTopLeft.x + (fingerRoot.x - capDragStartFingerRoot.x))
                .coerceIn(edgePadPx, latestMaxCapX)
            val nyPx = (capDragStartTopLeft.y + (fingerRoot.y - capDragStartFingerRoot.y))
                .coerceIn(latestTopSafePx, latestMaxCapY)
            capDragPos = Offset(nxPx, nyPx)
            capSnapEdge = detectSnapEdge(fingerRoot.x, fingerRoot.y, nxPx, nyPx)
        }

        fun endCapDrag() {
            if (!capDragging) return
            val finalX = capDragPos.x.coerceIn(edgePadPx, latestMaxCapX)
            val finalY = capDragPos.y.coerceIn(latestTopSafePx, latestMaxCapY)
            val sw = latestScreenW
            val sh = latestScreenH
            val cw = latestCapW
            val ch = latestCapH
            val edge = detectSnapEdge(capDragFingerRoot.x, capDragFingerRoot.y, finalX, finalY)
            val prev = latestCapState
            val nextState = when (edge) {
                CapsuleSnapEdge.Left -> {
                    prev.copy(nx = 0f, ny = (finalY + ch / 2f) / sh, shape = CapsuleShape.Vertical)
                }
                CapsuleSnapEdge.Right -> {
                    prev.copy(nx = 1f, ny = (finalY + ch / 2f) / sh, shape = CapsuleShape.Vertical)
                }
                CapsuleSnapEdge.Top -> {
                    prev.copy(
                        nx = (finalX + cw / 2f) / sw,
                        ny = 0f,
                        shape = CapsuleShape.Horizontal,
                    )
                }
                CapsuleSnapEdge.Bottom -> {
                    prev.copy(nx = (finalX + cw / 2f) / sw, ny = 1f, shape = CapsuleShape.Horizontal)
                }
                null -> prev.copy(
                    nx = (finalX + cw / 2f) / sw,
                    ny = (finalY + ch / 2f) / sh,
                )
            }
            capDragging = false
            capSnapEdge = null
            latestUpdateCapState(nextState)
        }

        // Apple Liquid Glass bezel dock preview: sleek translucent frosted-glass hairline that follows
        // the exact release position along the target bezel (128dp × 3.5dp, soft specular glass rim).
        if (capDragging && capSnapEdge != null) {
            val glassFillH = Brush.horizontalGradient(
                listOf(Color(0x28FFFFFF), Color(0x70FFFFFF), Color(0x28FFFFFF)),
            )
            val glassFillV = Brush.verticalGradient(
                listOf(Color(0x28FFFFFF), Color(0x70FFFFFF), Color(0x28FFFFFF)),
            )
            val glassRim = Color(0x80FFFFFF)
            val glassBacking = Color(0x3D1C1C1E)
            val edgeShape = RoundedCornerShape(999.dp)
            val guideLenDp = 128.dp
            val guideThickDp = 3.5.dp
            val guideLenPx = with(density) { guideLenDp.toPx() }
            val guidePadPx = with(density) { 3.dp.toPx() }
            val guideX = (capDragPos.x + capW / 2f - guideLenPx / 2f)
                .coerceIn(edgePadPx, (screenW - guideLenPx - edgePadPx).coerceAtLeast(edgePadPx))
            val guideY = (capDragPos.y + capH / 2f - guideLenPx / 2f)
                .coerceIn(topSafePx, (screenH - guideLenPx - bottomSafePx).coerceAtLeast(topSafePx))
            when (capSnapEdge) {
                CapsuleSnapEdge.Left -> Box(
                    modifier = Modifier
                        .offset { IntOffset(guidePadPx.roundToInt(), guideY.roundToInt()) }
                        .width(guideThickDp)
                        .height(guideLenDp)
                        .clip(edgeShape)
                        .background(glassBacking)
                        .background(glassFillV)
                        .border(0.5.dp, glassRim, edgeShape),
                )
                CapsuleSnapEdge.Right -> Box(
                    modifier = Modifier
                        .offset {
                            IntOffset(
                                (screenW - with(density) { guideThickDp.toPx() } - guidePadPx).roundToInt(),
                                guideY.roundToInt(),
                            )
                        }
                        .width(guideThickDp)
                        .height(guideLenDp)
                        .clip(edgeShape)
                        .background(glassBacking)
                        .background(glassFillV)
                        .border(0.5.dp, glassRim, edgeShape),
                )
                CapsuleSnapEdge.Top -> Box(
                    modifier = Modifier
                        .offset { IntOffset(guideX.roundToInt(), guidePadPx.roundToInt()) }
                        .width(guideLenDp)
                        .height(guideThickDp)
                        .clip(edgeShape)
                        .background(glassBacking)
                        .background(glassFillH)
                        .border(0.5.dp, glassRim, edgeShape),
                )
                CapsuleSnapEdge.Bottom -> Box(
                    modifier = Modifier
                        .offset {
                            IntOffset(
                                guideX.roundToInt(),
                                (screenH - with(density) { guideThickDp.toPx() } - guidePadPx).roundToInt(),
                            )
                        }
                        .width(guideLenDp)
                        .height(guideThickDp)
                        .clip(edgeShape)
                        .background(glassBacking)
                        .background(glassFillH)
                        .border(0.5.dp, glassRim, edgeShape),
                )
                null -> Unit
            }
        }

        // Long-press (260ms) anywhere on the capsule body initiates zero-jitter root-coord drag
        // via PointerEventPass.Initial so child liquidPress buttons never block it, and consumes
        // all subsequent events once active so button onClick never fires on release.
        val capsuleLongPressDragModifier = Modifier.pointerInput(Unit) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val startCoords = capCoords?.takeIf { it.isAttached } ?: return@awaitEachGesture
                val downRoot = startCoords.localToRoot(down.position)
                var lastRoot = downRoot
                val pointerId = down.id

                val abortedEarly = withTimeoutOrNull(260L) {
                    while (true) {
                        val ev = awaitPointerEvent(PointerEventPass.Initial)
                        val ch = ev.changes.firstOrNull { it.id == pointerId } ?: return@withTimeoutOrNull true
                        if (!ch.pressed || latestCapDragging) return@withTimeoutOrNull true
                        val curCoords = capCoords?.takeIf { it.isAttached } ?: return@withTimeoutOrNull true
                        lastRoot = curCoords.localToRoot(ch.position)
                        if ((lastRoot - downRoot).getDistance() > capDragSlopPx) {
                            return@withTimeoutOrNull true
                        }
                    }
                    @Suppress("UNREACHABLE_CODE")
                    true
                } ?: false

                if (abortedEarly || latestCapDragging) return@awaitEachGesture

                beginCapDrag(lastRoot)
                try {
                    while (true) {
                        val ev = awaitPointerEvent(PointerEventPass.Initial)
                        val ch = ev.changes.firstOrNull { it.id == pointerId } ?: break
                        ch.consume()
                        if (!ch.pressed) break
                        val curCoords = capCoords?.takeIf { it.isAttached } ?: continue
                        updateCapDrag(curCoords.localToRoot(ch.position))
                    }
                } finally {
                    endCapDrag()
                }
            }
        }

        val isVertCap = capState.shape == CapsuleShape.Vertical
        var edgeAutoHide by remember(context) {
            mutableStateOf(CapsuleLayoutStore.isEdgeAutoHide(context))
        }
        val dockedEdge = when {
            isVertCap && capState.nx <= 0.12f -> CapsuleSnapEdge.Left
            isVertCap && capState.nx >= 0.88f -> CapsuleSnapEdge.Right
            capState.ny <= 0.12f -> CapsuleSnapEdge.Top
            capState.ny >= 0.88f -> CapsuleSnapEdge.Bottom
            else -> null
        }
        val isCollapsedEdgePill = edgeAutoHide &&
            dockedEdge != null &&
            capsuleDimmed &&
            !capDragging &&
            !menuExpanded &&
            !inputBarOpen

        var lastDockedEdge by remember { mutableStateOf(CapsuleSnapEdge.Top) }
        if (dockedEdge != null) lastDockedEdge = dockedEdge

        // Apple-grade directional spring transitions anchored to the docked screen bezel:
        // Expanding springs fluidly out of the edge; collapsing tucks smoothly back into the bezel.
        val activeEdge = lastDockedEdge
        val capExpandSpring = spring<IntOffset>(dampingRatio = 0.76f, stiffness = 420f)
        val capCollapseSpring = spring<IntOffset>(dampingRatio = 0.92f, stiffness = 460f)
        val capScaleExpand = spring<Float>(dampingRatio = 0.76f, stiffness = 420f)
        val capScaleCollapse = spring<Float>(dampingRatio = 0.92f, stiffness = 460f)
        val capOrigin = when (activeEdge) {
            CapsuleSnapEdge.Top -> TransformOrigin(0.5f, 0f)
            CapsuleSnapEdge.Bottom -> TransformOrigin(0.5f, 1f)
            CapsuleSnapEdge.Left -> TransformOrigin(0f, 0.5f)
            CapsuleSnapEdge.Right -> TransformOrigin(1f, 0.5f)
        }
        val capEnter = fadeIn(tween(180)) +
            scaleIn(animationSpec = capScaleExpand, initialScale = 0.72f, transformOrigin = capOrigin) +
            when (activeEdge) {
                CapsuleSnapEdge.Top -> slideInVertically(animationSpec = capExpandSpring) { -it }
                CapsuleSnapEdge.Bottom -> slideInVertically(animationSpec = capExpandSpring) { it }
                CapsuleSnapEdge.Left -> slideInHorizontally(animationSpec = capExpandSpring) { -it }
                CapsuleSnapEdge.Right -> slideInHorizontally(animationSpec = capExpandSpring) { it }
            }
        val capExit = fadeOut(tween(180)) +
            scaleOut(animationSpec = capScaleCollapse, targetScale = 0.72f, transformOrigin = capOrigin) +
            when (activeEdge) {
                CapsuleSnapEdge.Top -> slideOutVertically(animationSpec = capCollapseSpring) { -it }
                CapsuleSnapEdge.Bottom -> slideOutVertically(animationSpec = capCollapseSpring) { it }
                CapsuleSnapEdge.Left -> slideOutHorizontally(animationSpec = capCollapseSpring) { -it }
                CapsuleSnapEdge.Right -> slideOutHorizontally(animationSpec = capCollapseSpring) { it }
            }

        val tabSlideSpring = spring<IntOffset>(dampingRatio = 0.84f, stiffness = 480f)
        val tabEnter = fadeIn(tween(220, delayMillis = 90)) +
            scaleIn(animationSpec = spring(dampingRatio = 0.84f, stiffness = 480f), initialScale = 0.65f, transformOrigin = capOrigin) +
            when (activeEdge) {
                CapsuleSnapEdge.Top -> slideInVertically(animationSpec = tabSlideSpring) { -it }
                CapsuleSnapEdge.Bottom -> slideInVertically(animationSpec = tabSlideSpring) { it }
                CapsuleSnapEdge.Left -> slideInHorizontally(animationSpec = tabSlideSpring) { -it }
                CapsuleSnapEdge.Right -> slideInHorizontally(animationSpec = tabSlideSpring) { it }
            }
        val tabExit = fadeOut(tween(100)) +
            scaleOut(animationSpec = tween(120), targetScale = 0.65f, transformOrigin = capOrigin) +
            when (activeEdge) {
                CapsuleSnapEdge.Top -> slideOutVertically(animationSpec = tween(120)) { -it }
                CapsuleSnapEdge.Bottom -> slideOutVertically(animationSpec = tween(120)) { it }
                CapsuleSnapEdge.Left -> slideOutHorizontally(animationSpec = tween(120)) { -it }
                CapsuleSnapEdge.Right -> slideOutHorizontally(animationSpec = tween(120)) { it }
            }

        val isVertPill = activeEdge == CapsuleSnapEdge.Left || activeEdge == CapsuleSnapEdge.Right
        val hitW = if (isVertPill) 36.dp else 104.dp
        val hitH = if (isVertPill) 104.dp else 36.dp
        val hitWPx = with(density) { hitW.toPx() }
        val hitHPx = with(density) { hitH.toPx() }
        val pillX = when (activeEdge) {
            CapsuleSnapEdge.Left -> 0f
            CapsuleSnapEdge.Right -> (screenW - hitWPx).coerceAtLeast(0f)
            CapsuleSnapEdge.Top, CapsuleSnapEdge.Bottom ->
                (capState.nx * screenW - hitWPx / 2f).coerceIn(edgePadPx, (screenW - hitWPx - edgePadPx).coerceAtLeast(edgePadPx))
        }
        val pillY = when (activeEdge) {
            CapsuleSnapEdge.Top -> 0f
            CapsuleSnapEdge.Bottom -> (screenH - hitHPx).coerceAtLeast(0f)
            CapsuleSnapEdge.Left, CapsuleSnapEdge.Right ->
                (capState.ny * screenH - hitHPx / 2f).coerceIn(topSafePx, (screenH - hitHPx - bottomSafePx).coerceAtLeast(topSafePx))
        }
        val pillAlign = when (activeEdge) {
            CapsuleSnapEdge.Left -> Alignment.CenterStart
            CapsuleSnapEdge.Right -> Alignment.CenterEnd
            CapsuleSnapEdge.Top -> Alignment.TopCenter
            CapsuleSnapEdge.Bottom -> Alignment.BottomCenter
        }
        val tabShape = when (activeEdge) {
            CapsuleSnapEdge.Top -> RoundedCornerShape(topStart = 0.dp, topEnd = 0.dp, bottomStart = 6.dp, bottomEnd = 6.dp)
            CapsuleSnapEdge.Bottom -> RoundedCornerShape(topStart = 6.dp, topEnd = 6.dp, bottomStart = 0.dp, bottomEnd = 0.dp)
            CapsuleSnapEdge.Left -> RoundedCornerShape(topStart = 0.dp, bottomStart = 0.dp, topEnd = 6.dp, bottomEnd = 6.dp)
            CapsuleSnapEdge.Right -> RoundedCornerShape(topStart = 6.dp, bottomStart = 6.dp, topEnd = 0.dp, bottomEnd = 0.dp)
        }

        val previewMorphBar = menuExpanded && menuPage == ControlCenterPage.KeyboardShortcuts

        // Flush Bezel Edge Tab (slides smoothly out of the bezel as the full capsule tucks away)
        AnimatedVisibility(
            visible = isCollapsedEdgePill && !inputBarOpen && !previewMorphBar,
            enter = tabEnter,
            exit = tabExit,
            modifier = Modifier.offset { IntOffset(pillX.roundToInt(), pillY.roundToInt()) },
        ) {
            var tabDimmed by remember { mutableStateOf(false) }
            LaunchedEffect(Unit) {
                delay(1_400L)
                tabDimmed = true
            }
            val tabAlpha by animateFloatAsState(
                targetValue = if (tabDimmed) 0.65f else 0.92f,
                animationSpec = tween(420),
                label = "edgeTabAlpha",
            )
            Box(
                modifier = Modifier
                    .size(width = hitW, height = hitH)
                    .semantics { contentDescription = if (s.isEn) "Expand toolbar" else "展开工具栏" }
                    .pointerInput(Unit) {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            down.consume()
                            lastCapsuleTouchMs = System.currentTimeMillis()
                            capsuleDimmed = false
                            VirtualGamepadHaptics.playKeyHaptic(
                                context = context,
                                role = HapticRole.SHOULDER,
                                strength = 0.45f,
                                style = HapticStyle.CRISP,
                                preview = true,
                            )
                            while (true) {
                                val ev = awaitPointerEvent()
                                ev.changes.forEach { it.consume() }
                                if (ev.changes.none { it.pressed }) break
                            }
                        }
                    },
                contentAlignment = pillAlign,
            ) {
                // Apple iPadOS / Liquid Glass edge grabber: translucent dark-frosted glass housing
                // with delicate specular rim and soft silver-white core hairline.
                Box(
                    modifier = Modifier
                        .alpha(tabAlpha)
                        .size(
                            width = if (isVertPill) 6.dp else 64.dp,
                            height = if (isVertPill) 64.dp else 6.dp,
                        )
                        .clip(tabShape)
                        .background(Color(0x6E1C1C1E))
                        .border(0.5.dp, Color(0x52FFFFFF), tabShape),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        modifier = Modifier
                            .size(
                                width = if (isVertPill) 2.5.dp else 44.dp,
                                height = if (isVertPill) 44.dp else 2.5.dp,
                            )
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color(0xCCF2F2F7)),
                    )
                }
            }
        }

        // Full 5-Button Liquid Glass Capsule (hides cleanly when morphed into P3 Keyboard Bar or live previewing it)
        AnimatedVisibility(
            visible = !isCollapsedEdgePill && !inputBarOpen && !previewMorphBar,
            enter = capEnter,
            exit = capExit,
            modifier = Modifier.offset { IntOffset(curCapX.roundToInt(), curCapY.roundToInt()) },
        ) {
            Box(
                modifier = Modifier
                    .onSizeChanged { capMeasured = it }
                    .onGloballyPositioned { capCoords = it }
                    .then(capsuleLongPressDragModifier)
                    .graphicsLayer {
                        val sc = if (capDragging) 1.05f else 1f
                        scaleX = sc
                        scaleY = sc
                    },
            ) {
                FloatingGlass(
                    cornerRadius = 999.dp,
                    darkOverlay = true,
                    elevation = if (capDragging) 18.dp else 12.dp,
                    modifier = Modifier
                        .alpha(if (capDragging) 1f else capsuleAlpha)
                        .then(
                            if (capDragging) {
                                Modifier.border(
                                    width = 1.dp,
                                    brush = Brush.verticalGradient(
                                        listOf(Color(0xA6FFFFFF), Color(0x40FFFFFF)),
                                    ),
                                    shape = RoundedCornerShape(999.dp),
                                )
                            } else {
                                Modifier
                            },
                        ),
                ) {
                    val sep: @Composable () -> Unit = {
                        if (isVertCap) {
                            Box(
                                modifier = Modifier
                                    .padding(vertical = 2.dp)
                                    .width(16.dp)
                                    .height(0.75.dp)
                                    .background(Color(0x2EFFFFFF)),
                            )
                        } else {
                            CapsuleDivider()
                        }
                    }

                    val capsuleButtons: @Composable () -> Unit = {

                        CapsuleItem(
                            g = capsuleGrow,
                            compact = isLandCap,
                            vertical = isVertCap,
                            contentDescription = s.back,
                            onClick = {
                                lastCapsuleTouchMs = System.currentTimeMillis()
                                onReturnToHub()
                            },
                        ) {
                            BackArrowIcon(tint = Color.White, size = (if (isLandCap) 16.dp else 18.dp), strokeWidth = 1.85.dp)
                        }

                        sep()

                        val isTrackpad = state.touchMode == TouchMode.Trackpad
                        CapsuleItem(
                            g = capsuleGrow,
                            compact = isLandCap,
                            vertical = isVertCap,
                            contentDescription = if (s.isEn) "Switch touch mode" else "切换触控模式",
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
                                    } else if (state.nativeMultiTouch && state.hostSupportsMultiTouch) {
                                        if (s.isEn) "Native touch: fingers control Windows directly" else "原生触控：多指直接操作 Windows"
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
                            Icon(
                                imageVector = if (isTrackpad) Icons.Rounded.Mouse else Icons.Rounded.TouchApp,
                                contentDescription = null,
                                tint = Color.White,
                                modifier = Modifier.size(if (isLandCap) 17.5.dp else 19.5.dp),
                            )
                        }

                        if (zoomScale > 1.02f) {
                            Box(
                                modifier = Modifier
                                    .padding(horizontal = 2.dp, vertical = if (isVertCap) 2.dp else 0.dp)
                                    .height(if (isLandCap) 28.dp else 34.dp)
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
                                    .padding(horizontal = if (isVertCap) 6.dp else 9.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    text = String.format(java.util.Locale.US, "%.1f×", zoomScale),
                                    color = RcInk.onAccent,
                                    fontSize = if (isLandCap) 11.5.sp else 12.sp,
                                    fontWeight = FontWeight.Bold,
                                    style = TextStyle(
                                        fontFeatureSettings = "tnum",
                                        platformStyle = PlatformTextStyle(includeFontPadding = false),
                                        lineHeightStyle = LineHeightStyle(
                                            alignment = LineHeightStyle.Alignment.Center,
                                            trim = LineHeightStyle.Trim.Both,
                                        ),
                                    ),
                                    maxLines = 1,
                                    softWrap = false,
                                )
                            }
                        }

                        sep()

                        CapsuleItem(
                            g = capsuleGrow,
                            compact = isLandCap,
                            vertical = isVertCap,
                            contentDescription = s.fsKeyboard,
                            active = inputBarOpen,
                            onClick = {
                                lastCapsuleTouchMs = System.currentTimeMillis()
                                toggleKeyboard()
                            },
                        ) {
                            val hasUnsentDraft = kbDraftField.text.removePrefix(MORPH_DRAFT_SENTINEL).isNotEmpty()
                            Box(contentAlignment = Alignment.Center) {
                                Icon(
                                    imageVector = Icons.Rounded.Keyboard,
                                    contentDescription = null,
                                    tint = if (inputBarOpen) RcInk.onAccent else Color.White,
                                    modifier = Modifier.size(if (isLandCap) 16.dp else 18.dp),
                                )
                                if (hasUnsentDraft && !inputBarOpen) {
                                    Box(
                                        modifier = Modifier
                                            .align(Alignment.TopEnd)
                                            .offset(x = 2.dp, y = (-2).dp)
                                            .size(5.5.dp)
                                            .clip(CircleShape)
                                            .background(Color(0xFFF5F5F7))
                                            .border(0.75.dp, Color(0xCC14151A), CircleShape),
                                    )
                                }
                            }
                        }

                        CapsuleItem(
                            g = capsuleGrow,
                            compact = isLandCap,
                            vertical = isVertCap,
                            contentDescription = s.rotateScreen,
                            onClick = {
                                lastCapsuleTouchMs = System.currentTimeMillis()
                                onToggleOrientation()
                            },
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.ScreenRotation,
                                contentDescription = null,
                                tint = Color.White,
                                modifier = Modifier.size(if (isLandCap) 15.dp else 17.dp),
                            )
                        }

                        CapsuleItem(
                            g = capsuleGrow,
                            compact = isLandCap,
                            vertical = isVertCap,
                            contentDescription = s.fsMenu,
                            active = menuExpanded && menuPage != ControlCenterPage.Gamepad,
                            neutralActive = true,
                            onClick = {
                                lastCapsuleTouchMs = System.currentTimeMillis()
                                if (menuExpanded) {
                                    onMenuExpandedChange(false)
                                } else {
                                    openControlCenter(ControlCenterPage.Root)
                                }
                            },
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.MoreHoriz,
                                contentDescription = null,
                                tint = Color.White,
                                modifier = Modifier.size(if (isLandCap) 16.dp else 18.dp),
                            )
                        }
                    }

                    val gamepadQuickButton: @Composable () -> Unit = {
                        val gpPageActive = menuExpanded && menuPage == ControlCenterPage.Gamepad
                        CapsuleItem(
                            g = capsuleGrow,
                            compact = isLandCap,
                            vertical = isVertCap,
                            contentDescription = if (s.isEn) "Virtual Gamepad" else "虚拟手柄",
                            active = gpPageActive,
                            onClick = {
                                lastCapsuleTouchMs = System.currentTimeMillis()
                                if (gpPageActive) {
                                    onMenuExpandedChange(false)
                                } else {
                                    openControlCenter(ControlCenterPage.Gamepad)
                                }
                            },
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.SportsEsports,
                                contentDescription = null,
                                tint = if (gpPageActive) RcInk.onAccent else Color.White,
                                modifier = Modifier.size(if (isLandCap) 16.dp else 18.dp),
                            )
                        }
                    }

                    if (isVertCap) {
                        Column(
                            horizontalAlignment = Alignment.CenterHorizontally,
                            modifier = Modifier
                                .width(if (isLandCap) 36.dp else 42.dp)
                                .padding(vertical = if (isLandCap) 4.dp else 5.dp),
                        ) {
                            if (state.virtualGamepadOpen && !state.hostMac) {
                                gamepadQuickButton()
                                sep()
                            }
                            capsuleButtons()
                        }
                    } else {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .height(if (isLandCap) 36.dp else 42.dp)
                                .padding(horizontal = if (isLandCap) 4.dp else 5.dp),
                        ) {
                            capsuleButtons()
                            if (state.virtualGamepadOpen && !state.hostMac) {
                                sep()
                                gamepadQuickButton()
                            }
                        }
                    }
                }
            }
        }

        // Apple Control Center 1+4 Unified Popover Menu (dynamically clears the top capsule or live keyboard preview)
        val topSafeDp = with(density) { topSafePx.toDp() }
        val capBottomDp = with(density) { (curCapY + capH).toDp() }
        val popoverTopPadDp = when {
            previewMorphBar -> (topSafeDp + 48.dp).coerceAtLeast(52.dp)
            !isCollapsedEdgePill && !inputBarOpen && capState.shape == CapsuleShape.Horizontal && curCapY < with(density) { 120.dp.toPx() } ->
                (capBottomDp + 8.dp).coerceIn(52.dp, 132.dp)
            else -> (topSafeDp + 12.dp).coerceAtLeast(24.dp)
        }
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
            modifier = Modifier
                .align(Alignment.TopCenter)
                .navigationBarsPadding()
                .padding(top = popoverTopPadDp, start = 12.dp, end = 12.dp, bottom = 12.dp),
        ) {
            FullscreenControlCenterPopover(
                    state = state,
                    liveStats = liveStats,
                    menuPage = menuPage,
                    onCaptureMouse = if (!gameMouseAvailable) null else ({
                        onMenuExpandedChange(false)
                        gameMouse?.start(hostComposeView) {
                            onShowToast(if (s.isEn) "Mouse capture unavailable" else "当前无法捕获鼠标")
                        }
                    }),
                    onNavigate = { menuPage = it },
                    gamepadLayout = gamepadLayout,
                    onGamepadLayoutChange = { updateGamepadLayout(it) },
                    onSelectMonitor = { idx ->
                        onSelectMonitor(idx)
                    },
                    onOpenCreateVirtualDisplay = {
                        onMenuExpandedChange(false)
                        onOpenCreateVirtualDisplay()
                    },
                    onCloseVirtualDisplay = onCloseVirtualDisplay,
                    onSetMonitorDpi = onSetMonitorDpi,
                    onToggleRememberMonitorDpi = onToggleRememberMonitorDpi,
                    onUpdateQuality = onUpdateQuality,
                    onToggleAudioEnabled = onToggleAudioEnabled,
                    onSetAudioVolume = onSetAudioVolume,
                    onToggleHostAudioMute = onToggleHostAudioMute,
                    onSetHostAudioVolume = onSetHostAudioVolume,
                    onSetAudioLossless = onSetAudioLossless,
                    onSetAudioChannels = onSetAudioChannels,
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
                    onTogglePrivacyScreen = onTogglePrivacyScreen,
                    onToggleAutoPrivacy = onToggleAutoPrivacy,
                    onToggleLockOnDisconnect = onToggleLockOnDisconnect,
                    onSendCtrlAltDel = if (state.hostMac) {
                        {
                            // A Mac has no Ctrl+Alt+Del: its counterpart is Force Quit, ⌥⌘Esc (Alt+Ctrl+Esc).
                            onSendKey(MacScan.OPTION, true)
                            onSendKey(MacScan.COMMAND, true)
                            onSendKey(Scan.ESC, true)
                            onSendKey(Scan.ESC, false)
                            onSendKey(MacScan.COMMAND, false)
                            onSendKey(MacScan.OPTION, false)
                            onShowToast(s.fsSentForceQuitMac)
                        }
                    } else {
                        {
                            onSendKey(Scan.CTRL, true)
                            onSendKey(Scan.ALT, true)
                            onSendKey(Scan.DELETE, true)
                            onSendKey(Scan.DELETE, false)
                            onSendKey(Scan.ALT, false)
                            onSendKey(Scan.CTRL, false)
                            onShowToast(s.fsSentCtrlAltDel)
                        }
                    },
                    onDisconnect = {
                        onMenuExpandedChange(false)
                        onDisconnect()
                    },
                edgeAutoHide = edgeAutoHide,
                onNativeMultiTouchChange = onNativeMultiTouchChange,
                onToggleEdgeAutoHide = { next ->
                    edgeAutoHide = next
                    CapsuleLayoutStore.setEdgeAutoHide(context, next)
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
                    onShowToast(if (s.isEn) "Added ${created.labelEn}" else "已添加 ${created.labelEn}")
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
                    MorphKeyStore.saveWidthPct(context, next)
                },
                onResetMorphShortcuts = {
                    morphOrder = morphKeys.defaultIds
                    morphKeys.saveOrder(context, morphKeys.defaultIds)
                    morphWidthPct = DEFAULT_MORPH_WIDTH_PCT
                    MorphKeyStore.clearWidthPct(context)
                    MorphKeyStore.clearPos(context, capLandscape)
                    morphPosResetTick++
                    onShowToast(if (s.isEn) "Shortcuts, width & position reset" else "已恢复默认快捷键、宽度与位置")
                },
                onReplayTouchDemo = {
                    onMenuExpandedChange(false)
                    touchTutorialVisible = true
                },
                onResetOnboarding = {
                    OnboardingStore.resetAll(context)
                    wasReconnect = false
                    onboardingResetTick++
                    onShowToast(if (s.isEn) "All tutorials reset" else "已重置全部教学提示")
                },
                onShowToast = onShowToast,
            )
        }

        // Left-Thumb Pan Joystick (Trackpad mode only when zoomed in; Direct mode pans directly with 1 finger)
        val isLandscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
        val joySizeDp = if (isLandscape) 100f else 98f
        val wheelSizeDp = if (isLandscape) 102f else 100f
        val wheelSidePad = if (isLandscape) 22.dp else 18.dp
        val wheelBottomPad = if (isLandscape) 26.dp else 32.dp
        AnimatedVisibility(
            visible = zoomScale > 1.05f && state.touchMode == TouchMode.Trackpad && !menuExpanded && !state.virtualGamepadOpen,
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
        // Tap = 1 scroll step, hold = steady constant-speed continuous scroll (up/down/left/right);
        // long-press the center hub to drag the wheel smoothly anywhere on screen (root coordinates).
        var wheelOffsetPx by remember(isLandscape) { mutableStateOf(Offset.Zero) }
        var wheelDragging by remember { mutableStateOf(false) }
        var wheelDragStartFingerRoot by remember { mutableStateOf(Offset.Zero) }
        var wheelDragStartOffset by remember { mutableStateOf(Offset.Zero) }
        val wheelSizePx = with(density) { wheelSizeDp.dp.toPx() }
        val wheelBaseX = (screenW - wheelSizePx - with(density) { wheelSidePad.toPx() }).coerceAtLeast(edgePadPx)
        val wheelBaseY = (screenH - wheelSizePx - with(density) { wheelBottomPad.toPx() }).coerceAtLeast(topSafePx)
        val wheelMinOffX = (edgePadPx - wheelBaseX).coerceAtMost(0f)
        val wheelMaxOffX = (screenW - wheelSizePx - edgePadPx - wheelBaseX).coerceAtLeast(0f)
        val wheelMinOffY = (topSafePx - wheelBaseY).coerceAtMost(0f)
        val wheelMaxOffY = (screenH - wheelSizePx - bottomSafePx - wheelBaseY).coerceAtLeast(0f)
        AnimatedVisibility(
            visible = !menuExpanded && !state.virtualGamepadOpen,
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
                .offset { IntOffset(wheelOffsetPx.x.roundToInt(), wheelOffsetPx.y.roundToInt()) }
                .displayCutoutPadding()
                .navigationBarsPadding()
                .padding(end = wheelSidePad, bottom = wheelBottomPad),
        ) {
            VirtualScrollWheel(
                outerSizeDp = wheelSizeDp,
                dragging = wheelDragging,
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
                onCenterDragStart = { fingerRoot ->
                    wheelDragStartFingerRoot = fingerRoot
                    wheelDragStartOffset = wheelOffsetPx
                    wheelDragging = true
                },
                onCenterDrag = { fingerRoot ->
                    val nextX = (wheelDragStartOffset.x + (fingerRoot.x - wheelDragStartFingerRoot.x))
                        .coerceIn(wheelMinOffX, wheelMaxOffX)
                    val nextY = (wheelDragStartOffset.y + (fingerRoot.y - wheelDragStartFingerRoot.y))
                        .coerceIn(wheelMinOffY, wheelMaxOffY)
                    wheelOffsetPx = Offset(nextX, nextY)
                },
                onCenterDragEnd = {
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
                .padding(top = (8f + grow(38f, 42f) + 10f).dp, start = 14.dp, end = 14.dp),
        )

        // P3 Morphing Capsule Keyboard (in-place morph from main capsule + independent bottom PC keyboard + customizer)
        val screenHDp = config.screenHeightDp.toFloat()
        val compactKeys = screenHDp < 480f
        val isWideMorph = capLandscape || config.screenWidthDp >= 560
        var morphSavedPos by remember(capLandscape, morphPosResetTick) {
            mutableStateOf(MorphKeyStore.loadPos(context, capLandscape))
        }
        var morphMeasured by remember { mutableStateOf(IntSize.Zero) }
        var morphCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }
        var morphGrabRect by remember { mutableStateOf<androidx.compose.ui.geometry.Rect?>(null) }
        var morphDraftRect by remember { mutableStateOf<androidx.compose.ui.geometry.Rect?>(null) }
        var morphKeysRect by remember { mutableStateOf<androidx.compose.ui.geometry.Rect?>(null) }
        var morphDragging by remember { mutableStateOf(false) }
        var morphDragPos by remember { mutableStateOf(Offset.Zero) }
        LaunchedEffect(morphMeasured) {
            if (morphMeasured.height > 0) morphBarHeightPx = morphMeasured.height
        }

        val morphPadPx = with(density) { 8.dp.toPx() }
        val morphW = morphMeasured.width.toFloat().coerceAtLeast(1f)
        val morphH = morphMeasured.height.toFloat().coerceAtLeast(with(density) { 44.dp.toPx() })
        val botReservedPx = maxOf(
            if (imeVisible) imeBottomPx.toFloat() else 0f,
            if (pcKeyboardOpen) pcKbHeightPx.toFloat() else 0f,
        )
        val maxMorphX = (screenW - morphW - morphPadPx).coerceAtLeast(morphPadPx)
        val maxMorphY = (screenH - botReservedPx - morphH - morphPadPx).coerceAtLeast(topSafePx)
        val defaultMorphX = ((screenW - morphW) / 2f).coerceIn(morphPadPx, maxMorphX)
        val defaultMorphY = topSafePx
        val baseMorphX = morphSavedPos?.let { (it.x * screenW - morphW / 2f).coerceIn(morphPadPx, maxMorphX) } ?: defaultMorphX
        val baseMorphY = morphSavedPos?.let { (it.y * screenH - morphH / 2f).coerceIn(topSafePx, maxMorphY) } ?: defaultMorphY
        val curMorphX = if (morphDragging) morphDragPos.x else baseMorphX
        val curMorphY = if (morphDragging) morphDragPos.y else baseMorphY
        val latestCurMorphX by rememberUpdatedState(curMorphX)
        val latestCurMorphY by rememberUpdatedState(curMorphY)
        val latestMaxMorphX by rememberUpdatedState(maxMorphX)
        val latestMaxMorphY by rememberUpdatedState(maxMorphY)
        val latestMorphW by rememberUpdatedState(morphW)
        val latestMorphH by rememberUpdatedState(morphH)

        // Fire any of the 43 P3 shortcuts (sticky modifiers, single keys, 2-key or 3-key chords).
        fun hitMorphShortcut(def: MorphShortcutDef) {
            if (def.modifierScan != null) {
                toggleStickyModifier(def.modifierScan)
                return
            }
            if (def.mods.isEmpty()) {
                modMachine.fireKey(def.scan)
            } else {
                modMachine.fireChord(def.mods, def.scan)
            }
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
        val displayMorphX = if (previewMorphBar) defaultMorphX else curMorphX
        val displayMorphY = if (previewMorphBar) topSafePx else curMorphY
        AnimatedVisibility(
            visible = (inputBarOpen && !menuExpanded) || previewMorphBar,
            enter = fadeIn(tween(150)) + scaleIn(
                initialScale = 0.88f,
                animationSpec = spring(dampingRatio = 0.78f, stiffness = 520f),
            ),
            exit = fadeOut(tween(100)) + scaleOut(targetScale = 0.90f, animationSpec = tween(100)),
            modifier = Modifier
                .offset { IntOffset(displayMorphX.roundToInt(), displayMorphY.roundToInt()) }
                .alpha(if (previewMorphBar) 0.72f else 1f)
                .widthIn(max = morphMaxWidthDp)
                .onSizeChanged { morphMeasured = it }
                .onGloballyPositioned { morphCoords = it }
                .pointerInput(previewMorphBar) {
                    if (previewMorphBar) {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                            down.consume()
                            while (true) {
                                val ev = awaitPointerEvent(PointerEventPass.Initial)
                                ev.changes.forEach { it.consume() }
                                if (ev.changes.none { it.pressed }) break
                            }
                        }
                        return@pointerInput
                    }
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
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
                        morphDragging = true
                        morphImeMode = MorphImeMode.None
                        directImeView?.hideKeyboard()
                        focusManager.clearFocus()
                        keyboardController?.hide()
                        val startX = latestCurMorphX
                        val startY = latestCurMorphY
                        val startFinger = lastRoot
                        morphDragPos = Offset(startX, startY)
                        VirtualGamepadHaptics.playKeyHaptic(
                            context = context,
                            role = HapticRole.SHOULDER,
                            strength = 0.5f,
                            style = HapticStyle.CRISP,
                            preview = true,
                        )
                        try {
                            while (true) {
                                val ev = awaitPointerEvent(PointerEventPass.Initial)
                                val ch = ev.changes.firstOrNull { it.id == pid } ?: break
                                ch.consume()
                                if (!ch.pressed) break
                                val cc = morphCoords?.takeIf { it.isAttached } ?: continue
                                val cur = cc.localToRoot(ch.position)
                                val nx = (startX + (cur.x - startFinger.x)).coerceIn(morphPadPx, latestMaxMorphX)
                                val ny = (startY + (cur.y - startFinger.y)).coerceIn(latestTopSafePx, latestMaxMorphY)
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
                },
        ) {
            MorphKeyboardBar(
                isWide = isWideMorph,
                isPhoneLandscape = capLandscape && screenHDp < 500f,
                isEn = s.isEn,
                draftField = kbDraftField,
                onDraftFieldChange = { kbDraftField = it },
                imeMode = if (previewMorphBar) MorphImeMode.None else morphImeMode,
                pcKeyboardOpen = if (previewMorphBar) false else pcKeyboardOpen,
                dragging = if (previewMorphBar) false else morphDragging,
                shortcutOrder = morphOrder,
                customKeys = customMorphKeys,
                modStates = if (previewMorphBar) emptyMap() else modStates,
                focusRequester = morphFocusRequester,
                onBackToCapsule = {
                    if (previewMorphBar) return@MorphKeyboardBar
                    inputBarOpen = false
                    morphImeMode = MorphImeMode.None
                    pcKeyboardOpen = false
                    directImeView?.hideKeyboard()
                    focusManager.clearFocus()
                    keyboardController?.hide()
                },
                onBackToShortcuts = {
                    // Wide takeover [⚡]: collapse back to shortcut single-row, hide IME, keep draft!
                    morphImeMode = MorphImeMode.None
                    directImeView?.hideKeyboard()
                    focusManager.clearFocus()
                    keyboardController?.hide()
                },
                onFocusDraftInput = {
                    pcKeyboardOpen = false
                    directImeView?.clearFocus()
                    morphImeMode = MorphImeMode.Draft
                    draftTapNonce++
                    forceShowDraftIme()
                },
                onDraftFocusChanged = { focused ->
                    if (focused) {
                        pcKeyboardOpen = false
                        directImeView?.clearFocus()
                        morphImeMode = MorphImeMode.Draft
                        keyboardController?.show()
                    }
                },
                onToggleDirectIme = {
                    if (morphImeMode != MorphImeMode.None) {
                        morphImeMode = MorphImeMode.None
                        directImeView?.hideKeyboard()
                        focusManager.clearFocus()
                        keyboardController?.hide()
                    } else {
                        pcKeyboardOpen = false
                        focusManager.clearFocus()
                        morphImeMode = MorphImeMode.Direct
                    }
                },
                onSendDraft = { text, withEnter ->
                    sendDraftToRemote(text, withEnter)
                },
                onClearDraft = {
                    kbDraftField = TextFieldValue(MORPH_DRAFT_SENTINEL, TextRange(1))
                    if (morphImeMode == MorphImeMode.Draft) {
                        draftTapNonce++
                        forceShowDraftIme()
                    }
                },
                onEmptyBackspace = {
                    onTapKey(Scan.BACKSPACE)
                },
                onHitShortcut = { def -> hitMorphShortcut(def) },
                onModifierDown = modMachine::onModifierDown,
                onModifierLongPress = modMachine::onModifierLongPress,
                onModifierUp = modMachine::onModifierUp,
                onTogglePcKeyboard = {
                    pcKeyboardOpen = !pcKeyboardOpen
                    if (pcKeyboardOpen) {
                        morphImeMode = MorphImeMode.None
                        directImeView?.hideKeyboard()
                        focusManager.clearFocus()
                        keyboardController?.hide()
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
        LaunchedEffect(inputBarOpen, menuExpanded, imeVisible, touchTutorialVisible, onboardingResetTick) {
            if (inputBarOpen && !menuExpanded && !imeVisible && !touchTutorialVisible && !kbTutorialVisible) {
                if (OnboardingStore.shouldShow(context, OnboardingModule.MorphKeyboard)) {
                    delay(260L)
                    if (inputBarOpen && !menuExpanded && !imeVisible && OnboardingStore.shouldShow(context, OnboardingModule.MorphKeyboard)) {
                        kbTutorialVisible = true
                    }
                }
            }
        }
        // Module 4: First-open Virtual Gamepad teaching overlay
        LaunchedEffect(state.virtualGamepadOpen, menuExpanded, gamepadEditing, touchTutorialVisible, onboardingResetTick) {
            if (state.virtualGamepadOpen && !menuExpanded && !gamepadEditing && !touchTutorialVisible && !gamepadTutorialVisible) {
                if (OnboardingStore.shouldShow(context, OnboardingModule.VirtualGamepad)) {
                    delay(280L)
                    if (state.virtualGamepadOpen && !menuExpanded && !gamepadEditing && OnboardingStore.shouldShow(context, OnboardingModule.VirtualGamepad)) {
                        gamepadTutorialVisible = true
                    }
                }
            }
        }

        val morphBarBottomDp = with(density) { (curMorphY + morphH).toDp() } + 10.dp
        AnimatedVisibility(
            visible = kbTutorialVisible && inputBarOpen && !menuExpanded && !imeVisible,
            enter = fadeIn(tween(180)),
            exit = fadeOut(tween(140)),
            modifier = Modifier.fillMaxSize(),
        ) {
            MorphKeyboardTutorialOverlay(
                isEn = s.isEn,
                barBottomDp = morphBarBottomDp,
                onDismiss = {
                    kbTutorialVisible = false
                    OnboardingStore.markSeen(context, OnboardingModule.MorphKeyboard)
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
                isEn = s.isEn,
                onDismiss = {
                    gamepadTutorialVisible = false
                    OnboardingStore.markSeen(context, OnboardingModule.VirtualGamepad)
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
                isEn = s.isEn,
                isLandscape = isLandscape,
                onDismiss = {
                    touchTutorialVisible = false
                    OnboardingStore.markSeen(context, OnboardingModule.FullscreenTouch)
                },
            )
        }

        // Hidden 1dp native IME sink for Direct IME mode (`Aa` button): ONLY mounted when
        // morphImeMode == MorphImeMode.Direct so Draft box & Direct IME are 100% isolated.
        val latestMorphImeMode by rememberUpdatedState(morphImeMode)
        val directImeListener = remember {
            object : RemoteDirectImeView.Listener {
                override fun onCommitText(text: String, withEnter: Boolean) {
                    sendDraftToRemote(text, withEnter)
                }

                override fun onKey(scan: Int) {
                    modMachine.fireKey(scan)
                }

                override fun onModifierChordText(text: String) {
                    sendModifierChordText(text)
                }

                override fun modifierActive(): Boolean = modMachine.hasActiveModifier()

                override fun onFocused() {}
            }
        }
        if (inputBarOpen && morphImeMode == MorphImeMode.Direct && !menuExpanded) {
            AndroidView(
                factory = { ctx ->
                    RemoteDirectImeView(ctx).also {
                        it.listener = directImeListener
                        directImeView = it
                    }
                },
                update = { view ->
                    view.listener = directImeListener
                },
                modifier = Modifier.size(1.dp),
            )
            LaunchedEffect(directImeView) {
                val view = directImeView ?: return@LaunchedEffect
                view.post { view.showKeyboard() }
                delay(100L)
                if (latestMorphImeMode == MorphImeMode.Direct) {
                    view.showKeyboard()
                }
            }
            DisposableEffect(Unit) {
                onDispose {
                    if (latestMorphImeMode == MorphImeMode.None) {
                        directImeView?.hideKeyboard()
                    }
                    directImeView = null
                }
            }
        }

        // Independent Bottom-Docked PC Full Keyboard (ONLY when user taps 全键盘 inside Morph Bar)
        AnimatedVisibility(
            visible = inputBarOpen && pcKeyboardOpen && !menuExpanded,
            enter = fadeIn(tween(140)) + slideInVertically(tween(160), initialOffsetY = { it / 2 }),
            exit = fadeOut(tween(90)) + slideOutVertically(tween(110), targetOffsetY = { it / 2 }),
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .navigationBarsPadding()
                .padding(horizontal = 6.dp, vertical = 4.dp)
                .onSizeChanged { pcKbHeightPx = it.height },
        ) {
            RemoteKeyBar(
                compact = compactKeys,
                phoneKeyboardOn = false,
                pcKeyboardOpen = true,
                hasHardwareKeyboard = hasHardwareKeyboard,
                modStates = modStates,
                activeTab = KbTab.Pc,
                suspendDirectIme = true,
                onToggleModifier = { toggleStickyModifier(it) },
                onModifierDown = modMachine::onModifierDown,
                onModifierLongPress = modMachine::onModifierLongPress,
                onModifierUp = modMachine::onModifierUp,
                onKey = { scan ->
                    modMachine.fireKey(scan)
                },
                onChord = { mod, key ->
                    modMachine.fireChord(listOf(mod), key)
                },
                onSendDraft = { text, withEnter ->
                    sendDraftToRemote(text, withEnter)
                },
                onModifierChordText = { text ->
                    sendModifierChordText(text)
                },
                onDraftFocused = {},
                onTogglePhoneKeyboard = {},
                onTogglePcKeyboard = { pcKeyboardOpen = !pcKeyboardOpen },
                onSendKey = onSendKey,
                onCollapse = { pcKeyboardOpen = false },
                onShowToast = onShowToast,
                macHost = state.hostMac,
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
    dragging: Boolean = false,
    onCenterDragStart: (Offset) -> Unit = {},
    onCenterDrag: (Offset) -> Unit = {},
    onCenterDragEnd: () -> Unit = {},
) {
    val currentOnScrollStart by rememberUpdatedState(onScrollStart)
    val currentOnWheelStep by rememberUpdatedState(onWheelStep)
    val currentOnCenterDragStart by rememberUpdatedState(onCenterDragStart)
    val currentOnCenterDrag by rememberUpdatedState(onCenterDrag)
    val currentOnCenterDragEnd by rememberUpdatedState(onCenterDragEnd)
    val haptics = LocalHapticFeedback.current
    val density = LocalDensity.current
    val hubDragSlopPx = with(density) { 10.dp.toPx() }

    var activeDir by remember { mutableStateOf<ScrollWheelDir?>(null) }
    var dirEpoch by remember { mutableIntStateOf(0) }
    var wheelCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }

    val wheelAlphaState = animateFloatAsState(
        targetValue = if (dragging) 0.95f else if (activeDir != null) 0.90f else 0.36f,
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
            .onGloballyPositioned { wheelCoords = it }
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
                        val downDist = hypot(
                            (down.position.x - cx).toDouble(),
                            (down.position.y - cy).toDouble(),
                        ).toFloat()
                        val startCoords = wheelCoords?.takeIf { it.isAttached }
                        if (downDist <= innerR * 0.92f && startCoords != null) {
                            val pointerId = down.id
                            val downRoot = startCoords.localToRoot(down.position)
                            var lastRoot = downRoot
                            val abortedEarly = withTimeoutOrNull(260L) {
                                while (true) {
                                    val ev = awaitPointerEvent()
                                    val ch = ev.changes.firstOrNull { it.id == pointerId } ?: return@withTimeoutOrNull true
                                    ch.consume()
                                    if (!ch.pressed) return@withTimeoutOrNull true
                                    val curCoords = wheelCoords?.takeIf { it.isAttached } ?: return@withTimeoutOrNull true
                                    lastRoot = curCoords.localToRoot(ch.position)
                                    if ((lastRoot - downRoot).getDistance() > hubDragSlopPx) {
                                        return@withTimeoutOrNull true
                                    }
                                }
                                @Suppress("UNREACHABLE_CODE")
                                true
                            } ?: false

                            if (!abortedEarly) {
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                currentOnCenterDragStart(lastRoot)
                                try {
                                    while (true) {
                                        val ev = awaitPointerEvent()
                                        val ch = ev.changes.firstOrNull { it.id == pointerId } ?: break
                                        ch.consume()
                                        if (!ch.pressed) break
                                        val curCoords = wheelCoords?.takeIf { it.isAttached } ?: continue
                                        currentOnCenterDrag(curCoords.localToRoot(ch.position))
                                    }
                                } finally {
                                    currentOnCenterDragEnd()
                                }
                                return@awaitEachGesture
                            }
                        }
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
            }
            .graphicsLayer {
                alpha = wheelAlphaState.value
                val sc = if (dragging) 1.06f else 1f
                scaleX = sc
                scaleY = sc
            }
            .clip(CircleShape)
            .background(glassFill)
            .then(
                if (dragging) {
                    Modifier.border(
                        width = 1.dp,
                        brush = Brush.verticalGradient(
                            listOf(Color(0xA6FFFFFF), Color(0x40FFFFFF)),
                        ),
                        shape = CircleShape,
                    )
                } else {
                    Modifier.border(width = 0.85.dp, brush = glassRim, shape = CircleShape)
                },
            )
            .semantics { contentDescription = "Scroll wheel" },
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
    compact: Boolean = false,
    vertical: Boolean = false,
    active: Boolean = false,
    neutralActive: Boolean = false,
    horizontalPadding: Dp = 0.dp,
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
    val itemCross = if (compact) (26f + 2f * g).dp else (32f + 2f * g).dp
    val itemMain = if (compact) (34f + 2f * g).dp else (40f + 2f * g).dp
    Box(
        modifier = Modifier
            .then(
                if (vertical) {
                    Modifier
                        .width(itemCross)
                        .heightIn(min = itemMain)
                } else {
                    Modifier
                        .height(itemCross)
                        .widthIn(min = itemMain)
                },
            )
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .semantics { this.contentDescription = contentDescription }
            .liquidPress(pressedScale = 0.9f, onClick = onClick)
            .padding(horizontal = horizontalPadding),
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
            .width(0.75.dp)
            .height(16.dp)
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
private fun FullscreenControlCenterPopover(
    state: RcUiState,
    liveStats: State<LiveStats>,
    menuPage: ControlCenterPage,
    onCaptureMouse: (() -> Unit)?,
    onNavigate: (ControlCenterPage) -> Unit,
    gamepadLayout: VirtualGamepadLayoutConfig,
    onGamepadLayoutChange: (VirtualGamepadLayoutConfig) -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onSetMonitorDpi: (String, Int) -> Unit,
    onToggleRememberMonitorDpi: () -> Unit,
    onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onSetAudioVolume: (Int, Boolean) -> Unit,
    onToggleHostAudioMute: () -> Unit,
    onSetHostAudioVolume: (Int, Boolean) -> Unit,
    onSetAudioLossless: (Boolean) -> Unit,
    onSetAudioChannels: (Int) -> Unit,
    onToggleVirtualGamepad: (Boolean) -> Unit,
    onStartEditGamepadLayout: () -> Unit,
    onInstallGamepadDriver: () -> Unit,
    onTogglePrivacyScreen: () -> Unit,
    onToggleAutoPrivacy: () -> Unit,
    onToggleLockOnDisconnect: () -> Unit,
    onSendCtrlAltDel: () -> Unit,
    onDisconnect: () -> Unit,
    edgeAutoHide: Boolean,
    onToggleEdgeAutoHide: (Boolean) -> Unit,
    onNativeMultiTouchChange: (Boolean) -> Unit,
    morphOrder: List<String>,
    onMorphOrderChange: (List<String>) -> Unit,
    customMorphKeys: List<MorphShortcutDef>,
    onAddCustomMorphKey: (MorphShortcutDef) -> Unit,
    onDeleteCustomMorphKey: (String) -> Unit,
    morphWidthPct: Int,
    onMorphWidthPctChange: (Int) -> Unit,
    onResetMorphShortcuts: () -> Unit,
    onReplayTouchDemo: () -> Unit,
    onResetOnboarding: () -> Unit,
    onShowToast: (String) -> Unit,
) {
    val s = RcL10n.current
    val cfg = LocalConfiguration.current
    val maxPopoverH = (cfg.screenHeightDp.dp - 88.dp).coerceAtLeast(180.dp)
    val maxPopoverW = (cfg.screenWidthDp.dp - 20.dp).coerceAtLeast(240.dp)
    val popoverW = minOf(334.dp, maxPopoverW)
    val canCreateVirtualDisplay = state.sessionPhase == SessionPhase.Connected &&
        state.monitors.count { it.isVirtual } < MAX_VIRTUAL_DISPLAYS

    FloatingGlass(
        cornerRadius = 26.dp,
        darkOverlay = true,
        elevation = 20.dp,
        modifier = Modifier
            .width(popoverW)
            .heightIn(max = maxPopoverH),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(Color(0xD618191D))
                .verticalScroll(rememberScrollState())
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                ) {}
                .padding(start = 13.dp, end = 13.dp, top = 11.dp, bottom = 10.dp),
        ) {
            AnimatedContent(
                targetState = menuPage,
                transitionSpec = {
                    val goingForward = targetState != ControlCenterPage.Root && initialState == ControlCenterPage.Root
                    if (goingForward) {
                        (fadeIn(tween(150)) + slideInHorizontally(tween(170)) { it / 5 }) togetherWith
                            (fadeOut(tween(110)) + slideOutHorizontally(tween(150)) { -it / 6 })
                    } else {
                        (fadeIn(tween(150)) + slideInHorizontally(tween(170)) { -it / 5 }) togetherWith
                            (fadeOut(tween(110)) + slideOutHorizontally(tween(150)) { it / 6 })
                    }
                },
                label = "controlCenterPage",
            ) { page ->
                when (page) {
                    ControlCenterPage.Root -> ControlCenterRootPage(
                        state = state,
                        liveStats = liveStats,
                        canCreateVirtualDisplay = canCreateVirtualDisplay,
                        onSelectMonitor = onSelectMonitor,
                        onOpenCreateVirtualDisplay = onOpenCreateVirtualDisplay,
                        onToggleAudioEnabled = onToggleAudioEnabled,
                        onSetAudioVolume = onSetAudioVolume,
                        onToggleHostAudioMute = onToggleHostAudioMute,
                        onSetHostAudioVolume = onSetHostAudioVolume,
                        edgeAutoHide = edgeAutoHide,
                        onToggleEdgeAutoHide = onToggleEdgeAutoHide,
                        onNativeMultiTouchChange = onNativeMultiTouchChange,
                        morphOrderCount = morphOrder.size,
                        onCaptureMouse = onCaptureMouse,
                        onNavigate = onNavigate,
                    )

                    ControlCenterPage.Display -> ControlCenterDisplayPage(
                        state = state,
                        onSetMonitorDpi = onSetMonitorDpi,
                        onToggleRememberMonitorDpi = onToggleRememberMonitorDpi,
                        canCreate = canCreateVirtualDisplay,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onSelectMonitor = onSelectMonitor,
                        onCloseVirtualDisplay = onCloseVirtualDisplay,
                        onOpenCreateVirtualDisplay = onOpenCreateVirtualDisplay,
                    )

                    ControlCenterPage.Quality -> ControlCenterQualityPage(
                        state = state,
                        liveStats = liveStats,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onUpdateQuality = onUpdateQuality,
                    )

                    ControlCenterPage.Audio -> ControlCenterAudioPage(
                        audio = state.audio,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onSetLossless = onSetAudioLossless,
                        onSetChannels = onSetAudioChannels,
                    )

                    ControlCenterPage.Gamepad -> ControlCenterGamepadPage(
                        virtualGamepadOpen = state.virtualGamepadOpen,
                        gamepadDriverStatus = state.gamepadDriverStatus,
                        gamepadDriverError = state.gamepadDriverError,
                        layout = gamepadLayout,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onToggleGamepad = onToggleVirtualGamepad,
                        onStartEditLayout = onStartEditGamepadLayout,
                        onLayoutChange = onGamepadLayoutChange,
                        onInstallDriver = onInstallGamepadDriver,
                    )

                    ControlCenterPage.Security -> ControlCenterSecurityPage(
                        state = state,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onTogglePrivacyScreen = onTogglePrivacyScreen,
                        onToggleAutoPrivacy = onToggleAutoPrivacy,
                        onToggleLockOnDisconnect = onToggleLockOnDisconnect,
                        onSendCtrlAltDel = onSendCtrlAltDel,
                        onDisconnect = onDisconnect,
                        onShowToast = onShowToast,
                    )

                    ControlCenterPage.KeyboardShortcuts -> MorphShortcutCustomizerContent(
                        isEn = s.isEn,
                        order = morphOrder,
                        customKeys = customMorphKeys,
                        onAddCustomKey = onAddCustomMorphKey,
                        onDeleteCustomKey = onDeleteCustomMorphKey,
                        widthPct = morphWidthPct,
                        onWidthPctChange = onMorphWidthPctChange,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onOrderChange = onMorphOrderChange,
                        onResetDefault = onResetMorphShortcuts,
                        onShowToast = onShowToast,
                        macHost = state.hostMac,
                    )

                    ControlCenterPage.Guide -> ControlCenterGuidePage(
                        activeMode = state.touchMode,
                        isEn = s.isEn,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onReplayTouchDemo = onReplayTouchDemo,
                        onResetGuide = onResetOnboarding,
                        macHost = state.hostMac,
                    )
                }
            }
        }
    }
}

@Composable
private fun ControlCenterRootPage(
    state: RcUiState,
    liveStats: State<LiveStats>,
    canCreateVirtualDisplay: Boolean,
    onSelectMonitor: (Int) -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onSetAudioVolume: (Int, Boolean) -> Unit,
    onToggleHostAudioMute: () -> Unit,
    onSetHostAudioVolume: (Int, Boolean) -> Unit,
    edgeAutoHide: Boolean,
    onToggleEdgeAutoHide: (Boolean) -> Unit,
    onNativeMultiTouchChange: (Boolean) -> Unit,
    morphOrderCount: Int,
    onCaptureMouse: (() -> Unit)?,
    onNavigate: (ControlCenterPage) -> Unit,
) {
    val s = RcL10n.current
    val stats = liveStats.value
    val fallbackPc = if (s.isEn) "Computer" else "电脑"
    val deviceTitle = state.activeDevice?.name?.ifBlank { fallbackPc } ?: fallbackPc
    val resSummary = when (state.quality.resPreset) {
        0 -> s.fsAuto
        1 -> s.fsNative
        else -> "${state.quality.resPreset}p"
    }
    val fpsSummary = if (state.quality.fpsPreset == 0) s.fsAuto else "${state.quality.fpsPreset}fps"
    val qualitySummary = "$resSummary · $fpsSummary"
    val monitorCountSummary = if (s.isEn) "${state.monitors.size}" else "${state.monitors.size} 屏"

    Column(modifier = Modifier.fillMaxWidth()) {
        // Header: green dot + device name + live fps · ms stats
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            StatusDot(color = Color(0xFF30D158), size = 7.dp)
            Text(
                text = deviceTitle,
                color = Color.White,
                fontSize = 14.sp,
                lineHeight = 17.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = "${stats.fps} fps · ${stats.rttMs} ms",
                color = Color(0x94EBEBF5),
                fontSize = 11.sp,
                lineHeight = 14.sp,
                style = TextStyle(fontFeatureSettings = "tnum"),
                maxLines = 1,
            )
        }
        P2MenuSep(verticalPadding = 0.dp)
        Spacer(modifier = Modifier.height(7.dp))

        // Current monitor segmented switcher + "+" button + "管理 ›" link
        P2SubHeaderLinkRow(
            left = s.fsCurrentDisplay,
            right = s.fsManage,
            onRightClick = { onNavigate(ControlCenterPage.Display) },
        )
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (state.monitors.isNotEmpty()) {
                val monOptions = state.monitors.mapIndexed { idx, m ->
                    idx to s.monitorTitle(m.index, m.primary, m.isVirtual, m.slot)
                }
                P2SegmentedBar(
                    options = monOptions,
                    selectedValue = state.currentMonitorIndex.coerceIn(0, state.monitors.lastIndex),
                    onSelect = onSelectMonitor,
                    modifier = Modifier.weight(1f),
                )
            } else {
                Text(
                    text = s.vdNoDisplayTitle,
                    color = Color(0x80EBEBF5),
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
            if (!state.hostMac) Box(
                modifier = Modifier
                    .size(34.dp)
                    .clip(CircleShape)
                    .background(if (canCreateVirtualDisplay) Color(0x17FFFFFF) else Color(0x0DFFFFFF))
                    .border(0.75.dp, Color(0x1FFFFFFF), CircleShape)
                    .alpha(if (canCreateVirtualDisplay) 1f else 0.45f)
                    .semantics { contentDescription = s.createVirtualDisplay }
                    .then(
                        if (canCreateVirtualDisplay) {
                            Modifier.liquidPress(pressedScale = 0.9f, onClick = onOpenCreateVirtualDisplay)
                        } else {
                            Modifier
                        },
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.Add,
                    contentDescription = null,
                    tint = Color.White,
                    modifier = Modifier.size(16.dp),
                )
            }
        }

        P2MenuSep()

        // Audio section: summary link to aud subpage + dual volume sliders (Host speaker / Stream to phone)
        P2SubHeaderLinkRow(
            left = s.fsAudio,
            right = state.audio.statusSummary,
            onRightClick = { onNavigate(ControlCenterPage.Audio) },
        )
        P2AudioSliderRow(
            label = s.fsHostSpeaker,
            volume = state.audio.displayHostVolume,
            active = state.audio.displayHostVolume > 0,
            mutedAccent = Color(0xFFFF9F0A),
            onToggleMute = onToggleHostAudioMute,
            onSetVolume = onSetHostAudioVolume,
        )
        Spacer(modifier = Modifier.height(2.dp))
        P2AudioSliderRow(
            label = s.fsStreamToPhone,
            volume = state.audio.displayVolume,
            active = state.audio.enabled && state.audio.volume > 0,
            mutedAccent = RcInk.secondary,
            onToggleMute = onToggleAudioEnabled,
            onSetVolume = onSetAudioVolume,
        )

        P2MenuSep()

        // 4 navigation rows
        P2NavRow(
            icon = if (state.hostMac) Icons.Rounded.DesktopMac else Icons.Rounded.DesktopWindows,
            title = if (state.hostMac) s.fsNavDisplayTitleMac else s.fsNavDisplayTitle,
            subtitle = if (state.hostMac) s.fsNavDisplaySubMac else s.fsNavDisplaySub,
            summary = monitorCountSummary,
            onClick = { onNavigate(ControlCenterPage.Display) },
        )
        P2NavRow(
            icon = Icons.Rounded.Tune,
            title = s.fsNavQualityTitle,
            subtitle = s.fsNavQualitySub,
            summary = qualitySummary,
            onClick = { onNavigate(ControlCenterPage.Quality) },
        )
        if (onCaptureMouse != null) P2NavRow(
            icon = Icons.Rounded.Mouse,
            title = if (s.isEn) "Game mouse" else "游戏鼠标",
            subtitle = if (s.isEn) "Capture external mouse · Esc or Back releases" else "捕获外接鼠标 · 按 Esc 或返回即可释放",
            summary = if (s.isEn) "Capture" else "启用",
            onClick = onCaptureMouse,
        )
        if (!state.hostMac) P2NavRow(
            icon = Icons.Rounded.SportsEsports,
            title = s.fsNavGamepadTitle,
            subtitle = s.fsNavGamepadSub,
            summary = if (state.virtualGamepadOpen) s.fsStateOn else s.fsStateOff,
            onClick = { onNavigate(ControlCenterPage.Gamepad) },
        )
        P2NavRow(
            icon = Icons.Rounded.Shield,
            title = s.fsNavSecurityTitle,
            subtitle = s.fsNavSecuritySub,
            summary = if (state.privacyScreen) s.fsPrivacyOnShort else s.fsSystemControlShort,
            onClick = { onNavigate(ControlCenterPage.Security) },
        )
        P2NavRow(
            icon = Icons.Rounded.Keyboard,
            title = if (s.isEn) "Keyboard Shortcuts" else "自定义键盘快捷键",
            subtitle = if (s.isEn) "Drag to reorder · add or remove keys" else "拖拽排序 · 增删按键",
            summary = if (s.isEn) "$morphOrderCount keys" else "$morphOrderCount 键",
            onClick = { onNavigate(ControlCenterPage.KeyboardShortcuts) },
        )

        P2MenuSep()

        P2ToggleRow(
            title = if (s.isEn) "Edge Pill Auto-Hide" else "胶囊贴边缩为光条",
            subtitle = if (s.isEn) "Fold into a light bar at screen edges; tap to expand" else "拖到屏幕边缘自动藏成光条，轻触弹回",
            checked = edgeAutoHide,
            onCheckedChange = onToggleEdgeAutoHide,
        )
        if (!state.hostMac) P2ToggleRow(
            title = if (s.isEn) "Native multi-touch" else "原生多点触控",
            subtitle = if (!state.hostSupportsMultiTouch) {
                if (s.isEn) "Requires a supported Windows host and input permission" else "需要支持此功能的 Windows 被控端和输入权限"
            } else if (s.isEn) "In Direct mode, pinch the remote content instead of the local picture"
            else "直触时用双指缩放远程内容，而不是本地画面",
            checked = state.nativeMultiTouch,
            enabled = state.hostSupportsMultiTouch,
            onCheckedChange = onNativeMultiTouchChange,
        )

        P2MenuSep()

        P2NavRow(
            icon = Icons.Rounded.TouchApp,
            title = if (s.isEn) "Gesture & UI Guide" else "操作指南",
            subtitle = if (state.hostMac) {
                if (s.isEn) "Touch gestures · keyboard · Mac keys" else "手势说明 · 键盘自定义 · Mac 按键"
            } else if (s.isEn) "Touch gestures · keyboard · gamepad" else "手势说明 · 键盘自定义 · 手柄",
            summary = if (state.touchMode == TouchMode.Direct) {
                if (s.isEn) "Direct" else "直触"
            } else {
                if (s.isEn) "Trackpad" else "触控板"
            },
            onClick = { onNavigate(ControlCenterPage.Guide) },
        )
    }
}

@Composable
private fun ControlCenterDisplayPage(
    state: RcUiState,
    canCreate: Boolean,
    onBack: () -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onSetMonitorDpi: (String, Int) -> Unit,
    onToggleRememberMonitorDpi: () -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
) {
    val s = RcL10n.current
    Column(modifier = Modifier.fillMaxWidth()) {
        val monitors = state.monitors
        val currentIndex = state.currentMonitorIndex
        P2SubHeader(title = if (state.hostMac) s.fsNavDisplayTitleMac else s.fsNavDisplayTitle, onBack = onBack)
        P2SectionLabel(s.fsAllDisplays)

        if (monitors.isEmpty()) {
            Text(
                text = s.vdNoDisplayTitle,
                color = Color(0x80EBEBF5),
                fontSize = 12.sp,
                modifier = Modifier.padding(vertical = 8.dp),
            )
        } else {
            monitors.forEachIndexed { i, m ->
                val isCurrent = i == currentIndex
                val title = s.monitorTitle(m.index, m.primary, m.isVirtual, m.slot)
                val kind = s.monitorKind(m.kind)
                val spec = buildString {
                    append("${m.width}×${m.height} · ${m.hz} Hz${m.scaleLabel}")
                    if (m.isVirtual) {
                        append(" · ${s.monVirtual}")
                        if (kind.isNotEmpty()) append(" ($kind)")
                    }
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 7.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(10.dp))
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                            ) { onSelectMonitor(i) },
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text(
                                text = title,
                                color = Color.White,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (isCurrent) {
                                Text(
                                    text = "● ${s.fsCurrentBadge}",
                                    color = Color(0xFF30D158),
                                    fontSize = 11.sp,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                )
                            }
                        }
                        Text(
                            text = spec,
                            color = Color(0x80EBEBF5),
                            fontSize = 11.sp,
                            style = TextStyle(fontFeatureSettings = "tnum"),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(top = 2.dp),
                        )
                    }

                    if (m.isVirtual && !state.hostMac) {
                        P2PillButton(
                            label = s.fsRemove,
                            danger = true,
                            onClick = { onCloseVirtualDisplay(m.id) },
                        )
                    } else {
                        P2PillButton(
                            label = if (isCurrent) s.fsInUse else s.fsSwitch,
                            primary = isCurrent,
                            onClick = { onSelectMonitor(i) },
                        )
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(6.dp))
        if (state.dpiMonitor != null && !state.hostMac) {
            MonitorDpiRow(
                state = state,
                onSet = onSetMonitorDpi,
                onToggleRememberMonitorDpi = onToggleRememberMonitorDpi,
                darkSurface = true,
            )
            Spacer(modifier = Modifier.height(6.dp))
        }
        // Full-width bottom "+ 新建虚拟屏" button
        if (!state.hostMac) Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(36.dp)
                .clip(RoundedCornerShape(999.dp))
                .background(if (canCreate) Color(0x17FFFFFF) else Color(0x0DFFFFFF))
                .border(0.9.dp, Color(0x33FFFFFF), RoundedCornerShape(999.dp))
                .alpha(if (canCreate) 1f else 0.45f)
                .then(
                    if (canCreate) {
                        Modifier.liquidPress(pressedScale = 0.97f, onClick = onOpenCreateVirtualDisplay)
                    } else {
                        Modifier
                    },
                ),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "＋ ${s.createVirtualDisplay}",
                color = Color.White,
                fontSize = 12.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun ControlCenterQualityPage(
    state: RcUiState,
    liveStats: State<LiveStats>,
    onBack: () -> Unit,
    onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
) {
    val s = RcL10n.current
    val q = state.quality
    val stats = liveStats.value
    val showRouteOption = state.ownRelayCount > 0 || state.activeDevice?.hasSelfHostedRelay == true
    val pathLabel = when (stats.pathKind) {
        "direct" -> s.statusDirect
        "relay" -> s.statusRelay
        "public" -> if (s.isEn) "Trying direct" else "等待直连"
        else -> ""
    }

    val resOptions = remember(s) {
        listOf(
            0 to s.fsAuto,
            1 to s.fsNative,
            1440 to "1440p",
            1080 to "1080p",
            720 to "720p",
        )
    }
    val fpsOptions = remember(s) {
        listOf(
            0 to s.fsAuto,
            30 to "30",
            60 to "60",
            90 to "90",
            120 to "120",
            144 to "144",
        )
    }
    val brOptions = remember(s) {
        listOf(
            0 to s.fsAuto,
            5 to "5M",
            10 to "10M",
            20 to "20M",
            40 to "40M",
            80 to "80M",
        )
    }
    val chromaOptions = remember(s) {
        listOf(
            0 to s.fsChromaSave,
            1 to s.fsChromaSharp,
        )
    }

    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsNavQualityTitle, onBack = onBack)

        P2SectionLabel(s.fsResolution)
        P2SegmentedBar(
            options = resOptions,
            selectedValue = q.resPreset,
            onSelect = { v -> onUpdateQuality { it.copy(resPreset = v) } },
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel("${s.fsFps} (fps)")
        P2SegmentedBar(
            options = fpsOptions,
            selectedValue = q.fpsPreset,
            compactText = true,
            onSelect = { v -> onUpdateQuality { it.copy(fpsPreset = v) } },
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel(s.fsBitrateLimit)
        P2SegmentedBar(
            options = brOptions,
            selectedValue = q.mbpsPreset,
            compactText = true,
            onSelect = { v -> onUpdateQuality { it.copy(mbpsPreset = v) } },
            modifier = Modifier.padding(bottom = 4.dp),
        )

        P2MenuSep()

        P2SectionLabel(s.fsChromaTitle)
        P2SegmentedBar(
            options = chromaOptions,
            selectedValue = if (q.yuv444) 1 else 0,
            onSelect = { v -> onUpdateQuality { it.copy(yuv444 = v == 1) } },
            modifier = Modifier.padding(bottom = 6.dp),
        )

        if (showRouteOption) {
            P2ToggleRow(
                title = s.fsRelayOnlyTitle,
                subtitle = if (pathLabel.isNotEmpty()) {
                    "${s.fsRelayOnlySub} · ${if (s.isEn) "Now: $pathLabel" else "当前：$pathLabel"}"
                } else {
                    s.fsRelayOnlySub
                },
                checked = q.relayOnly,
                onCheckedChange = { on -> onUpdateQuality { it.copy(relayOnly = on) } },
            )
        }

        P2ToggleRow(
            title = s.fsShowStatsHudTitle,
            checked = q.showStatsHud,
            onCheckedChange = { on -> onUpdateQuality { it.copy(showStatsHud = on) } },
        )
    }
}

@Composable
private fun ControlCenterAudioPage(
    audio: AudioState,
    onBack: () -> Unit,
    onSetLossless: (Boolean) -> Unit,
    onSetChannels: (Int) -> Unit,
) {
    val s = RcL10n.current
    val codecOptions = remember(s) {
        listOf(
            0 to s.fsAudioStd,
            1 to s.fsAudioLosslessShort,
        )
    }
    val channelOptions = remember(s) {
        listOf(
            2 to s.fsStereo,
            1 to s.fsMono,
        )
    }
    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsAudioSubTitle, onBack = onBack)

        P2SectionLabel(s.fsAudioCodec)
        P2SegmentedBar(
            options = codecOptions,
            selectedValue = if (audio.lossless) 1 else 0,
            onSelect = { onSetLossless(it == 1) },
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel(s.fsAudioChannel)
        P2SegmentedBar(
            options = channelOptions,
            selectedValue = audio.channels,
            onSelect = { onSetChannels(it) },
        )
    }
}

@Composable
private fun ControlCenterGamepadPage(
    virtualGamepadOpen: Boolean,
    gamepadDriverStatus: Int,
    gamepadDriverError: String,
    layout: VirtualGamepadLayoutConfig,
    onBack: () -> Unit,
    onToggleGamepad: (Boolean) -> Unit,
    onStartEditLayout: () -> Unit,
    onLayoutChange: (VirtualGamepadLayoutConfig) -> Unit,
    onInstallDriver: () -> Unit,
) {
    val s = RcL10n.current
    val context = LocalContext.current
    val isZh = !s.isEn
    var lastPreviewMs by remember { mutableLongStateOf(0L) }

    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsNavGamepadTitle, onBack = onBack)

        P2ToggleRow(
            title = s.fsShowGamepad,
            subtitle = s.fsShowGamepadSub,
            checked = virtualGamepadOpen,
            onCheckedChange = onToggleGamepad,
        )

        val lockForced = layout.pureGamepadMode
        P2ToggleRow(
            title = if (s.isEn) "Lock Touch (No Mouse)" else "防误触锁定（屏蔽鼠标）",
            subtitle = if (lockForced) {
                if (s.isEn) "Locked on in Pure Gamepad mode" else "纯手柄模式下强制开启，防止误触桌面"
            } else {
                if (s.isEn) "Block stray touches outside gamepad buttons" else "拦截空白区触摸，滑出按键也不会甩飞鼠标"
            },
            checked = layout.effectiveLockTouch,
            enabled = !lockForced,
            onCheckedChange = { next ->
                onLayoutChange(layout.copy(lockTouch = next))
            },
        )

        P2ToggleRow(
            title = if (s.isEn) "Pure Gamepad (Black Screen)" else "纯手柄模式（黑屏省电）",
            subtitle = if (s.isEn) "OLED black background, controls only" else "手机纯黑省电只显示按键，无线当手柄用",
            checked = layout.pureGamepadMode,
            onCheckedChange = { next ->
                onLayoutChange(layout.copy(pureGamepadMode = next))
                if (next && !virtualGamepadOpen) {
                    onToggleGamepad(true)
                }
            },
        )

        Spacer(modifier = Modifier.height(6.dp))
        P2ActionRow(
            title = s.fsEditGamepadLayout,
            trailingText = if (s.isEn) "Position · Size · Per-key feel ›" else "位置 · 大小 · 单键手感 ›",
            onClick = onStartEditLayout,
        )
        Spacer(modifier = Modifier.height(6.dp))

        // Overall transparency (0% = fully opaque, 100% = fully transparent)
        val transparency = (1f - layout.alpha).coerceIn(0f, 1f)
        val transparencyPct = (transparency * 100f).roundToInt().coerceIn(0, 100)
        P2GamepadSliderRow(
            label = s.fsGpOpacity,
            valueText = "$transparencyPct%",
            fraction = transparency,
            onFractionChange = { f ->
                onLayoutChange(layout.withAlpha(1f - f.coerceIn(0f, 1f)))
            },
        )

        Spacer(modifier = Modifier.height(6.dp))

        // Game rumble strength (0%–100% / Off) with live preview
        val rumPct = (layout.rumbleStrength * 100f).roundToInt().coerceIn(0, 100)
        P2GamepadSliderRow(
            label = s.fsGpGameRumble,
            valueText = if (rumPct == 0) (if (s.isEn) "Off" else "关") else "$rumPct%",
            fraction = layout.rumbleStrength.coerceIn(0f, 1f),
            onFractionChange = { f ->
                val updated = layout.withRumbleStrength(f)
                onLayoutChange(updated)
                val now = SystemClock.elapsedRealtime()
                if (f > 0.01f && now - lastPreviewMs >= 160L) {
                    lastPreviewMs = now
                    VirtualGamepadHaptics.playRumblePreview(context, f)
                }
            },
        )

        P2MenuSep()

        // Real ViGEmBus driver status row
        val driverSub = when (gamepadDriverStatus) {
            GDRIVER_INSTALLED -> s.fsGpDriverReadySub
            GDRIVER_NOT_INSTALLED -> s.fsGpDriverMissingSub
            GDRIVER_INSTALLING -> s.fsGpDriverInstallingSub
            GDRIVER_FAILED -> gamepadDriverError.ifBlank { s.fsGpDriverFailedSub }
            else -> s.fsGpDriverUnknownSub
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = s.fsGpDriverTitle,
                    color = Color.White,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = driverSub,
                    color = if (gamepadDriverStatus == GDRIVER_FAILED) Color(0xFFFF6961) else Color(0x80EBEBF5),
                    fontSize = 11.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 2.dp),
                )
            }
            when (gamepadDriverStatus) {
                GDRIVER_INSTALLED -> {
                    P2StatusBadge(text = s.fsGpDriverReadyBadge, accentGreen = true)
                }
                GDRIVER_NOT_INSTALLED -> {
                    P2PillButton(
                        label = s.btnInstallGamepadDriver,
                        primary = true,
                        onClick = onInstallDriver,
                    )
                }
                GDRIVER_INSTALLING -> {
                    Box(
                        modifier = Modifier
                            .height(28.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color(0x14FFFFFF))
                            .border(0.75.dp, Color(0x1FFFFFFF), RoundedCornerShape(999.dp))
                            .padding(horizontal = 12.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        CircularProgressIndicator(
                            color = Color.White,
                            strokeWidth = 2.dp,
                            modifier = Modifier.size(14.dp),
                        )
                    }
                }
                GDRIVER_FAILED -> {
                    P2PillButton(
                        label = s.retry,
                        danger = true,
                        onClick = onInstallDriver,
                    )
                }
                else -> {
                    P2StatusBadge(text = s.fsGpDriverOldBadge, accentGreen = false)
                }
            }
        }
    }
}

@Composable
private fun ControlCenterSecurityPage(
    state: RcUiState,
    onBack: () -> Unit,
    onTogglePrivacyScreen: () -> Unit,
    onToggleAutoPrivacy: () -> Unit,
    onToggleLockOnDisconnect: () -> Unit,
    onSendCtrlAltDel: () -> Unit,
    onDisconnect: () -> Unit,
    onShowToast: (String) -> Unit,
) {
    val s = RcL10n.current
    val canTogglePrivacy = state.sessionPhase == SessionPhase.Connected &&
        state.privacyAllowed &&
        state.pendingPrivacy == null
    val lockForced = state.privacyScreen
    val privacySub = when {
        !state.privacyAllowed -> s.privacyNoPerm
        state.pendingPrivacy == true -> s.privacyStarting
        state.pendingPrivacy == false -> s.privacyStopping
        state.privacyScreen -> s.privacyOnDesc
        else -> s.privacyOffDesc
    }

    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsNavSecurityTitle, onBack = onBack)

        P2ToggleRow(
            title = s.privacyScreen,
            subtitle = privacySub,
            checked = state.pendingPrivacy ?: state.privacyScreen,
            enabled = canTogglePrivacy,
            onCheckedChange = { onTogglePrivacyScreen() },
        )

        P2ToggleRow(
            title = s.privacyAutoEnable,
            subtitle = if (s.isEn) "Auto-enable privacy screen next time you connect" else "下次连入该主机时自动启用隐私屏",
            checked = state.vdisplayPref.autoPrivacy,
            enabled = state.privacyAllowed,
            onCheckedChange = { onToggleAutoPrivacy() },
        )

        P2ToggleRow(
            title = s.lockOnDisconnect,
            subtitle = when {
                lockForced -> s.fsPrivacyForcedLockSub
                state.hostMac -> s.fsLockOnDiscMacSub
                else -> s.fsLockOnDiscNormalSub
            },
            checked = state.vdisplayPref.lockOnDisconnect || lockForced,
            enabled = state.privacyAllowed && !lockForced,
            lockedBadge = if (lockForced) s.fsPrivacyLockedBadge else null,
            onDisabledClick = if (lockForced) {
                { onShowToast(s.fsPrivacyForcedLockSub) }
            } else {
                null
            },
            onCheckedChange = { onToggleLockOnDisconnect() },
        )

        P2MenuSep()

        if (state.hostMac) {
            P2ActionRow(
                title = s.fsForceQuitMac,
                trailingText = "⌥⌘Esc",
                onClick = onSendCtrlAltDel,
            )
        } else {
            P2ActionRow(
                title = s.fsSendCtrlAltDel,
                trailingText = s.fsSecurityScreenHint,
                onClick = onSendCtrlAltDel,
            )
        }
        Spacer(modifier = Modifier.height(6.dp))
        P2ActionRow(
            title = s.fsDisconnectRemote,
            danger = true,
            trailingIcon = Icons.Rounded.PowerSettingsNew,
            onClick = onDisconnect,
        )
    }
}

@Composable
private fun P2SubHeader(
    title: String,
    onBack: () -> Unit,
) {
    val s = RcL10n.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier
                .height(26.dp)
                .clip(RoundedCornerShape(999.dp))
                .background(Color(0x1AFFFFFF))
                .border(0.75.dp, Color(0x1AFFFFFF), RoundedCornerShape(999.dp))
                .liquidPress(pressedScale = 0.94f, onClick = onBack)
                .padding(start = 5.dp, end = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowLeft,
                contentDescription = null,
                tint = Color.White,
                modifier = Modifier.size(15.dp),
            )
            Text(
                text = s.back,
                color = Color.White,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )
        }
        Text(
            text = title,
            color = Color.White,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
    P2MenuSep(verticalPadding = 0.dp)
    Spacer(modifier = Modifier.height(10.dp))
}

@Composable
private fun P2SubHeaderLinkRow(
    left: String,
    right: String,
    onRightClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 2.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = left,
            color = Color(0x8FEBEBF5),
            fontSize = 11.5.sp,
            lineHeight = 14.sp,
            fontWeight = FontWeight.Normal,
            maxLines = 1,
        )
        Spacer(modifier = Modifier.weight(1f))
        Row(
            modifier = Modifier
                .clip(RoundedCornerShape(999.dp))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = onRightClick,
                )
                .padding(horizontal = 2.dp, vertical = 1.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = right,
                color = Color(0xBDFFFFFF),
                fontSize = 11.5.sp,
                lineHeight = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 176.dp),
            )
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = Color(0x94FFFFFF),
                modifier = Modifier.size(14.dp),
            )
        }
    }
}

@Composable
private fun P2SectionLabel(text: String) {
    Text(
        text = text,
        color = Color(0x8FEBEBF5),
        fontSize = 11.5.sp,
        lineHeight = 14.sp,
        fontWeight = FontWeight.Normal,
        maxLines = 1,
        modifier = Modifier.padding(start = 2.dp, bottom = 4.dp),
    )
}

@Composable
private fun P2MenuSep(verticalPadding: Dp = 6.dp) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = verticalPadding)
            .height(0.75.dp)
            .background(Color(0x17FFFFFF)),
    )
}

@Composable
private fun P2NavRow(
    icon: ImageVector,
    title: String,
    subtitle: String,
    summary: String,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .liquidPress(pressedScale = 0.98f, onClick = onClick)
            .padding(horizontal = 4.dp, vertical = 5.5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        Box(
            modifier = Modifier
                .size(26.dp)
                .clip(CircleShape)
                .background(Color(0x17FFFFFF)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = Color(0xE6FFFFFF),
                modifier = Modifier.size(14.dp),
            )
        }
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = title,
                color = Color.White,
                fontSize = 13.sp,
                lineHeight = 16.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = subtitle,
                color = Color(0x80EBEBF5),
                fontSize = 10.5.sp,
                lineHeight = 13.5.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = summary,
                color = Color(0x94EBEBF5),
                fontSize = 11.5.sp,
                lineHeight = 14.sp,
                maxLines = 1,
            )
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = Color(0x8CEBEBF5),
                modifier = Modifier.size(14.dp),
            )
        }
    }
}

@Composable
private fun P2ToggleRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    subtitle: String? = null,
    enabled: Boolean = true,
    lockedBadge: String? = null,
    onDisabledClick: (() -> Unit)? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .alpha(if (enabled || lockedBadge != null) 1f else 0.55f)
            .then(
                if (!enabled && onDisabledClick != null) {
                    Modifier.clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = onDisabledClick,
                    )
                } else {
                    Modifier
                },
            )
            .padding(horizontal = 2.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = title,
                    color = Color.White,
                    fontSize = 13.sp,
                    lineHeight = 16.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (lockedBadge != null) {
                    Row(
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color(0x1AFFFFFF))
                            .padding(horizontal = 7.dp, vertical = 2.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Lock,
                            contentDescription = null,
                            tint = Color(0xC7FFFFFF),
                            modifier = Modifier.size(10.dp),
                        )
                        Text(
                            text = lockedBadge,
                            color = Color(0xC7FFFFFF),
                            fontSize = 10.sp,
                            lineHeight = 12.sp,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                        )
                    }
                }
            }
            if (!subtitle.isNullOrEmpty()) {
                Text(
                    text = subtitle,
                    color = Color(0x80EBEBF5),
                    fontSize = 10.5.sp,
                    lineHeight = 13.5.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 1.dp),
                )
            }
        }
        P2Switch(
            checked = checked,
            enabled = enabled,
            onCheckedChange = onCheckedChange,
            onDisabledClick = onDisabledClick,
        )
    }
}

@Composable
private fun P2ActionRow(
    title: String,
    trailingText: String? = null,
    trailingIcon: ImageVector? = null,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val bg = if (danger) Color(0x14FF453A) else Color(0x0FFFFFFF)
    val border = if (danger) Color(0x33FF453A) else Color(0x14FFFFFF)
    val contentColor = if (danger) Color(0xFFFF6961) else Color.White

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(bg)
            .border(0.75.dp, border, RoundedCornerShape(14.dp))
            .liquidPress(pressedScale = 0.98f, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = title,
            color = contentColor,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (trailingText != null) {
            Text(
                text = trailingText,
                color = contentColor.copy(alpha = 0.58f),
                fontSize = 11.5.sp,
                maxLines = 1,
            )
        }
        if (trailingIcon != null) {
            Icon(
                imageVector = trailingIcon,
                contentDescription = null,
                tint = contentColor,
                modifier = Modifier.size(16.dp),
            )
        }
    }
}

@Composable
private fun P2PillButton(
    label: String,
    primary: Boolean = false,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val bg = when {
        primary -> Color.White
        danger -> Color(0x1FFF453A)
        else -> Color(0x1FFFFFFF)
    }
    val border = when {
        primary -> Color.White
        danger -> Color(0x3DFF453A)
        else -> Color(0x24FFFFFF)
    }
    val textColor = when {
        primary -> Color(0xFF111111)
        danger -> Color(0xFFFF6961)
        else -> Color.White
    }
    Box(
        modifier = Modifier
            .height(28.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .border(0.75.dp, border, RoundedCornerShape(999.dp))
            .liquidPress(pressedScale = 0.94f, onClick = onClick)
            .padding(horizontal = 11.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = textColor,
            fontSize = 11.5.sp,
            fontWeight = if (primary) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
        )
    }
}

@Composable
private fun P2StatusBadge(
    text: String,
    accentGreen: Boolean,
) {
    val bg = if (accentGreen) Color(0x1F30D158) else Color(0x14FFFFFF)
    val border = if (accentGreen) Color(0x4030D158) else Color(0x1FFFFFFF)
    val color = if (accentGreen) Color(0xFF30D158) else Color(0xD1EBEBF5)
    Box(
        modifier = Modifier
            .height(26.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .border(0.75.dp, border, RoundedCornerShape(999.dp))
            .padding(horizontal = 11.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            color = color,
            fontSize = 11.5.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
        )
    }
}

@Composable
private fun P2Switch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    enabled: Boolean = true,
    onDisabledClick: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val haptics = LocalHapticFeedback.current
    val trackW = 36.dp
    val trackH = 20.dp
    val pad = 2.dp
    val knobSize = 16.dp
    val track by animateColorAsState(
        targetValue = if (checked) Color(0xE8FFFFFF) else Color(0x22FFFFFF),
        animationSpec = tween(180),
        label = "p2SwitchTrack",
    )
    val rim by animateColorAsState(
        targetValue = if (checked) Color(0x00FFFFFF) else Color(0x2AFFFFFF),
        animationSpec = tween(180),
        label = "p2SwitchRim",
    )
    val knobColor by animateColorAsState(
        targetValue = if (checked) Color(0xFF18191D) else Color(0xB8FFFFFF),
        animationSpec = tween(180),
        label = "p2SwitchKnobColor",
    )
    val knobX by animateDpAsState(
        targetValue = if (checked) trackW - pad * 2 - knobSize else 0.dp,
        animationSpec = spring(dampingRatio = 0.72f, stiffness = 460f),
        label = "p2SwitchKnobX",
    )
    Box(
        modifier = modifier
            .size(width = trackW, height = trackH)
            .alpha(if (enabled) 1f else 0.68f)
            .clip(CircleShape)
            .background(track)
            .border(0.75.dp, rim, CircleShape)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
            ) {
                if (enabled) {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    onCheckedChange(!checked)
                } else {
                    onDisabledClick?.invoke()
                }
            }
            .padding(pad),
    ) {
        Box(
            modifier = Modifier
                .offset(x = knobX)
                .size(knobSize)
                .clip(CircleShape)
                .background(knobColor),
        )
    }
}

@Composable
private fun P2SegmentedBar(
    options: List<Pair<Int, String>>,
    selectedValue: Int,
    onSelect: (Int) -> Unit,
    compactText: Boolean = false,
    modifier: Modifier = Modifier,
) {
    if (options.isEmpty()) return
    val currentOnSelect by rememberUpdatedState(onSelect)
    val haptics = LocalHapticFeedback.current
    val selectedIndex = options.indexOfFirst { it.first == selectedValue }.coerceAtLeast(0)
    val thumbPosState = animateFloatAsState(
        targetValue = selectedIndex.toFloat(),
        animationSpec = spring(dampingRatio = 0.85f, stiffness = Spring.StiffnessMediumLow),
        label = "p2SegThumb",
    )
    val pillShape = RoundedCornerShape(999.dp)
    BoxWithConstraints(
        modifier = modifier
            .fillMaxWidth()
            .height(34.dp)
            .clip(pillShape)
            .background(Color(0x13FFFFFF))
            .border(0.75.dp, Color(0x17FFFFFF), pillShape)
            .padding(3.dp),
    ) {
        val segW = maxWidth / options.size
        Box(
            modifier = Modifier
                .offset { IntOffset((segW.toPx() * thumbPosState.value).roundToInt(), 0) }
                .width(segW)
                .fillMaxHeight()
                .clip(pillShape)
                .background(
                    Brush.verticalGradient(
                        listOf(Color(0x42FFFFFF), Color(0x24FFFFFF)),
                    ),
                )
                .border(0.75.dp, Color(0x38FFFFFF), pillShape),
        )
        Row(modifier = Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
            options.forEachIndexed { i, (value, label) ->
                key(value) {
                    val selected = i == selectedIndex
                    val showSep = i > 0 && i != selectedIndex && i - 1 != selectedIndex
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                            ) {
                                if (!selected) {
                                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                    currentOnSelect(value)
                                }
                            }
                            .padding(horizontal = 3.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        if (showSep) {
                            Box(
                                modifier = Modifier
                                    .align(Alignment.CenterStart)
                                    .width(0.75.dp)
                                    .height(14.dp)
                                    .background(Color(0x1FFFFFFF)),
                            )
                        }
                        Text(
                            text = label,
                            color = if (selected) Color.White else Color(0xADFFFFFF),
                            fontSize = if (compactText) 11.sp else 11.5.sp,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun P2AudioSliderRow(
    label: String,
    volume: Int,
    active: Boolean,
    mutedAccent: Color,
    onToggleMute: () -> Unit,
    onSetVolume: (Int, Boolean) -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val currentOnSetVolume by rememberUpdatedState(onSetVolume)
    var dragging by remember { mutableStateOf(false) }
    var dragFraction by remember { mutableFloatStateOf(volume / 100f) }

    val shownVolume = if (dragging) (dragFraction * 100f).roundToInt().coerceIn(0, 100) else volume
    val activeFraction = if (dragging) dragFraction.coerceIn(0f, 1f) else (volume / 100f).coerceIn(0f, 1f)
    val isNowActive = if (dragging) shownVolume > 0 else active

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .size(24.dp)
                .clip(CircleShape)
                .liquidPress(pressedScale = 0.88f, onClick = onToggleMute),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = if (isNowActive) {
                    Icons.AutoMirrored.Rounded.VolumeUp
                } else {
                    Icons.AutoMirrored.Rounded.VolumeOff
                },
                contentDescription = label,
                tint = if (isNowActive) RcInk.primary else mutedAccent,
                modifier = Modifier.size(15.dp),
            )
        }
        Text(
            text = label,
            color = Color(0xB8EBEBF5),
            fontSize = 11.5.sp,
            lineHeight = 14.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.width(62.dp),
        )
        P2Slider(
            fraction = activeFraction,
            dragging = dragging,
            accentColor = if (isNowActive) Color(0xFFF5F5F7) else mutedAccent,
            onDragStart = { frac ->
                dragging = true
                dragFraction = frac
                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                currentOnSetVolume((frac * 100f).roundToInt().coerceIn(0, 100), false)
            },
            onDragMove = { frac, changed ->
                dragFraction = frac
                if (changed) {
                    currentOnSetVolume((frac * 100f).roundToInt().coerceIn(0, 100), false)
                }
            },
            onDragEnd = { frac ->
                dragging = false
                dragFraction = frac
                currentOnSetVolume((frac * 100f).roundToInt().coerceIn(0, 100), true)
            },
            modifier = Modifier.weight(1f),
        )
        Text(
            text = "$shownVolume%",
            color = RcInk.primary,
            fontSize = 11.5.sp,
            lineHeight = 14.sp,
            style = TextStyle(fontFeatureSettings = "tnum"),
            textAlign = TextAlign.End,
            maxLines = 1,
            modifier = Modifier.width(34.dp),
        )
    }
}

@Composable
private fun P2GamepadSliderRow(
    label: String,
    valueText: String,
    fraction: Float,
    onFractionChange: (Float) -> Unit,
) {
    val currentOnChange by rememberUpdatedState(onFractionChange)
    var dragging by remember { mutableStateOf(false) }

    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            text = label,
            color = Color(0x8FEBEBF5),
            fontSize = 11.5.sp,
            modifier = Modifier.padding(start = 2.dp),
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            P2Slider(
                fraction = fraction,
                dragging = dragging,
                accentColor = Color(0xFFF5F5F7),
                onDragStart = { frac ->
                    dragging = true
                    currentOnChange(frac)
                },
                onDragMove = { frac, _ ->
                    currentOnChange(frac)
                },
                onDragEnd = { frac ->
                    dragging = false
                    currentOnChange(frac)
                },
                modifier = Modifier.weight(1f),
            )
            Text(
                text = valueText,
                color = RcInk.primary,
                fontSize = 12.sp,
                style = TextStyle(fontFeatureSettings = "tnum"),
                textAlign = TextAlign.End,
                maxLines = 1,
                modifier = Modifier.width(36.dp),
            )
        }
    }
}

@Composable
internal fun P2Slider(
    fraction: Float,
    dragging: Boolean,
    accentColor: Color,
    onDragStart: (Float) -> Unit,
    onDragMove: (Float, Boolean) -> Unit,
    onDragEnd: (Float) -> Unit,
    modifier: Modifier = Modifier,
) {
    val thumbSize = 17.dp
    val trackHeight = 4.dp
    val density = LocalDensity.current
    val thumbRadiusPx = with(density) { (thumbSize / 2).toPx() }
    val currentOnStart by rememberUpdatedState(onDragStart)
    val currentOnMove by rememberUpdatedState(onDragMove)
    val currentOnEnd by rememberUpdatedState(onDragEnd)
    val thumbScale by animateFloatAsState(
        targetValue = if (dragging) 1.12f else 1f,
        animationSpec = spring(dampingRatio = 0.8f, stiffness = Spring.StiffnessMediumLow),
        label = "p2SliderThumb",
    )

    BoxWithConstraints(
        modifier = modifier
            .height(28.dp)
            .pointerInput(thumbRadiusPx) {
                fun xToFraction(xPx: Float): Float {
                    val travel = (size.width.toFloat() - 2f * thumbRadiusPx).coerceAtLeast(1f)
                    return ((xPx - thumbRadiusPx) / travel).coerceIn(0f, 1f)
                }

                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    var lastFrac = xToFraction(down.position.x)
                    var lastPct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)
                    currentOnStart(lastFrac)
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id }
                                ?: event.changes.firstOrNull()
                                ?: break
                            if (!change.pressed) {
                                change.consume()
                                break
                            }
                            if (change.positionChange() != Offset.Zero) {
                                change.consume()
                                lastFrac = xToFraction(change.position.x)
                                val pct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)
                                val changed = pct != lastPct
                                lastPct = pct
                                currentOnMove(lastFrac, changed)
                            }
                        }
                    } finally {
                        currentOnEnd(lastFrac)
                    }
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        val clamped = fraction.coerceIn(0f, 1f)
        val usableWidth = (maxWidth - thumbSize).coerceAtLeast(0.dp)

        Canvas(
            modifier = Modifier
                .fillMaxWidth()
                .height(trackHeight)
                .align(Alignment.Center),
        ) {
            val r = size.height / 2f
            drawRoundRect(
                color = RcInk.fill,
                cornerRadius = CornerRadius(r, r),
                size = size,
            )
            val travelPx = (size.width - 2f * thumbRadiusPx).coerceAtLeast(0f)
            val fillWidth = (thumbRadiusPx + travelPx * clamped).coerceIn(0f, size.width)
            if (clamped > 0f && fillWidth > 0f) {
                drawRoundRect(
                    color = accentColor,
                    cornerRadius = CornerRadius(r, r),
                    size = Size(fillWidth, size.height),
                )
            }
        }

        Box(
            modifier = Modifier
                .offset(x = usableWidth * clamped)
                .size(thumbSize)
                .scale(thumbScale)
                .shadow(3.dp, CircleShape)
                .clip(CircleShape)
                .background(Color.White),
        )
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
