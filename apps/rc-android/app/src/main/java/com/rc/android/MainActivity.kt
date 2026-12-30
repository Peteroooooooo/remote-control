package com.rc.android

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import android.Manifest
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.os.Build
import android.content.res.Configuration
import android.hardware.SensorManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.OrientationEventListener
import android.view.WindowManager
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.ExperimentalAnimationApi
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.updateTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.rc.android.input.GameMouseCapture
import com.rc.android.model.AppLayer
import com.rc.android.model.FullscreenOrientation
import com.rc.android.model.SessionPhase
import com.rc.android.model.ThemeMode
import com.rc.android.model.backLeavesAtOnce
import com.rc.android.state.RcViewModel
import com.rc.android.ui.MobileUiStrings
import com.rc.android.ui.usesChinese
import com.rc.android.ui.AmbientWallpaperBackground
import com.rc.android.ui.CreateVirtualDisplayOverlay
import com.rc.android.ui.DevicesScreen
import com.rc.android.ui.FileShareTarget
import com.rc.android.ui.FloatingGlass
import com.rc.android.ui.FullscreenScreen
import com.rc.android.ui.HubScreen
import com.rc.android.ui.IosNavEasing
import com.rc.android.ui.IncomingTextBanner
import com.rc.android.ui.QrScannerScreen
import com.rc.android.ui.ReleaseNotesOverlay
import com.rc.android.ui.TextPreviewSheet
import com.rc.android.update.ReleaseNotesPayload
import com.rc.android.update.ReleaseNotesStore
import com.rc.android.ui.RcTheme
import com.rc.android.ui.RcThemeColors
import com.rc.android.ui.LocalFeedbackPrefs
import com.rc.android.ui.SettingsScreen
import com.rc.android.ui.liquidPress

internal fun shouldHandleMouseBackKey(scanCode: Int, keyboardType: Int): Boolean =
    scanCode != 1 && keyboardType != InputDevice.KEYBOARD_TYPE_ALPHABETIC

private data class HeroZoomState(
    val entering: Boolean,
    val image: ImageBitmap,
    val startRect: Rect,
    val endRect: Rect,
    val orientation: Int,
    val token: Int,
    val baseFrameSignal: Int,
)

private fun computeFullscreenVideoRect(
    rootSize: IntSize,
    streamW: Int,
    streamH: Int,
): Rect {
    val rw = rootSize.width.toFloat()
    val rh = rootSize.height.toFloat()
    if (rw <= 0f || rh <= 0f) return Rect.Zero
    if (streamW <= 0 || streamH <= 0) return Rect(0f, 0f, rw, rh)
    val viewAspect = rw / rh
    val streamAspect = streamW.toFloat() / streamH.toFloat()
    return if (streamAspect > viewAspect) {
        val h = rw / streamAspect
        val top = (rh - h) * 0.5f
        Rect(0f, top, rw, top + h)
    } else {
        val w = rh * streamAspect
        val left = (rw - w) * 0.5f
        Rect(left, 0f, left + w, rh)
    }
}

@Composable
private fun HeroZoomOverlay(
    hero: HeroZoomState,
    liveHubBounds: Rect,
    getFullscreenFirstFrameSignal: () -> Int,
    getHubFirstFrameSignal: () -> Int,
    onChromeProgress: (Float) -> Unit,
    onCommitEnterFullscreen: () -> Unit,
    onRevealHubVideo: () -> Unit,
    onFinished: (Int) -> Unit,
) {
    val density = LocalDensity.current
    val progress = remember(hero.token) { Animatable(0f) }
    val overlayAlpha = remember(hero.token) { Animatable(1f) }
    val latestOnChromeProgress by rememberUpdatedState(onChromeProgress)
    val latestCommitEnter by rememberUpdatedState(onCommitEnterFullscreen)
    val latestOnRevealHubVideo by rememberUpdatedState(onRevealHubVideo)
    val latestOnFinished by rememberUpdatedState(onFinished)

    LaunchedEffect(hero.token) {
        if (hero.entering) {
            var committed = false
            var beforeSig = 0
            progress.animateTo(1f, tween(280, easing = IosNavEasing)) {
                val p = value
                latestOnChromeProgress((p * 1.45f).coerceIn(0f, 1f))
                if (!committed && p >= 0.78f) {
                    committed = true
                    beforeSig = getFullscreenFirstFrameSignal()
                    latestCommitEnter()
                }
            }
            if (!committed) {
                beforeSig = getFullscreenFirstFrameSignal()
                latestCommitEnter()
            }
            if (getFullscreenFirstFrameSignal() <= beforeSig) {
                withTimeoutOrNull(180L) {
                    snapshotFlow { getFullscreenFirstFrameSignal() }.first { it > beforeSig }
                }
            }
            overlayAlpha.animateTo(0f, tween(60))
            latestOnChromeProgress(0f)
            latestOnFinished(hero.token)
        } else {
            val beforeHubSig = hero.baseFrameSignal
            latestOnChromeProgress(1f)
            progress.animateTo(1f, tween(280, easing = IosNavEasing)) {
                val p = value
                latestOnChromeProgress(1f - ((p - 0.12f) / 0.88f).coerceIn(0f, 1f))
            }
            if (getHubFirstFrameSignal() <= beforeHubSig) {
                withTimeoutOrNull(60L) {
                    snapshotFlow { getHubFirstFrameSignal() }.first { it > beforeHubSig }
                }
            }
            latestOnRevealHubVideo()
            overlayAlpha.animateTo(0f, tween(50))
            latestOnChromeProgress(0f)
            latestOnFinished(hero.token)
        }
    }

    val targetRect = if (!hero.entering && liveHubBounds.width > 10f && liveHubBounds.height > 10f) {
        liveHubBounds
    } else {
        hero.endRect
    }
    val baseRect = if (hero.entering) targetRect else hero.startRect
    val baseW = baseRect.width.coerceAtLeast(1f)
    val baseH = baseRect.height.coerceAtLeast(1f)
    val corner14Px = with(density) { 14.dp.toPx() }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .graphicsLayer { alpha = overlayAlpha.value },
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer {
                    val p = progress.value
                    alpha = if (hero.entering) {
                        p.coerceIn(0f, 1f)
                    } else {
                        (1f - p * 1.25f).coerceIn(0f, 1f)
                    }
                }
                .background(Color.Black),
        )
        Image(
            bitmap = hero.image,
            contentDescription = null,
            contentScale = ContentScale.FillBounds,
            modifier = Modifier
                .offset { IntOffset(baseRect.left.roundToInt(), baseRect.top.roundToInt()) }
                .size(
                    width = with(density) { baseW.toDp() },
                    height = with(density) { baseH.toDp() },
                )
                .graphicsLayer {
                    val p = progress.value
                    val curLeft = hero.startRect.left + (targetRect.left - hero.startRect.left) * p
                    val curTop = hero.startRect.top + (targetRect.top - hero.startRect.top) * p
                    val curW = (hero.startRect.width + (targetRect.width - hero.startRect.width) * p).coerceAtLeast(1f)
                    val curH = (hero.startRect.height + (targetRect.height - hero.startRect.height) * p).coerceAtLeast(1f)
                    transformOrigin = TransformOrigin(0f, 0f)
                    translationX = curLeft - baseRect.left
                    translationY = curTop - baseRect.top
                    val sx = (curW / baseW).coerceAtLeast(0.01f)
                    val sy = (curH / baseH).coerceAtLeast(0.01f)
                    scaleX = sx
                    scaleY = sy
                    val clampedP = p.coerceIn(0f, 1f)
                    val cornerPx = if (hero.entering) corner14Px * (1f - clampedP) else corner14Px * clampedP
                    val avgScale = ((sx + sy) * 0.5f).coerceAtLeast(0.05f)
                    clip = true
                    shape = RoundedCornerShape(cornerPx / avgScale)
                },
        )
    }
}

class MainActivity : ComponentActivity() {
    private val vm: RcViewModel by viewModels()
    private var invalidateImeInteraction: (() -> Unit)? = null
    private var canForwardHardwareKey: (() -> Boolean)? = null
    private val gameMouse by lazy { GameMouseCapture(vm) }
    private var gameMouseHotkeyDownTime = -1L
    private val escReleaseHandler = Handler(Looper.getMainLooper())
    private val escHoldRelease = Runnable {
        if (gameMouse.armed) gameMouse.releaseByUser()
    }
    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    @OptIn(ExperimentalAnimationApi::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(
                android.graphics.Color.TRANSPARENT,
                android.graphics.Color.TRANSPARENT,
            ),
            navigationBarStyle = SystemBarStyle.auto(
                android.graphics.Color.TRANSPARENT,
                android.graphics.Color.TRANSPARENT,
            ),
        )
        vm.ensureInitialized(this)
        if (savedInstanceState == null && intent.flags and android.content.Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            vm.handleTransferIntent(this, intent)
        }
        // The "正在控制 X" notification (its 断开 button) needs this on Android 13+.
        vm.askNotificationPermission = {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            ) {
                notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }

        window.setBackgroundDrawable(null)
        setContent {
            val state by vm.ui.collectAsState()
            // Passed down as State and read only where shown, so 4 Hz updates skip this tree.
            val liveStats = vm.liveStats.collectAsState()
            val updater = remember { vm.updater(this@MainActivity) }
            val updatePhase by updater.phase.collectAsState()
            val updateChannel by updater.channel.collectAsState()
            var settingsOpen by remember { mutableStateOf(false) }
            var qrScannerOpen by remember { mutableStateOf(false) }
            var relayScanReceiver by remember { mutableStateOf<((String) -> Unit)?>(null) }
            var pendingRoom by remember { mutableStateOf<com.rc.android.model.EasyTierRoom?>(null) }
            var openAddSheetTrigger by remember { mutableIntStateOf(0) }
            var postUpdateNotes by remember { mutableStateOf<ReleaseNotesPayload?>(null) }
            var manualReleaseNotes by remember { mutableStateOf<ReleaseNotesPayload?>(null) }
            val config = LocalConfiguration.current
            val systemDark = isSystemInDarkTheme()
            val isDark = when (state.themeMode) {
                ThemeMode.Light -> false
                ThemeMode.Dark -> true
                ThemeMode.System -> systemDark
            }
            val zh = remember(state.appLanguage, config) { state.appLanguage.usesChinese() }
            fun previewRoom(code: String) {
                pendingRoom = vm.decodeRoom(code)
                if (pendingRoom == null) vm.showToast(if (zh) "房间码无效" else "Invalid room code")
            }
            fun importOrPaste(code: String, showToastResult: Boolean = false) {
                if (code.startsWith("rcet1:")) previewRoom(code)
                else vm.pasteCode(code, showToastResult)
            }
            pendingRoom?.let { room ->
                androidx.compose.material3.AlertDialog(
                    onDismissRequest = { pendingRoom = null },
                    title = { Text(if (!zh) "Import EasyTier room?" else "导入 EasyTier 房间？") },
                    text = { Text(buildString {
                        room.relayPeer?.let {
                            appendLine(if (zh) "导入即允许直连失败时经此自建节点中转音视频：" else
                                "Importing allows media to use this self-hosted relay if direct connection fails:")
                            appendLine(it.line)
                            appendLine()
                        } ?: appendLine(if (zh) "仅直连：未授权备用中继。" else "Direct only: no fallback relay authorized.")
                        appendLine(room.name)
                        room.peers.forEach { appendLine(it.line) }
                        append(if (room.secureMode) (if (zh) "安全模式：开" else "Secure mode: on")
                            else (if (zh) "安全模式：关" else "Secure mode: off"))
                    }) },
                    confirmButton = { androidx.compose.material3.TextButton(onClick = {
                        if (!vm.saveRoom(room, state.easyTier.enabled)) vm.showToast(if (!zh) "Could not save the EasyTier room." else "无法保存 EasyTier 房间。")
                        pendingRoom = null
                    }) { Text(if (!zh) "Import" else "导入") } },
                    dismissButton = { androidx.compose.material3.TextButton(onClick = { pendingRoom = null }) { Text(MobileUiStrings.commonCancel(zh)) } },
                )
            }
            LaunchedEffect(Unit) {
                postUpdateNotes = withContext(Dispatchers.IO) {
                    ReleaseNotesStore.pendingOnLaunch(
                        context = this@MainActivity,
                        currentVersion = updater.currentVersion,
                        currentCode = updater.currentCode,
                        isEn = !zh,
                    )
                }
            }
            val fullscreenMenuOpen = state.controlPage != null
            var lastHubBackMs by remember { mutableLongStateOf(0L) }
            var prevLayer by remember { mutableStateOf(state.layer) }
            var hubInheritedLandscape by remember { mutableStateOf(false) }
            var hubVideoBounds by remember { mutableStateOf(Rect.Zero) }
            var hubEnterCapture by remember { mutableStateOf<(() -> android.graphics.Bitmap?)?>(null) }
            var fullscreenExitCapture by remember { mutableStateOf<((((android.graphics.Bitmap?) -> Unit) -> Unit)?)>(null) }
            var heroState by remember { mutableStateOf<HeroZoomState?>(null) }
            var heroHideHubVideo by remember { mutableStateOf(false) }
            val heroChromeProgress = remember { mutableFloatStateOf(0f) }
            var heroToken by remember { mutableIntStateOf(0) }
            var exitCaptureInFlight by remember { mutableStateOf(false) }
            var fullscreenFirstFrameSignal by remember { mutableIntStateOf(0) }
            var hubFirstFrameSignal by remember { mutableIntStateOf(0) }
            var rootSize by remember { mutableStateOf(IntSize.Zero) }

            LaunchedEffect(heroState, state.layer) {
                if (heroState == null && state.layer == AppLayer.Hub) {
                    heroHideHubVideo = false
                    heroChromeProgress.floatValue = 0f
                }
            }

            LaunchedEffect(config.orientation, state.sessionPhase, state.layer) {
                if (state.layer != AppLayer.Fullscreen) {
                    exitCaptureInFlight = false
                }
                val active = heroState ?: return@LaunchedEffect
                if (config.orientation != active.orientation ||
                    state.sessionPhase != SessionPhase.Connected ||
                    state.layer == AppLayer.Devices
                ) {
                    heroState = null
                    heroHideHubVideo = false
                    heroChromeProgress.floatValue = 0f
                }
            }

            fun requestEnterFullscreen() {
                val willRotate = (state.fullscreenOrientation == FullscreenOrientation.Landscape &&
                    config.orientation != Configuration.ORIENTATION_LANDSCAPE) ||
                    (state.fullscreenOrientation == FullscreenOrientation.Portrait &&
                        config.orientation != Configuration.ORIENTATION_PORTRAIT)
                val eligible = heroState == null &&
                    state.hasFirstFrame &&
                    state.sessionPhase == SessionPhase.Connected &&
                    hubVideoBounds.width > 10f &&
                    hubVideoBounds.height > 10f &&
                    rootSize.width > 0 &&
                    rootSize.height > 0 &&
                    !willRotate
                val bmp = if (eligible) hubEnterCapture?.invoke() else null
                if (bmp == null) {
                    vm.enterFullscreen()
                    return
                }
                heroToken += 1
                heroHideHubVideo = true
                heroState = HeroZoomState(
                    entering = true,
                    image = bmp.asImageBitmap(),
                    startRect = hubVideoBounds,
                    endRect = computeFullscreenVideoRect(rootSize, state.streamMeta.width, state.streamMeta.height),
                    orientation = config.orientation,
                    token = heroToken,
                    baseFrameSignal = fullscreenFirstFrameSignal,
                )
            }

            fun requestReturnToHub() {
                if (exitCaptureInFlight) return
                val capture = fullscreenExitCapture
                val eligible = heroState == null &&
                    state.hasFirstFrame &&
                    state.sessionPhase == SessionPhase.Connected &&
                    hubVideoBounds.width > 10f &&
                    hubVideoBounds.height > 10f &&
                    rootSize.width > 0 &&
                    rootSize.height > 0 &&
                    capture != null
                if (!eligible) {
                    vm.returnToHub()
                    return
                }
                exitCaptureInFlight = true
                val startRect = computeFullscreenVideoRect(rootSize, state.streamMeta.width, state.streamMeta.height)
                val endRect = hubVideoBounds
                val orient = config.orientation
                capture { bmp ->
                    exitCaptureInFlight = false
                    if (vm.ui.value.layer != AppLayer.Fullscreen) return@capture
                    if (bmp == null) {
                        vm.returnToHub()
                        return@capture
                    }
                    heroToken += 1
                    heroHideHubVideo = true
                    heroState = HeroZoomState(
                        entering = false,
                        image = bmp.asImageBitmap(),
                        startRect = startRect,
                        endRect = endRect,
                        orientation = orient,
                        token = heroToken,
                        baseFrameSignal = hubFirstFrameSignal,
                    )
                    heroChromeProgress.floatValue = 1f
                    vm.returnToHub()
                }
            }

            LaunchedEffect(state.layer, state.fullscreenOrientation) {
                val cameFromFullscreen = prevLayer == AppLayer.Fullscreen
                prevLayer = state.layer
                when (state.layer) {
                    AppLayer.Devices -> {
                        hubInheritedLandscape = false
                        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                    }
                    AppLayer.Hub -> {
                        val curLand = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
                        if (cameFromFullscreen &&
                            curLand &&
                            requestedOrientation == ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                        ) {
                            // Keep landscape when stepping out of Fullscreen so quick pit-stops in Hub
                            // stay aligned with how the user is holding the phone; upright listener below
                            // unlocks back to UNSPECIFIED once the phone is held vertically.
                            hubInheritedLandscape = true
                        } else {
                            hubInheritedLandscape = false
                            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                        }
                    }
                    AppLayer.Fullscreen -> {
                        hubInheritedLandscape = false
                        requestedOrientation = when (state.fullscreenOrientation) {
                            FullscreenOrientation.Landscape -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                            FullscreenOrientation.Portrait -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
                            FullscreenOrientation.Auto -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                        }
                    }
                }
            }

            // One-way upright auto-recovery: only active while Hub holds an inherited landscape lock.
            // Ignores flat/lying-down (ORIENTATION_UNKNOWN), pauses when backgrounded/locked, and
            // unlocks cleanly once the phone is held upright (±25°) for 350ms.
            DisposableEffect(hubInheritedLandscape, state.layer) {
                if (!hubInheritedLandscape || state.layer != AppLayer.Hub) {
                    onDispose { }
                } else {
                    var uprightSinceMs = 0L
                    val listener = object : OrientationEventListener(
                        this@MainActivity,
                        SensorManager.SENSOR_DELAY_UI,
                    ) {
                        override fun onOrientationChanged(orientation: Int) {
                            if (orientation == ORIENTATION_UNKNOWN) {
                                uprightSinceMs = 0L
                                return
                            }
                            val isUpright = orientation <= 25 || orientation >= 335
                            if (isUpright) {
                                val now = SystemClock.uptimeMillis()
                                if (uprightSinceMs == 0L) {
                                    uprightSinceMs = now
                                } else if (now - uprightSinceMs >= 350L) {
                                    hubInheritedLandscape = false
                                    requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                                }
                            } else {
                                uprightSinceMs = 0L
                            }
                        }
                    }
                    val lifecycleObs = LifecycleEventObserver { _, event ->
                        when (event) {
                            Lifecycle.Event.ON_RESUME -> {
                                uprightSinceMs = 0L
                                if (hubInheritedLandscape && listener.canDetectOrientation()) {
                                    listener.enable()
                                }
                            }
                            Lifecycle.Event.ON_PAUSE -> {
                                uprightSinceMs = 0L
                                listener.disable()
                            }
                            else -> Unit
                        }
                    }
                    lifecycle.addObserver(lifecycleObs)
                    if (lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) && listener.canDetectOrientation()) {
                        listener.enable()
                    }
                    onDispose {
                        lifecycle.removeObserver(lifecycleObs)
                        listener.disable()
                    }
                }
            }

            LaunchedEffect(state.layer, config.orientation, isDark, qrScannerOpen) {
                applySystemBars(state.layer, isDark || qrScannerOpen)
            }

            LaunchedEffect(state.layer, state.sessionPhase) {
                val liveSession = state.sessionPhase == SessionPhase.Connecting ||
                    state.sessionPhase == SessionPhase.WaitingConsent ||
                    state.sessionPhase == SessionPhase.Connected ||
                    state.sessionPhase == SessionPhase.Paused
                if (state.layer != AppLayer.Devices && liveSession) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            }

            BackHandler(enabled = state.layer != AppLayer.Devices) {
                when (state.layer) {
                    AppLayer.Fullscreen -> {
                        if (fullscreenMenuOpen) {
                            vm.backPage(state.sessionToken)
                        } else {
                            requestReturnToHub()
                        }
                    }
                    AppLayer.Hub -> {
                        val now = System.currentTimeMillis()
                        if (state.sessionPhase.backLeavesAtOnce()) {
                            lastHubBackMs = 0L
                            vm.disconnectAndReturnToDevices()
                        } else if (now - lastHubBackMs <= 2_500L) {
                            lastHubBackMs = 0L
                            vm.disconnectAndReturnToDevices()
                        } else {
                            lastHubBackMs = now
                            vm.showToast(MobileUiStrings.toastToastBackAgain(zh))
                        }
                    }
                    AppLayer.Devices -> {}
                }
            }

            val activeReleaseNotes = manualReleaseNotes
                ?: postUpdateNotes?.takeIf { state.layer == AppLayer.Devices && !settingsOpen && !qrScannerOpen }

            BackHandler(enabled = activeReleaseNotes != null) {
                if (manualReleaseNotes != null) {
                    manualReleaseNotes = null
                } else {
                    ReleaseNotesStore.markSeen(this@MainActivity, updater.currentCode)
                    postUpdateNotes = null
                }
            }

            BackHandler(enabled = settingsOpen && state.layer == AppLayer.Devices) {
                settingsOpen = false
            }

            BackHandler(enabled = state.createDisplayOpen) {
                vm.dismissCreateVirtualDisplay()
            }

            CompositionLocalProvider(LocalFeedbackPrefs provides state.feedbackPrefs) {
            RcTheme(
                darkTheme = isDark,
                glassTranslucency = state.glassTranslucency,
                glassBlur = state.glassBlur,
                zh = zh,
            ) {
                val receivedTexts by RcViewModel.receivedTexts.collectAsState()
                val textPreview by vm.textPreview.collectAsState()
                val isFullscreenOverlay = state.layer == AppLayer.Fullscreen
                val c = RcThemeColors.current
                val layerTransition = updateTransition(state.layer, label = "layerTransition")
                val hubRouteSettled =
                    layerTransition.currentState == AppLayer.Hub && layerTransition.targetState == AppLayer.Hub
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .onSizeChanged { rootSize = it }
                        .background(if (isFullscreenOverlay) Color.Black else c.bg),
                ) {
                    if (!isFullscreenOverlay) {
                        AmbientWallpaperBackground()
                    }
                    layerTransition.AnimatedContent(
                        transitionSpec = {
                            val involvesFullscreen =
                                targetState == AppLayer.Fullscreen || initialState == AppLayer.Fullscreen
                            if (involvesFullscreen) {
                                if (heroState != null) {
                                    (EnterTransition.None togetherWith ExitTransition.None)
                                        .using(SizeTransform(clip = false))
                                } else {
                                    (fadeIn(tween(180, easing = IosNavEasing)) togetherWith
                                        fadeOut(tween(160, easing = IosNavEasing)))
                                        .using(SizeTransform(clip = false))
                                }
                            } else {
                                val forward = targetState.ordinal > initialState.ordinal
                                val enterDur = if (forward) 240 else 220
                                val enterDelay = if (forward) 40 else 30
                                val enter = fadeIn(tween(enterDur, delayMillis = enterDelay, easing = IosNavEasing)) +
                                    scaleIn(
                                        tween(enterDur, delayMillis = enterDelay, easing = IosNavEasing),
                                        initialScale = 0.97f,
                                    )
                                val exit = fadeOut(tween(140, easing = IosNavEasing)) +
                                    scaleOut(tween(140, easing = IosNavEasing), targetScale = 0.97f)
                                (enter togetherWith exit).apply {
                                    targetContentZIndex = if (forward) 1f else 0f
                                }.using(SizeTransform(clip = false))
                            }
                        },
                    ) { layer ->
                        when (layer) {
                            AppLayer.Devices -> Box(Modifier.fillMaxSize()) {
                                val settingsTransition = updateTransition(settingsOpen, label = "settingsVis")
                                val qrTransition = updateTransition(qrScannerOpen, label = "qrVis")
                                val devicesAnimationsActive =
                                    state.layer == AppLayer.Devices &&
                                        !settingsOpen && !settingsTransition.currentState &&
                                        !qrScannerOpen && !qrTransition.currentState
                                DevicesScreen(
                                    state = state,
                                    onOpenSettings = { settingsOpen = true },
                                    onRefreshScan = { vm.triggerScan(this@MainActivity) },
                                    onToggleOrientation = { toggleOrientation() },
                                    onPasteCode = { importOrPaste(it) },
                                    onClearPasteFeedback = { vm.clearPasteFeedback() },
                                    onOpenScanner = { qrScannerOpen = true },
                                    openAddSheetTrigger = openAddSheetTrigger,
                                    animationsActive = devicesAnimationsActive,
                                    onSelectDevice = { dev ->
                                        val (w, h) = currentScreenPixels()
                                        vm.connectToDevice(dev, w, h, currentScreenHz())
                                    },
                                    onRememberDevice = { vm.rememberDevice(it.id) },
                                    onAgreeRemember = { vm.agreeRemember(it.id) },
                                    onRefuseRemember = { vm.refuseRemember(it.id) },
                                    onCancelRemember = { vm.cancelRemember(it.id) },
                                    onForgetDevice = { vm.forgetDevice(it.id) },
                                    onRenameDevice = { dev, alias -> vm.renameDevice(dev.id, alias) },
                                    onRetryDevice = {
                                        vm.retryDevice(it.id)
                                        vm.showToast(MobileUiStrings.toastToastRechecking(zh))
                                    },
                                )
                                settingsTransition.AnimatedVisibility(
                                    visible = { it },
                                    enter = slideInHorizontally(
                                        tween(240, easing = IosNavEasing),
                                    ) { it },
                                    exit = slideOutHorizontally(
                                        tween(200, easing = IosNavEasing),
                                    ) { it },
                                ) {
                                    SettingsScreen(
                                        localDeviceId = state.localDeviceId,
                                        customName = state.customName,
                                        modelName = state.modelName,
                                        maxNameLen = RcViewModel.MAX_NAME_LEN,
                                        onSetName = { vm.setDeviceName(it) },
                                        themeMode = state.themeMode,
                                        onSetThemeMode = { vm.setThemeMode(it) },
                                        appLanguage = state.appLanguage,
                                        onSetAppLanguage = { vm.setAppLanguage(it) },
                                        relays = state.relays,
                                        onSetPublicRelays = vm::setPublicRelays,
                                        onSetOwnRelayEnabled = vm::setOwnRelayEnabled,
                                        onSetPrimaryRelay = vm::setPrimaryRelay,
                                        onRemoveOwnRelay = vm::removeOwnRelay,
                                        onUndoRemoveOwnRelay = vm::undoRemoveOwnRelay,
                                        onClaimOwnRelay = vm::claimOwnRelay,
                                        onProbeOwnRelays = vm::probeOwnRelays,
                                        onRelayScan = { receive ->
                                            relayScanReceiver = receive
                                            qrScannerOpen = true
                                        },
                                        easyTier = state.easyTier,
                                        onRoomSave = vm::saveRoom,
                                        onRoomIpv6 = vm::setEasyTierIpv6,
                                        onRoomCode = ::previewRoom,
                                        onRoomInstall = vm::installRoomPlugin,
                                        onRoomScan = { qrScannerOpen = true },
                                        devicesFlow = vm.devices,
                                        unlockVaultMeta = state.unlockVaultMeta,
                                        onSaveUnlockCredential = { hostId, secret, isPin, auto, onResult ->
                                            vm.saveUnlockCredential(hostId, secret, isPin, auto, onResult)
                                        },
                                        onSetUnlockAuto = vm::setUnlockAuto,
                                        onClearUnlockCredential = vm::clearUnlockCredential,
                                        networkCheck = state.networkCheck,
                                        onRunNetworkCheck = { vm.runNetworkCheck(this@MainActivity, updater.currentVersion) },
                                        onCopyNetworkReport = { vm.copyNetworkReport(this@MainActivity) },
                                        version = updater.currentVersion,
                                        update = updatePhase,
                                        updateChannel = updateChannel,
                                        onCheckUpdate = { updater.check(it) },
                                        onUpdateNow = { updater.update() },
                                        onCancelUpdate = { updater.cancel() },
                                        onRetryUpdate = { updater.retry() },
                                        onInstall = { updater.install() },
                                        onOpenReleaseNotes = {
                                            manualReleaseNotes = ReleaseNotesStore.currentNotes(
                                                context = this@MainActivity,
                                                currentVersion = updater.currentVersion,
                                                currentCode = updater.currentCode,
                                                isEn = !zh,
                                            )
                                        },
                                        onBack = { settingsOpen = false },
                                    )
                                }
                                qrTransition.AnimatedVisibility(
                                    visible = { it },
                                    enter = fadeIn(tween(200)),
                                    exit = fadeOut(tween(160)),
                                ) {
                                    QrScannerScreen(
                                        onDecodedCode = { code ->
                                            qrScannerOpen = false
                                            val receive = relayScanReceiver
                                            relayScanReceiver = null
                                            if (receive != null) receive(code)
                                            else importOrPaste(code, showToastResult = true)
                                        },
                                        onSwitchToPaste = {
                                            qrScannerOpen = false
                                            if (relayScanReceiver == null) openAddSheetTrigger += 1
                                            relayScanReceiver = null
                                        },
                                        onClose = {
                                            qrScannerOpen = false
                                            relayScanReceiver = null
                                        },
                                    )
                                }
                            }

                            AppLayer.Hub -> {
                                HubScreen(
                                    state = state,
                                    liveStats = liveStats,
                                    onBackToDevices = { vm.disconnectAndReturnToDevices() },
                                    onEnterFullscreen = { requestEnterFullscreen() },
                                    onFocusWindow = { vm.focusWindow(it) },
                                    onMoveWindowToMonitor = { win, mon -> vm.moveWindowToMonitor(win, mon) },
                                    onSelectMonitor = { i -> state.monitors.getOrNull(i)?.let { vm.selectMonitor(state.sessionToken, it.id) } },
                                    onOpenCreateVirtualDisplay = { vm.openCreateVirtualDisplay(forNoDisplay = false) },
                                    onCloseVirtualDisplay = { vm.closeVirtualDisplay(it) },
                                    onInstallVirtualDisplayDriver = { vm.installVirtualDisplayDriver() },
                                    onReconnect = {
                                        val (w, h) = currentScreenPixels()
                                        vm.reconnectActive(w, h, currentScreenHz())
                                    },
                                    onToggleOrientation = {
                                        hubInheritedLandscape = false
                                        toggleOrientation()
                                    },
                                    onSurfaceReady = { vm.attachSurface(AppLayer.Hub, it) },
                                    onSurfaceDestroyed = { vm.detachSurface(AppLayer.Hub, it) },
                                    routeSettled = hubRouteSettled,
                                    heroTransitionActive = heroHideHubVideo,
                                    heroChromeProgress = { heroChromeProgress.floatValue },
                                    onVideoBoundsChanged = { hubVideoBounds = it },
                                    onRegisterHeroEnterCapture = { hubEnterCapture = it },
                                    onFirstRealFrameRendered = { hubFirstFrameSignal += 1 },
                                )
                            }

                            AppLayer.Fullscreen -> {
                                val hostCursor = vm.hostCursor.collectAsState()
                                val virtualKbmProfiles by vm.virtualKbmProfiles.collectAsState()
                                val virtualKbmPillPositions by vm.virtualKbmPillPositions.collectAsState()
                                val deletedKbmProfileName by vm.deletedKbmProfileName.collectAsState()
                                FullscreenScreen(
                                    state = state,
                                    liveStats = liveStats,
                                    hostCursor = hostCursor,
                                    menuExpanded = fullscreenMenuOpen,
                                    onMenuExpandedChange = { open -> if (open) vm.openPage(state.sessionToken, "root") else vm.closePage(state.sessionToken) },
                                    onReturnToHub = { requestReturnToHub() },
                                    onDisconnect = { vm.disconnectAndReturnToDevices() },
                                    onToggleOrientation = { toggleOrientation() },
                                    onSetTouchMode = { vm.setTouchMode(it) },
                                    onNativeMultiTouchChange = vm::setNativeMultiTouch,
                                    onSetScrollSpeedPct = vm::setScrollSpeedPct,
                                    onSetTrackpadSensitivityPct = vm::setTrackpadSensitivityPct,
                                    onSetClipboardSyncEnabled = vm::setClipboardSyncEnabled,
                                    onUpdateFeedbackPrefs = vm::updateFeedbackPrefs,
                                    onResetFeedbackPrefs = vm::resetFeedbackPrefs,
                                    onSetGlassTranslucency = { v, commit -> vm.setGlassTranslucency(v, commit) },
                                    onSetGlassBlur = { v, commit -> vm.setGlassBlur(v, commit) },
                                    onTouchFrame = vm::sendTouchFrame,
                                    onUpdateQuality = { vm.setQuality(it) },
                                    onToggleAudioEnabled = { vm.toggleAudioEnabled() },
                                    onToggleHostAudioMute = { vm.toggleHostAudioMute() },
                                    onSetAudioLossless = { vm.setAudioLossless(it) },
                                    onSetAudioChannels = { vm.setAudioChannels(it) },
                                    onSelectMonitor = { i -> state.monitors.getOrNull(i)?.let { vm.selectMonitor(state.sessionToken, it.id) } },
                                    onOpenCreateVirtualDisplay = { vm.openCreateVirtualDisplay(forNoDisplay = false) },
                                    onCloseVirtualDisplay = { vm.closeVirtualDisplay(it) },
                                    onSetVirtualMain = vm::setVirtualMain,
                                    onSetMonitorDpi = vm::setMonitorDpi,
                                    onToggleRememberMonitorDpi = vm::toggleRememberMonitorDpi,
                                    onInstallVirtualDisplayDriver = { vm.installVirtualDisplayDriver() },
                                    onTogglePrivacyScreen = { vm.togglePrivacyScreen() },
                                    onToggleAutoPrivacy = { vm.toggleAutoPrivacy() },
                                    onSetPrivacyOverlay = { vm.setPrivacyOverlay(it) },
                                    onToggleLockOnDisconnect = { vm.toggleLockOnDisconnect() },
                                    onUnlockNow = { vm.requestManualUnlock() },
                                    onSubmitUnlockPassword = { secret, save -> vm.submitUnlockPassword(secret, save) },
                                    onMouseMove = { x, y -> vm.sendMouseMove(x, y) },
                                    onMouseButton = { b, d -> vm.sendMouseButton(b, d) },
                                    onImeProbe = vm::sendImeProbe,
                                    imeTargets = vm.imeTargets,
                                    onRegisterImeInvalidation = { invalidateImeInteraction = it },
                                    onRegisterHardwareKeyGate = { canForwardHardwareKey = it },
                                    externalMouseState = vm.externalMouseState,
                                    gameMouse = gameMouse,
                                    onWheel = { d, h -> vm.sendWheel(d, h) },
                                    onSendKey = { scan, down -> vm.sendKey(scan, down) },
                                    onShowToast = { vm.showToast(it) },
                                    onToggleVirtualGamepad = { vm.setVirtualGamepadOpen(it) },
                                    onVirtualGamepadState = { b, lt, rt, lx, ly, rx, ry ->
                                        vm.updateVirtualGamepad(b, lt, rt, lx, ly, rx, ry)
                                    },
                                    onInstallGamepadDriver = { vm.installGamepadDriver() },
                                    onDismissGamepadDriverBanner = { vm.dismissGamepadDriverBanner() },
                                    virtualKbmProfiles = virtualKbmProfiles,
                                    kbmPillPositions = virtualKbmPillPositions,
                                    deletedKbmProfileName = deletedKbmProfileName,
                                    onToggleVirtualKbm = { vm.setVirtualKbmOpen(it) },
                                    onAcknowledgeKbmRiskNotice = vm::acknowledgeVirtualKbmRiskNotice,
                                    onSelectKbmProfile = { vm.selectKbmProfile(it) },
                                    onSetKbmCameraMode = { vm.setKbmCameraMode(it) },
                                    onSetKbmBlankTapMode = { vm.setVirtualKbmBlankTapMode(it) },
                                    onSetKbmSensitivity = { vm.setKbmSensitivity(it) },
                                    onSetKbmOpacity = { vm.setKbmOpacity(it) },
                                    onSetKbmGyroMode = { vm.setKbmGyroMode(it) },
                                    onSetKbmGyroSensitivity = { vm.setKbmGyroSensitivity(it) },
                                    onSaveKbmPillPos = { portrait, pos -> vm.saveVirtualKbmPillPos(portrait, pos) },
                                    onSaveKbmLayout = { portrait, controls -> vm.saveKbmLayout(portrait, controls) },
                                    onCreateKbmProfile = { vm.createKbmProfile() },
                                    onRenameKbmProfile = { id, name -> vm.renameKbmProfile(id, name) },
                                    onDuplicateKbmProfile = { vm.duplicateKbmProfile(it) },
                                    onDeleteKbmProfile = { vm.deleteKbmProfile(it) },
                                    onUndoDeleteKbmProfile = { vm.undoDeleteKbmProfile() },
                                    onExportKbmShareCode = { vm.exportKbmShareCode(it) },
                                    onImportKbmShareCode = { vm.importKbmShareCode(it) },
                                    onSurfaceReady = { vm.attachSurface(AppLayer.Fullscreen, it) },
                                    onSurfaceDestroyed = { vm.detachSurface(AppLayer.Fullscreen, it) },
                                    onFirstRealFrameRendered = { fullscreenFirstFrameSignal += 1 },
                                    onRegisterHeroExitCapture = { fullscreenExitCapture = it },
                                    heroTransitionActive = heroState != null,
                                )
                            }
                        }
                    }

                    heroState?.let { activeHero ->
                        HeroZoomOverlay(
                            hero = activeHero,
                            liveHubBounds = hubVideoBounds,
                            getFullscreenFirstFrameSignal = { fullscreenFirstFrameSignal },
                            getHubFirstFrameSignal = { hubFirstFrameSignal },
                            onChromeProgress = { heroChromeProgress.floatValue = it },
                            onCommitEnterFullscreen = { vm.enterFullscreen() },
                            onRevealHubVideo = { heroHideHubVideo = false },
                            onFinished = { token ->
                                if (heroState?.token == token) {
                                    heroHideHubVideo = false
                                    heroState = null
                                }
                            },
                        )
                    }

                    val incomingAsk = if (state.layer != AppLayer.Devices) {
                        remember(vm) {
                            vm.devices.map { devices -> devices.firstOrNull { it.ask == "in" } }
                        }.collectAsState(initial = vm.devices.value.firstOrNull { it.ask == "in" }).value
                    } else {
                        null
                    }
                    AnimatedVisibility(
                        visible = incomingAsk != null,
                        enter = fadeIn(tween(180)) + slideInVertically(initialOffsetY = { -it / 2 }),
                        exit = fadeOut(tween(150)) + slideOutVertically(targetOffsetY = { -it / 2 }),
                        modifier = Modifier
                            .align(Alignment.TopCenter)
                            .statusBarsPadding()
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                    ) {
                        val req = incomingAsk
                        if (req != null) {
                            val isFull = state.layer == AppLayer.Fullscreen
                            FloatingGlass(
                                cornerRadius = 22.dp,
                                darkOverlay = isFull,
                                elevation = 14.dp,
                                modifier = Modifier.widthIn(max = 420.dp),
                            ) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(start = 15.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    androidx.compose.foundation.layout.Column(modifier = Modifier.weight(1f)) {
                                        Text(
                                            text = MobileUiStrings.devicesIncomingAskTitle(zh, req.name),
                                            color = if (isFull) Color.White else c.label,
                                            fontSize = 13.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        Text(
                                            text = MobileUiStrings.devicesIncomingAskSubtitle(zh),
                                            color = if (isFull) Color(0xA8EBEBF5) else c.label2,
                                            fontSize = 11.5.sp,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    Box(
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(999.dp))
                                            .background(if (isFull) Color(0x24FFFFFF) else c.bgField)
                                            .liquidPress(pressedScale = 0.94f) { vm.refuseRemember(req.id) }
                                            .padding(horizontal = 11.dp, vertical = 6.dp),
                                    ) {
                                        Text(
                                            text = MobileUiStrings.devicesRememberDecline(zh),
                                            color = if (isFull) Color.White else c.label,
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.SemiBold,
                                        )
                                    }
                                    Box(
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(999.dp))
                                            .background(if (isFull) Color(0xFFF5F5F7) else c.accent)
                                            .liquidPress(pressedScale = 0.94f) { vm.agreeRemember(req.id) }
                                            .padding(horizontal = 11.dp, vertical = 6.dp),
                                    ) {
                                        Text(
                                            text = MobileUiStrings.devicesRememberAccept(zh),
                                            color = if (isFull) Color(0xFF141519) else c.onPrimary,
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.SemiBold,
                                        )
                                    }
                                }
                            }
                        }
                    }

                    CreateVirtualDisplayOverlay(
                        visible = state.createDisplayOpen && state.layer != AppLayer.Devices,
                        forNoDisplay = state.createDisplayForNoDisplay,
                        vdriverStatus = state.vdriverStatus,
                        vdriverError = state.vdriverError,
                        virtualCount = state.monitors.count { it.isVirtual },
                        phoneSpec = state.phoneSpec,
                        pref = state.vdisplayPref,
                        onDismiss = { vm.dismissCreateVirtualDisplay() },
                        onInstallDriver = { vm.installVirtualDisplayDriver() },
                        onCreate = { autoMode, w, h, hz ->
                            vm.createVirtualDisplay(autoMode, w, h, hz)
                        },
                    )

                    ReleaseNotesOverlay(
                        payload = activeReleaseNotes,
                        onDismiss = {
                            if (manualReleaseNotes != null) {
                                manualReleaseNotes = null
                            } else {
                                ReleaseNotesStore.markSeen(this@MainActivity, updater.currentCode)
                                postUpdateNotes = null
                            }
                        },
                    )

                    val bannerText = if (state.layer != AppLayer.Devices && incomingAsk == null) {
                        receivedTexts.firstOrNull()
                    } else {
                        null
                    }
                    IncomingTextBanner(
                        item = bannerText,
                        devices = vm.devices,
                        darkOverlay = isFullscreenOverlay,
                        onPreview = { vm.textPreview.value = it },
                        onAction = { vm.useText(this@MainActivity, it, open = it.isLink) },
                        onDismiss = { vm.dismissText(this@MainActivity, it) },
                        modifier = Modifier
                            .align(Alignment.TopCenter)
                            .displayCutoutPadding()
                            .statusBarsPadding()
                            // Fullscreen capsule: 8 dp inset + 42 dp height.
                            .padding(top = if (isFullscreenOverlay) 50.dp else 0.dp)
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                    )

                    FileShareTarget(
                        vm = vm,
                        darkOverlay = isFullscreenOverlay,
                    )

                    TextPreviewSheet(
                        item = textPreview,
                        devices = vm.devices,
                        darkOverlay = isFullscreenOverlay,
                        onCopy = { vm.useText(this@MainActivity, it, open = false) },
                        onOpenLink = { vm.useText(this@MainActivity, it, open = true) },
                        onDismiss = { vm.textPreview.value = null },
                    )

                    // Floating Liquid Glass Toast
                    AnimatedVisibility(
                        visible = state.toastMessage != null,
                        enter = fadeIn(tween(160)) + slideInVertically(
                            initialOffsetY = { it / 2 },
                            animationSpec = spring(
                                dampingRatio = Spring.DampingRatioNoBouncy,
                                stiffness = Spring.StiffnessMedium,
                            ),
                        ),
                        exit = fadeOut(tween(140)) + slideOutVertically(targetOffsetY = { it / 2 }),
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .navigationBarsPadding()
                            .padding(bottom = 26.dp),
                    ) {
                        FloatingGlass(
                            cornerRadius = 999.dp,
                            darkOverlay = isFullscreenOverlay,
                            elevation = 10.dp,
                        ) {
                            Text(
                                text = state.toastMessage.orEmpty(),
                                color = if (isFullscreenOverlay) Color.White else c.label,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                                modifier = Modifier.padding(horizontal = 18.dp, vertical = 10.dp),
                            )
                        }
                    }
                }
            }
            }
        }
    }

    private fun isNightMode(): Boolean =
        (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES

    private fun isEffectiveDark(): Boolean = when (vm.ui.value.themeMode) {
        ThemeMode.Light -> false
        ThemeMode.Dark -> true
        ThemeMode.System -> isNightMode()
    }

    override fun onDestroy() {
        escReleaseHandler.removeCallbacks(escHoldRelease)
        vm.askNotificationPermission = null
        super.onDestroy()
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        vm.handleTransferIntent(this, intent)
    }

    override fun onResume() {
        super.onResume()
        // Also scans the LAN; computers waiting out a redial backoff are tried now.
        vm.onForeground(this)
        vm.clipboardFocus(hasWindowFocus())
        vm.updater(this).onResume()
        applySystemBars(vm.ui.value.layer, isEffectiveDark())
    }

    override fun onPause() {
        escReleaseHandler.removeCallbacks(escHoldRelease)
        vm.clipboardFocus(false)
        gameMouse.releaseTransient()
        super.onPause()
        if (!isChangingConfigurations) {
            vm.onGamepadPause()
        }
    }

    override fun onPictureInPictureModeChanged(
        isInPictureInPictureMode: Boolean,
        newConfig: Configuration,
    ) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        vm.viewerInPip.value = isInPictureInPictureMode
    }

    override fun onStop() {
        super.onStop()
        // Left the screen or the screen went off (not a rotation): the computer
        // pauses the picture, and after 3 minutes the session ends.
        if (!isChangingConfigurations) vm.onBackground()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        vm.clipboardFocus(hasFocus && lifecycle.currentState.isAtLeast(androidx.lifecycle.Lifecycle.State.RESUMED))
        if (hasFocus) {
            applySystemBars(vm.ui.value.layer, isEffectiveDark())
        } else {
            escReleaseHandler.removeCallbacks(escHoldRelease)
            gameMouse.releaseTransient()
            vm.releaseAllInput()
        }
    }

    override fun onPointerCaptureChanged(hasCapture: Boolean) {
        gameMouse.onCaptureChanged(hasCapture, window.decorView)
    }

    // Observe new interactions before any Compose, native-touch or hardware handler consumes them.
    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_DOWN || ev.actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
            invalidateImeInteraction?.invoke()
        }
        return super.dispatchTouchEvent(ev)
    }

    override fun dispatchGenericMotionEvent(ev: MotionEvent): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_SCROLL || ev.actionMasked == MotionEvent.ACTION_BUTTON_PRESS ||
            ev.isFromSource(InputDevice.SOURCE_JOYSTICK)
        ) {
            invalidateImeInteraction?.invoke()
        }
        if (vm.handleGamepadMotionEvent(ev)) {
            return true
        }
        if (vm.activeKeyboard?.available == true && ev.isFromSource(InputDevice.SOURCE_MOUSE) && !gameMouse.granted) {
            when (ev.actionMasked) {
                MotionEvent.ACTION_SCROLL -> {
                    val v = (ev.getAxisValue(MotionEvent.AXIS_VSCROLL) * 120f).toInt()
                    val h = (ev.getAxisValue(MotionEvent.AXIS_HSCROLL) * 120f).toInt()
                    if (v != 0) vm.sendWheel(v, horizontal = false)
                    if (h != 0) vm.sendWheel(h, horizontal = true)
                    return true
                }
                MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> {
                    val btn = ev.actionButton
                    val now = SystemClock.uptimeMillis()
                    if (btn == MotionEvent.BUTTON_SECONDARY || btn == MotionEvent.BUTTON_BACK) {
                        vm.recordMouseSecondaryOrBackMotion(now)
                    } else if (btn == MotionEvent.BUTTON_FORWARD) {
                        vm.recordMouseForwardMotion(now)
                    }
                    val handled = super.dispatchGenericMotionEvent(ev)
                    // Always consume non-primary mouse buttons in Fullscreen so ViewRootImpl
                    // never falls back to synthesizing KEYCODE_BACK (which would exit Fullscreen).
                    if (
                        btn == MotionEvent.BUTTON_SECONDARY ||
                        btn == MotionEvent.BUTTON_TERTIARY ||
                        btn == MotionEvent.BUTTON_BACK ||
                        btn == MotionEvent.BUTTON_FORWARD
                    ) {
                        return true
                    }
                    return handled
                }
            }
        }
        return super.dispatchGenericMotionEvent(ev)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN) invalidateImeInteraction?.invoke()
        val isGameMouseHotkey = event.keyCode == KeyEvent.KEYCODE_G &&
            ((event.isCtrlPressed && event.isAltPressed && event.isShiftPressed && event.action == KeyEvent.ACTION_DOWN) ||
                event.downTime == gameMouseHotkeyDownTime)
        if (vm.activeKeyboard?.available == true && isGameMouseHotkey) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                gameMouseHotkeyDownTime = event.downTime
                if (gameMouse.armed) {
                    gameMouse.releaseByUser()
                } else {
                    val zh = vm.ui.value.appLanguage.usesChinese()
                    gameMouse.start {
                        vm.showToast(
                            if (!zh) "Mouse capture unavailable in this window; switch to fullscreen and retry"
                            else "当前窗口未获鼠标捕获，请切回全屏重试",
                        )
                    }
                }
            } else if (event.action == KeyEvent.ACTION_UP) {
                gameMouseHotkeyDownTime = -1L
            }
            return true
        }
        if (vm.handleGamepadKeyEvent(event)) {
            return true
        }
        if (
            vm.activeKeyboard?.available == true &&
            (event.isFromSource(InputDevice.SOURCE_MOUSE) || event.isFromSource(InputDevice.SOURCE_MOUSE_RELATIVE)) &&
            (event.action == KeyEvent.ACTION_DOWN || event.action == KeyEvent.ACTION_UP)
        ) {
            val isDown = event.action == KeyEvent.ACTION_DOWN
            val isRepeat = event.repeatCount > 0
            val now = SystemClock.uptimeMillis()
            when (event.keyCode) {
                KeyEvent.KEYCODE_BACK -> if (shouldHandleMouseBackKey(
                        event.scanCode,
                        event.device?.keyboardType ?: InputDevice.KEYBOARD_TYPE_NONE,
                    )
                ) {
                    return vm.handleMouseBackKey(isDown, isRepeat, now)
                }
                KeyEvent.KEYCODE_FORWARD -> return vm.handleMouseForwardKey(isDown, isRepeat, now)
            }
        }
        val device = event.device
        val remoteKeyboardActive = canForwardHardwareKey?.invoke() == true
        val localEditTextFocused = currentFocus is EditText && currentFocus !is com.rc.android.ui.RemoteDirectImeView
        val isAlphabeticOrExternal = device != null &&
            (device.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC || device.isExternal)
        if (com.rc.android.ui.shouldForwardHardwareKeyToRemote(
                isFullscreen = remoteKeyboardActive,
                editTextFocused = localEditTextFocused,
                deviceId = event.deviceId,
                hasDevice = device != null,
                isVirtualDevice = device?.isVirtual ?: true,
                isKeyboardSource = event.isFromSource(InputDevice.SOURCE_KEYBOARD),
                flags = event.flags,
                keyCode = event.keyCode,
                isAlphabeticOrExternal = isAlphabeticOrExternal,
            )
        ) {
            val scan = androidKeyToWindowsScan(event.keyCode)
            if (scan != 0) {
                when (event.action) {
                    KeyEvent.ACTION_DOWN -> {
                        if (scan == 0x01 && event.repeatCount == 0 && gameMouse.armed) {
                            escReleaseHandler.removeCallbacks(escHoldRelease)
                            escReleaseHandler.postDelayed(escHoldRelease, 1000L)
                        }
                        vm.sendKey(scan, true)
                        return true
                    }
                    KeyEvent.ACTION_UP -> {
                        if (scan == 0x01) {
                            escReleaseHandler.removeCallbacks(escHoldRelease)
                        }
                        vm.sendKey(scan, false)
                        return true
                    }
                }
            }
        }
        return super.dispatchKeyEvent(event)
    }

    private fun androidKeyToWindowsScan(keyCode: Int): Int = when (keyCode) {
        KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_BACK -> 0x01
        KeyEvent.KEYCODE_1 -> 0x02
        KeyEvent.KEYCODE_2 -> 0x03
        KeyEvent.KEYCODE_3 -> 0x04
        KeyEvent.KEYCODE_4 -> 0x05
        KeyEvent.KEYCODE_5 -> 0x06
        KeyEvent.KEYCODE_6 -> 0x07
        KeyEvent.KEYCODE_7 -> 0x08
        KeyEvent.KEYCODE_8 -> 0x09
        KeyEvent.KEYCODE_9 -> 0x0A
        KeyEvent.KEYCODE_0 -> 0x0B
        KeyEvent.KEYCODE_MINUS -> 0x0C
        KeyEvent.KEYCODE_EQUALS -> 0x0D
        KeyEvent.KEYCODE_DEL -> 0x0E
        KeyEvent.KEYCODE_TAB -> 0x0F
        KeyEvent.KEYCODE_Q -> 0x10
        KeyEvent.KEYCODE_W -> 0x11
        KeyEvent.KEYCODE_E -> 0x12
        KeyEvent.KEYCODE_R -> 0x13
        KeyEvent.KEYCODE_T -> 0x14
        KeyEvent.KEYCODE_Y -> 0x15
        KeyEvent.KEYCODE_U -> 0x16
        KeyEvent.KEYCODE_I -> 0x17
        KeyEvent.KEYCODE_O -> 0x18
        KeyEvent.KEYCODE_P -> 0x19
        KeyEvent.KEYCODE_LEFT_BRACKET -> 0x1A
        KeyEvent.KEYCODE_RIGHT_BRACKET -> 0x1B
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> 0x1C
        KeyEvent.KEYCODE_CTRL_LEFT -> 0x1D
        KeyEvent.KEYCODE_A -> 0x1E
        KeyEvent.KEYCODE_S -> 0x1F
        KeyEvent.KEYCODE_D -> 0x20
        KeyEvent.KEYCODE_F -> 0x21
        KeyEvent.KEYCODE_G -> 0x22
        KeyEvent.KEYCODE_H -> 0x23
        KeyEvent.KEYCODE_J -> 0x24
        KeyEvent.KEYCODE_K -> 0x25
        KeyEvent.KEYCODE_L -> 0x26
        KeyEvent.KEYCODE_SEMICOLON -> 0x27
        KeyEvent.KEYCODE_APOSTROPHE -> 0x28
        KeyEvent.KEYCODE_GRAVE -> 0x29
        KeyEvent.KEYCODE_SHIFT_LEFT -> 0x2A
        KeyEvent.KEYCODE_BACKSLASH -> 0x2B
        KeyEvent.KEYCODE_Z -> 0x2C
        KeyEvent.KEYCODE_X -> 0x2D
        KeyEvent.KEYCODE_C -> 0x2E
        KeyEvent.KEYCODE_V -> 0x2F
        KeyEvent.KEYCODE_B -> 0x30
        KeyEvent.KEYCODE_N -> 0x31
        KeyEvent.KEYCODE_M -> 0x32
        KeyEvent.KEYCODE_COMMA -> 0x33
        KeyEvent.KEYCODE_PERIOD -> 0x34
        KeyEvent.KEYCODE_SLASH -> 0x35
        KeyEvent.KEYCODE_SHIFT_RIGHT -> 0x36
        KeyEvent.KEYCODE_ALT_LEFT -> 0x38
        KeyEvent.KEYCODE_SPACE -> 0x39
        KeyEvent.KEYCODE_CAPS_LOCK -> 0x3A
        KeyEvent.KEYCODE_F1 -> 0x3B
        KeyEvent.KEYCODE_F2 -> 0x3C
        KeyEvent.KEYCODE_F3 -> 0x3D
        KeyEvent.KEYCODE_F4 -> 0x3E
        KeyEvent.KEYCODE_F5 -> 0x3F
        KeyEvent.KEYCODE_F6 -> 0x40
        KeyEvent.KEYCODE_F7 -> 0x41
        KeyEvent.KEYCODE_F8 -> 0x42
        KeyEvent.KEYCODE_F9 -> 0x43
        KeyEvent.KEYCODE_F10 -> 0x44
        KeyEvent.KEYCODE_F11 -> 0x57
        KeyEvent.KEYCODE_F12 -> 0x58
        KeyEvent.KEYCODE_CTRL_RIGHT -> 0xE01D
        KeyEvent.KEYCODE_ALT_RIGHT -> 0xE038
        KeyEvent.KEYCODE_META_LEFT -> 0xE05B
        KeyEvent.KEYCODE_DPAD_UP -> 0xE048
        KeyEvent.KEYCODE_DPAD_DOWN -> 0xE050
        KeyEvent.KEYCODE_DPAD_LEFT -> 0xE04B
        KeyEvent.KEYCODE_DPAD_RIGHT -> 0xE04D
        KeyEvent.KEYCODE_MOVE_HOME -> 0xE047
        KeyEvent.KEYCODE_MOVE_END -> 0xE04F
        KeyEvent.KEYCODE_PAGE_UP -> 0xE049
        KeyEvent.KEYCODE_PAGE_DOWN -> 0xE051
        KeyEvent.KEYCODE_INSERT -> 0xE052
        KeyEvent.KEYCODE_FORWARD_DEL -> 0xE053
        else -> 0
    }

    private fun currentScreenPixels(): Pair<Int, Int> {
        return if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R) {
            val bounds = windowManager.currentWindowMetrics.bounds
            bounds.width() to bounds.height()
        } else {
            val dm = resources.displayMetrics
            dm.widthPixels to dm.heightPixels
        }
    }

    private fun currentScreenHz(): Int {
        val disp = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) display else null
        val hz = disp?.refreshRate ?: @Suppress("DEPRECATION") windowManager.defaultDisplay?.refreshRate ?: 60f
        return kotlin.math.round(hz).toInt().coerceIn(60, 240)
    }

    private fun toggleOrientation() {
        val isLand = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        val nextPref = if (isLand) FullscreenOrientation.Portrait else FullscreenOrientation.Landscape
        if (vm.ui.value.layer == AppLayer.Fullscreen) {
            vm.setFullscreenOrientation(nextPref)
        }
        requestedOrientation = if (isLand) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        } else {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
    }

    private var lastSystemBarSpec: Triple<AppLayer, Boolean, Boolean>? = null

    private fun applySystemBars(layer: AppLayer, isDark: Boolean) {
        val isLandscape = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        val spec = Triple(layer, isDark, isLandscape)
        if (spec == lastSystemBarSpec) return
        lastSystemBarSpec = spec

        val controller = WindowInsetsControllerCompat(window, window.decorView)
        val lightIcons = when (layer) {
            AppLayer.Fullscreen -> false
            else -> !isDark
        }
        controller.isAppearanceLightStatusBars = lightIcons
        controller.isAppearanceLightNavigationBars = lightIcons

        when {
            // Fullscreen on all devices: hide both status & navigation bars
            layer == AppLayer.Fullscreen -> {
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
            }
            // Landscape (phones and tablets): vertical space is scarce, so hide the status bar
            isLandscape -> {
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.statusBars())
                controller.show(WindowInsetsCompat.Type.navigationBars())
            }
            // Portrait: show system bars normally
            else -> {
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
        }
    }
}
