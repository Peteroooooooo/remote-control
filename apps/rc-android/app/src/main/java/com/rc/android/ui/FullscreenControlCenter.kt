package com.rc.android.ui

import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Shader
import android.os.Build
import android.os.SystemClock
import androidx.annotation.RequiresApi
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.HelpOutline
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.rounded.ViewSidebar
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.DesktopAccessDisabled
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.PhonelinkOff
import androidx.compose.material.icons.rounded.Shield
import androidx.compose.material.icons.rounded.Smartphone
import androidx.compose.material.icons.rounded.SportsEsports
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.Upload
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.RenderEffect
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rc.android.input.KbmBlankTapMode
import com.rc.android.input.KbmCameraMode
import com.rc.android.input.KbmGyroMode
import com.rc.android.input.KbmImportResult
import com.rc.android.input.KbmProfile
import com.rc.android.input.VirtualGamepadHaptics
import com.rc.android.input.VirtualGamepadLayoutConfig
import com.rc.android.model.AudioState
import com.rc.android.model.FeedbackPrefs
import com.rc.android.model.GDRIVER_FAILED
import com.rc.android.model.GDRIVER_INSTALLED
import com.rc.android.model.GDRIVER_INSTALLING
import com.rc.android.model.DEFAULT_GLASS_BLUR
import com.rc.android.model.DEFAULT_GLASS_TRANSLUCENCY
import com.rc.android.model.GDRIVER_NOT_INSTALLED
import com.rc.android.model.LiveStats
import com.rc.android.model.MAX_VIRTUAL_DISPLAYS
import com.rc.android.model.QualityPrefs
import com.rc.android.model.RcUiState
import com.rc.android.model.SessionPhase
import com.rc.android.model.TouchMode
import com.rc.android.model.VDISP_KIND_PERSISTENT
import com.rc.android.model.VDRIVER_INSTALLED
import com.rc.android.state.FileTransferSnapshot
import com.rc.android.ui.MobileUiTokens.ControlCenter as CcLayout
import kotlin.math.abs
import kotlin.math.roundToInt

// Apple iOS 26 Dark Liquid Glass tokens (monochrome white-active, zero blue, zero flat gray wireframes)
private val CcSheetTintTop = Color(0x5C121622)
private val CcSheetTintBottom = Color(0x730B0E17)
private val CcSheetFallbackTop = Color(0xB8181C26)
private val CcSheetFallbackBottom = Color(0xC80D1119)

internal val CcGlassRimBrush = Brush.linearGradient(
    colorStops = arrayOf(
        0.00f to Color(0x85FFFFFF),
        0.38f to Color(0x1FFFFFFF),
        0.62f to Color(0x0AFFFFFF),
        1.00f to Color(0x47FFFFFF),
    ),
    start = Offset.Zero,
    end = Offset(Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY),
)

internal val CcWhiteActiveRimBrush = Brush.linearGradient(
    colorStops = arrayOf(
        0.00f to Color(0xFFFFFFFF),
        0.40f to Color(0x73FFFFFF),
        0.64f to Color(0x33FFFFFF),
        1.00f to Color(0xC7FFFFFF),
    ),
    start = Offset.Zero,
    end = Offset(Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY),
)

private val CcSheetOpticalRimBrush = Brush.linearGradient(
    colorStops = arrayOf(
        0.00f to Color(0xA3FFFFFF),
        0.36f to Color(0x29FFFFFF),
        0.60f to Color(0x0DFFFFFF),
        1.00f to Color(0x5CFFFFFF),
    ),
    start = Offset.Zero,
    end = Offset(Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY),
)

private val CcGlassCardBrush = Brush.linearGradient(
    colors = listOf(Color(0x1BFFFFFF), Color(0x13FFFFFF)),
    start = Offset.Zero,
    end = Offset(Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY),
)

private val CcHairline = Color(0x1CFFFFFF)
private val CcHeaderSep = Color(0x3DFFFFFF)
private val CcTrackDark = Color(0x5C000000)
private val CcSegTrackDark = Color(0x47000000)
private val CcTrackRim = Color(0x21FFFFFF)
private val CcWhiteActive = Color(0xF2FFFFFF)
private val CcInkDark = Color(0xFF141519)
private val CcText1 = Color(0xFAFFFFFF)
private val CcText2 = Color(0xC2FFFFFF)
private val CcText3 = Color(0x8FFFFFFF)
private val CcTextOff = Color(0x75FFFFFF)
private val CcGreen = Color(0xFF38D862)
private val CcPingGreen = Color(0xFF6AF292)
private val CcBadgeGreenBg = Color(0x2E38D862)
private val CcBadgeGreenFg = Color(0xFF7DF59E)
private val CcDanger = Color(0xFFFF6961)
private val CcDangerBg = Color(0x29FF453A)
private val CcWarn = Color(0xFFFFD166)
private val CcMutedCoral = Color(0xFFFFA69E)

@RequiresApi(Build.VERSION_CODES.S)
private fun createCcGlassRenderEffect(radiusPx: Float, saturation: Float): RenderEffect? {
    if (radiusPx <= 0.5f) {
        return if (saturation != 1f) {
            val cm = ColorMatrix().apply { setSaturation(saturation) }
            android.graphics.RenderEffect.createColorFilterEffect(ColorMatrixColorFilter(cm))
                .asComposeRenderEffect()
        } else {
            null
        }
    }
    val blur = android.graphics.RenderEffect.createBlurEffect(radiusPx, radiusPx, Shader.TileMode.CLAMP)
    val cm = ColorMatrix().apply { setSaturation(saturation) }
    val sat = android.graphics.RenderEffect.createColorFilterEffect(ColorMatrixColorFilter(cm))
    return android.graphics.RenderEffect.createChainEffect(sat, blur).asComposeRenderEffect()
}

internal enum class ControlCenterPage(val wire: String) {
    Root("root"),
    Display("display"),
    Quality("quality"),
    Audio("audio"),
    Files("files"),
    Gamepad("gamepad"),
    KeyboardMouse("keyboard_mouse"),
    KeyboardMouseProfiles("keyboard_mouse_profiles"),
    Security("security"),
    KeyboardShortcuts("keyboard_shortcuts"),
    TouchFeedback("touch_feedback"),
    Guide("guide"),
}

@Composable
private fun ControlCenterBackdropLayers(
    translucency: Int,
    glassEffect: androidx.compose.ui.graphics.RenderEffect?,
    viewportSizePx: IntSize,
    viewportOffsetInRoot: Offset,
    sheetOffsetInRoot: Offset,
    modifier: Modifier = Modifier,
) {
    val videoBackdrop = LocalVideoBackdrop.current
    val hasBackdrop = videoBackdrop != null
    val tintTop = (if (hasBackdrop) CcSheetTintTop else CcSheetFallbackTop)
        .withGlassTranslucency(translucency)
    val tintBottom = (if (hasBackdrop) CcSheetTintBottom else CcSheetFallbackBottom)
        .withGlassTranslucency(translucency)
    val sheetTintBrush = remember(tintTop, tintBottom) {
        Brush.linearGradient(
            colors = listOf(tintTop, tintBottom),
            start = Offset.Zero,
            end = Offset(Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY),
        )
    }

    Box(modifier = modifier) {
        if (videoBackdrop != null && viewportSizePx.width > 0 && viewportSizePx.height > 0) {
            Canvas(
                modifier = Modifier
                    .matchParentSize()
                    .graphicsLayer {
                        if (glassEffect != null) {
                            renderEffect = glassEffect
                        }
                        clip = true
                    },
            ) {
                val dx = -(sheetOffsetInRoot.x - viewportOffsetInRoot.x)
                val dy = -(sheetOffsetInRoot.y - viewportOffsetInRoot.y)
                translate(dx, dy) {
                    drawImage(
                        image = videoBackdrop,
                        dstOffset = IntOffset.Zero,
                        dstSize = viewportSizePx,
                    )
                }
            }
        }

        Box(
            modifier = Modifier
                .matchParentSize()
                .background(sheetTintBrush)
                .drawBehind {
                    // Top vertical specular sheen (0x1A -> 0x05 @ 18% -> Transparent @ 44%)
                    drawRect(
                        brush = Brush.verticalGradient(
                            colorStops = arrayOf(
                                0.00f to Color(0x1AFFFFFF),
                                0.18f to Color(0x05FFFFFF),
                                0.44f to Color.Transparent,
                                1.00f to Color.Transparent,
                            ),
                        ),
                    )
                    // Top-left radial glass highlight
                    val tlRadius = size.width * 0.56f
                    if (tlRadius > 1f) {
                        drawRect(
                            brush = Brush.radialGradient(
                                colors = listOf(Color(0x1FFFFFFF), Color.Transparent),
                                center = Offset(size.width * 0.14f, 0f),
                                radius = tlRadius,
                            ),
                        )
                    }
                    // Bottom-right subtle counter-glow
                    val brRadius = size.width * 0.44f
                    if (brRadius > 1f) {
                        drawRect(
                            brush = Brush.radialGradient(
                                colors = listOf(Color(0x0FFFFFFF), Color.Transparent),
                                center = Offset(size.width * 0.92f, size.height),
                                radius = brRadius,
                            ),
                        )
                    }
                },
        )
    }
}

@Composable
internal fun FullscreenControlCenterPopover(
    state: RcUiState,
    liveStats: State<LiveStats>,
    menuPage: ControlCenterPage,
    onClose: () -> Unit = {},
    gameMouseActive: Boolean = false,
    onToggleGameMouse: (() -> Unit)? = null,
    onSetClipboardSyncEnabled: (Boolean) -> Unit = {},
    onNavigate: (ControlCenterPage) -> Unit,
    gamepadLayout: VirtualGamepadLayoutConfig,
    onGamepadLayoutChange: (VirtualGamepadLayoutConfig) -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onSetVirtualMain: (Boolean) -> Unit,
    onSetMonitorDpi: (String, Int) -> Unit,
    onToggleRememberMonitorDpi: () -> Unit,
    onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onEditVolume: (Long, String, String, Int?) -> Unit,
    onToggleHostAudioMute: () -> Unit,
    onSetAudioLossless: (Boolean) -> Unit,
    onSetAudioChannels: (Int) -> Unit,
    onToggleVirtualGamepad: (Boolean) -> Unit,
    onStartEditGamepadLayout: () -> Unit,
    onInstallGamepadDriver: () -> Unit,
    activeKbmProfile: KbmProfile,
    kbmProfiles: List<KbmProfile>,
    deletedKbmProfileName: String?,
    onToggleVirtualKbm: (Boolean) -> Unit,
    onSelectKbmProfile: (String) -> Unit,
    onSetKbmCameraMode: (KbmCameraMode) -> Unit,
    onSetKbmBlankTapMode: (KbmBlankTapMode) -> Unit,
    onSetKbmSensitivity: (Float) -> Unit,
    onSetKbmOpacity: (Float) -> Unit,
    onPreviewKbmOpacity: (Float?) -> Unit = {},
    hasGyroscope: Boolean = true,
    onSetKbmGyroMode: (KbmGyroMode) -> Unit = {},
    onSetKbmGyroSensitivity: (Float) -> Unit = {},
    onStartEditKbmLayout: () -> Unit,
    onCreateKbmProfile: () -> Unit,
    onRenameKbmProfile: (String, String) -> Unit,
    onDuplicateKbmProfile: (String) -> Unit,
    onDeleteKbmProfile: (String) -> Unit,
    onUndoDeleteKbmProfile: () -> Unit,
    onExportKbmShareCode: (KbmProfile) -> String,
    onImportKbmShareCode: (String) -> KbmImportResult,
    onTogglePrivacyScreen: () -> Unit,
    onToggleAutoPrivacy: () -> Unit,
    onSetPrivacyOverlay: (Boolean) -> Unit,
    onToggleLockOnDisconnect: () -> Unit,
    onUnlockNow: () -> Unit,
    onSendCtrlAltDel: () -> Unit,
    onDisconnect: () -> Unit,
    edgeAutoHide: Boolean,
    onToggleEdgeAutoHide: (Boolean) -> Unit,
    capsuleSize: CapsuleSize = CapsuleSize.Medium,
    onCapsuleSizeChange: (CapsuleSize) -> Unit = {},
    capsuleAvoidCutout: Boolean = false,
    onCapsuleAvoidCutoutChange: (Boolean) -> Unit = {},
    onNativeMultiTouchChange: (Boolean) -> Unit,
    onSetScrollSpeedPct: (Int) -> Unit = {},
    onSetTrackpadSensitivityPct: (Int) -> Unit = {},
    onUpdateFeedbackPrefs: ((FeedbackPrefs) -> FeedbackPrefs) -> Unit = {},
    onResetFeedbackPrefs: () -> Unit = {},
    onSetGlassTranslucency: (Int, Boolean) -> Unit = { _, _ -> },
    onSetGlassBlur: (Int, Boolean) -> Unit = { _, _ -> },
    morphOrder: List<String>,
    onMorphOrderChange: (List<String>) -> Unit,
    customMorphKeys: List<MorphShortcutDef>,
    onAddCustomMorphKey: (MorphShortcutDef) -> Unit,
    onDeleteCustomMorphKey: (String) -> Unit,
    morphWidthPct: Int,
    onMorphWidthPctChange: (Int) -> Unit,
    onMorphWidthPreviewActiveChange: (Boolean) -> Unit = {},
    onResetMorphShortcuts: () -> Unit,
    fileTransfers: List<FileTransferSnapshot> = emptyList(),
    onSendFiles: () -> Unit = {},
    onOpenRemoteFileDir: () -> Unit = {},
    onCancelTransfer: (String) -> Unit = {},
    onRetryTransfer: (String) -> Unit = {},
    onDismissTransfer: (String) -> Unit,
    onReplayTouchDemo: () -> Unit,
    onResetOnboarding: () -> Unit,
    onShowToast: (String) -> Unit,
) {
    val zh = LocalUiChinese.current
    val cfg = LocalConfiguration.current
    val density = LocalDensity.current
    val translucency = LocalGlassTranslucency.current
    val glassBlur = LocalGlassBlur.current
    val canCreateVirtualDisplay = state.sessionPhase == SessionPhase.Connected &&
        state.monitors.count { it.isVirtual } < MAX_VIRTUAL_DISPLAYS

    var viewportSizePx by remember { mutableStateOf(IntSize.Zero) }
    var viewportOffsetInRoot by remember { mutableStateOf(Offset.Zero) }
    var sheetOffsetInRoot by remember { mutableStateOf(Offset.Zero) }

    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .onGloballyPositioned { coords ->
                viewportSizePx = coords.size
                viewportOffsetInRoot = coords.positionInRoot()
            }
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onClose,
            ),
        contentAlignment = Alignment.Center,
    ) {
        val availW = maxWidth
        val availH = maxHeight
        val isDual = availW >= 580.dp
        val isTablet = availW >= 960.dp && availH >= 560.dp
        val isNarrow = availW < 390.dp

        // FullscreenControlCenterPopover only renders inside immersive AppLayer.Fullscreen
        // (systemBars hidden). Reading statusBars/navigationBars/systemBars here causes a
        // 1-2 frame layout bounce when returning from non-immersive system pickers.
        val layoutDirection = LocalLayoutDirection.current
        val symHorizInset = with(density) {
            maxOf(
                WindowInsets.displayCutout.getLeft(density, layoutDirection),
                WindowInsets.displayCutout.getRight(density, layoutDirection),
            ).toDp()
        }
        val topInset = with(density) {
            WindowInsets.displayCutout.getTop(density).toDp()
        }
        val bottomInset = with(density) {
            WindowInsets.displayCutout.getBottom(density).toDp()
        }
        val horizPad = maxOf(symHorizInset + 8.dp, 12.dp)
        val topPad = topInset + 12.dp
        val bottomPad = bottomInset + 12.dp
        val slotPadding = PaddingValues(
            start = horizPad,
            end = horizPad,
            top = topPad,
            bottom = bottomPad,
        )
        val effectiveW = (availW - horizPad * 2).coerceAtLeast(if (isDual) 320.dp else 260.dp)
        val effectiveH = (availH - topPad - bottomPad).coerceAtLeast(220.dp)
        val sheetWidth = if (isDual) {
            minOf(effectiveW, if (isTablet) 820.dp else 760.dp).coerceAtLeast(320.dp)
        } else {
            minOf(effectiveW, 420.dp).coerceAtLeast(260.dp)
        }
        val dualMaxHeight = minOf(effectiveH, CcLayout.dualMaxHeight)
        val singleMaxHeight = minOf(effectiveH, CcLayout.singleMaxHeight)
        val isDualSubpage = isDual && menuPage != ControlCenterPage.Root

        val sheetCorner = when {
            isTablet -> 30.dp
            isNarrow -> 26.dp
            else -> 28.dp
        }
        val sheetPadTop = when {
            isTablet -> 15.dp
            isNarrow -> 11.dp
            else -> 12.dp
        }
        val sheetPadH = when {
            isTablet -> 18.dp
            isNarrow -> 11.dp
            else -> 16.dp
        }
        val sheetPadBottom = when {
            isTablet -> 16.dp
            isNarrow -> 12.dp
            else -> 13.dp
        }
        val sheetShape = RoundedCornerShape(sheetCorner)
        val slideOffsetPx = with(density) { 12.dp.roundToPx() }
        val blurPx = with(density) { scaleGlassBlurRadius(16.dp, glassBlur).toPx() }
        val glassEffect = remember(blurPx) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                createCcGlassRenderEffect(blurPx, 2.0f)
            } else {
                null
            }
        }

        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(slotPadding),
            contentAlignment = Alignment.Center,
        ) {
            val heightModifier = if (isDualSubpage) {
                Modifier.height(dualMaxHeight)
            } else {
                Modifier.heightIn(max = if (isDual) dualMaxHeight else singleMaxHeight)
            }

            Box(
                modifier = Modifier
                    .width(sheetWidth)
                    .animateContentSize(
                        animationSpec = spring(dampingRatio = 0.82f, stiffness = 420f),
                    )
                    .then(heightModifier)
                    .shadow(
                        elevation = 24.dp,
                        shape = sheetShape,
                        ambientColor = Color(0x8F000000),
                        spotColor = Color(0x8F000000),
                    )
                    .clip(sheetShape)
                    .onGloballyPositioned { coords ->
                        sheetOffsetInRoot = coords.positionInRoot()
                    }
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                    ) {},
            ) {
                ControlCenterBackdropLayers(
                    translucency = translucency,
                    glassEffect = glassEffect,
                    viewportSizePx = viewportSizePx,
                    viewportOffsetInRoot = viewportOffsetInRoot,
                    sheetOffsetInRoot = sheetOffsetInRoot,
                    modifier = Modifier.matchParentSize(),
                )

                // Content host
                Box(
                    modifier = (if (isDualSubpage) Modifier.fillMaxSize() else Modifier.fillMaxWidth())
                        .padding(
                            start = sheetPadH,
                            top = sheetPadTop,
                            end = sheetPadH,
                            bottom = sheetPadBottom,
                        ),
                ) {
                    AnimatedContent(
                        targetState = menuPage to state.pageGeneration,
                        transitionSpec = {
                            val goingForward =
                                (targetState.first != ControlCenterPage.Root && initialState.first == ControlCenterPage.Root) ||
                                    (initialState.first == ControlCenterPage.KeyboardMouse &&
                                        targetState.first == ControlCenterPage.KeyboardMouseProfiles)
                            if (goingForward) {
                                (fadeIn(tween(220)) + slideInHorizontally(tween(220)) { slideOffsetPx }) togetherWith
                                    (fadeOut(tween(180)) + slideOutHorizontally(tween(220)) { -slideOffsetPx })
                            } else {
                                (fadeIn(tween(220)) + slideInHorizontally(tween(220)) { -slideOffsetPx }) togetherWith
                                    (fadeOut(tween(180)) + slideOutHorizontally(tween(220)) { slideOffsetPx })
                            }
                        },
                        label = "controlCenterPage",
                    ) { (page, generation) ->
                        when (page) {
                            ControlCenterPage.Root -> ControlCenterRootPage(
                                state = state,
                                liveStats = liveStats,
                                isDual = isDual,
                                isTablet = isTablet,
                                isNarrow = isNarrow,
                                canCreateVirtualDisplay = canCreateVirtualDisplay,
                                fileTransfers = fileTransfers,
                                gameMouseActive = gameMouseActive,
                                onToggleGameMouse = onToggleGameMouse,
                                onSetClipboardSyncEnabled = onSetClipboardSyncEnabled,
                                onTogglePrivacyScreen = onTogglePrivacyScreen,
                                onToggleVirtualGamepad = onToggleVirtualGamepad,
                                onToggleVirtualKbm = onToggleVirtualKbm,
                                onSelectMonitor = onSelectMonitor,
                                onOpenCreateVirtualDisplay = onOpenCreateVirtualDisplay,
                                onToggleAudioEnabled = onToggleAudioEnabled,
                                onEditVolume = { control, stage, value -> onEditVolume(generation, control, stage, value) },
                                onToggleHostAudioMute = onToggleHostAudioMute,
                                edgeAutoHide = edgeAutoHide,
                                onToggleEdgeAutoHide = onToggleEdgeAutoHide,
                                onNativeMultiTouchChange = onNativeMultiTouchChange,
                                morphOrderCount = morphOrder.size,
                                onSendFiles = onSendFiles,
                                onOpenRemoteFileDir = onOpenRemoteFileDir,
                                onShowToast = onShowToast,
                                onClose = onClose,
                                onNavigate = onNavigate,
                            )

                            ControlCenterPage.Files -> ControlCenterFilesPage(
                                activePeerId = state.activeDevice?.id,
                                peerName = state.activeDevice?.name.orEmpty(),
                                transfers = fileTransfers,
                                isDual = isDual,
                                onSendFiles = onSendFiles,
                                onOpenRemoteFileDir = onOpenRemoteFileDir,
                                onCancel = onCancelTransfer,
                                onRetry = onRetryTransfer,
                                onDismiss = onDismissTransfer,
                                onShowToast = onShowToast,
                                onBack = { onNavigate(ControlCenterPage.Root) },
                                onClose = onClose,
                            )

                            ControlCenterPage.Display -> ControlCenterDisplayPage(
                                state = state,
                                isDual = isDual,
                                onSetMonitorDpi = onSetMonitorDpi,
                                onToggleRememberMonitorDpi = onToggleRememberMonitorDpi,
                                canCreate = canCreateVirtualDisplay,
                                onBack = { onNavigate(ControlCenterPage.Root) },
                                onClose = onClose,
                                onSelectMonitor = onSelectMonitor,
                                onCloseVirtualDisplay = onCloseVirtualDisplay,
                                onSetVirtualMain = onSetVirtualMain,
                                onOpenCreateVirtualDisplay = onOpenCreateVirtualDisplay,
                            )

                            ControlCenterPage.Quality -> ControlCenterQualityPage(
                                state = state,
                                liveStats = liveStats,
                                isDual = isDual,
                                onBack = { onNavigate(ControlCenterPage.Root) },
                                onClose = onClose,
                                onUpdateQuality = onUpdateQuality,
                            )

                            ControlCenterPage.Audio -> ControlCenterAudioPage(
                                audio = state.audio,
                                isDual = isDual,
                                onBack = { onNavigate(ControlCenterPage.Root) },
                                onClose = onClose,
                                onSetLossless = onSetAudioLossless,
                                onSetChannels = onSetAudioChannels,
                            )

                            ControlCenterPage.Gamepad -> ControlCenterGamepadPage(
                                virtualGamepadOpen = state.virtualGamepadOpen,
                                gamepadDriverStatus = state.gamepadDriverStatus,
                                gamepadDriverError = state.gamepadDriverError,
                                layout = gamepadLayout,
                                isDual = isDual,
                                onBack = { onNavigate(ControlCenterPage.Root) },
                                onClose = onClose,
                                onToggleGamepad = onToggleVirtualGamepad,
                                onStartEditLayout = onStartEditGamepadLayout,
                                onLayoutChange = onGamepadLayoutChange,
                                onInstallDriver = onInstallGamepadDriver,
                            )

                            ControlCenterPage.KeyboardMouse -> Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .verticalScroll(rememberScrollState()),
                            ) {
                                ControlCenterKbmPage(
                                    enabled = state.virtualKbmOpen,
                                    activeProfile = activeKbmProfile,
                                    profiles = kbmProfiles,
                                    zh = zh,
                                    onBack = { onNavigate(ControlCenterPage.Root) },
                                    onToggleEnabled = onToggleVirtualKbm,
                                    onSelectProfile = onSelectKbmProfile,
                                    onOpenManageProfiles = { onNavigate(ControlCenterPage.KeyboardMouseProfiles) },
                                    onSetCameraMode = onSetKbmCameraMode,
                                    onSetBlankTapMode = onSetKbmBlankTapMode,
                                    onSetSensitivity = onSetKbmSensitivity,
                                    onSetOpacity = onSetKbmOpacity,
                                    onPreviewOpacity = onPreviewKbmOpacity,
                                    hasGyroscope = hasGyroscope,
                                    onSetGyroMode = onSetKbmGyroMode,
                                    onSetGyroSensitivity = onSetKbmGyroSensitivity,
                                    onOpenEditLayout = onStartEditKbmLayout,
                                )
                            }

                            ControlCenterPage.KeyboardMouseProfiles -> Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .verticalScroll(rememberScrollState()),
                            ) {
                                ControlCenterKbmProfilesPage(
                                    activeProfileId = activeKbmProfile.id,
                                    profiles = kbmProfiles,
                                    isPortrait = cfg.orientation == android.content.res.Configuration.ORIENTATION_PORTRAIT,
                                    zh = zh,
                                    onBack = { onNavigate(ControlCenterPage.KeyboardMouse) },
                                    onSelectProfile = onSelectKbmProfile,
                                    onCreateProfile = onCreateKbmProfile,
                                    onRenameProfile = onRenameKbmProfile,
                                    onDuplicateProfile = onDuplicateKbmProfile,
                                    onDeleteProfile = onDeleteKbmProfile,
                                    deletedProfileName = deletedKbmProfileName,
                                    onUndoDelete = onUndoDeleteKbmProfile,
                                    onExportShareCode = onExportKbmShareCode,
                                    onImportShareCode = onImportKbmShareCode,
                                )
                            }

                            ControlCenterPage.Security -> ControlCenterSecurityPage(
                                state = state,
                                isDual = isDual,
                                onBack = { onNavigate(ControlCenterPage.Root) },
                                onClose = onClose,
                                onTogglePrivacyScreen = onTogglePrivacyScreen,
                                onToggleAutoPrivacy = onToggleAutoPrivacy,
                                onSetPrivacyOverlay = onSetPrivacyOverlay,
                                onToggleLockOnDisconnect = onToggleLockOnDisconnect,
                                onUnlockNow = onUnlockNow,
                                onSendCtrlAltDel = onSendCtrlAltDel,
                                onShowToast = onShowToast,
                            )

                            ControlCenterPage.KeyboardShortcuts -> Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .verticalScroll(rememberScrollState()),
                            ) {
                                MorphShortcutCustomizerContent(
                                    isEn = !zh,
                                    order = morphOrder,
                                    customKeys = customMorphKeys,
                                    onAddCustomKey = onAddCustomMorphKey,
                                    onDeleteCustomKey = onDeleteCustomMorphKey,
                                    widthPct = morphWidthPct,
                                    onWidthPctChange = onMorphWidthPctChange,
                                    onWidthPreviewActiveChange = onMorphWidthPreviewActiveChange,
                                    onBack = { onNavigate(ControlCenterPage.Root) },
                                    onOrderChange = onMorphOrderChange,
                                    onResetDefault = onResetMorphShortcuts,
                                    onShowToast = onShowToast,
                                    macHost = state.hostMac,
                                )
                            }

                            ControlCenterPage.TouchFeedback -> ControlCenterTouchFeedbackPage(
                                prefs = state.feedbackPrefs,
                                scrollSpeedPct = state.scrollSpeedPct,
                                trackpadSensitivityPct = state.trackpadSensitivityPct,
                                capsuleSize = capsuleSize,
                                capsuleAvoidCutout = capsuleAvoidCutout,
                                glassTranslucency = state.glassTranslucency,
                                glassBlur = state.glassBlur,
                                isDual = isDual,
                                onUpdate = onUpdateFeedbackPrefs,
                                onSetScrollSpeedPct = onSetScrollSpeedPct,
                                onSetTrackpadSensitivityPct = onSetTrackpadSensitivityPct,
                                onCapsuleSizeChange = onCapsuleSizeChange,
                                onCapsuleAvoidCutoutChange = onCapsuleAvoidCutoutChange,
                                onSetGlassTranslucency = onSetGlassTranslucency,
                                onSetGlassBlur = onSetGlassBlur,
                                onReset = onResetFeedbackPrefs,
                                onBack = { onNavigate(ControlCenterPage.Root) },
                                onClose = onClose,
                            )

                            ControlCenterPage.Guide -> Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .verticalScroll(rememberScrollState()),
                            ) {
                                ControlCenterGuidePage(
                                    activeMode = state.touchMode,
                                    isEn = !zh,
                                    onBack = { onNavigate(ControlCenterPage.Root) },
                                    onReplayTouchDemo = onReplayTouchDemo,
                                    onResetGuide = onResetOnboarding,
                                    macHost = state.hostMac,
                                )
                            }
                        }
                    }
                }

                // Layer 4: Directional 135deg Optical Rim (1.25.dp)
                Box(
                    modifier = Modifier
                        .matchParentSize()
                        .border(1.25.dp, CcSheetOpticalRimBrush, sheetShape),
                )
            }
        }
    }
}

@Composable
private fun ControlCenterRootPage(
    state: RcUiState,
    liveStats: State<LiveStats>,
    isDual: Boolean,
    isTablet: Boolean,
    isNarrow: Boolean,
    canCreateVirtualDisplay: Boolean,
    fileTransfers: List<FileTransferSnapshot>,
    gameMouseActive: Boolean,
    onToggleGameMouse: (() -> Unit)?,
    onSetClipboardSyncEnabled: (Boolean) -> Unit,
    onTogglePrivacyScreen: () -> Unit,
    onToggleVirtualGamepad: (Boolean) -> Unit,
    onToggleVirtualKbm: (Boolean) -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onEditVolume: (String, String, Int?) -> Unit,
    onToggleHostAudioMute: () -> Unit,
    edgeAutoHide: Boolean,
    onToggleEdgeAutoHide: (Boolean) -> Unit,
    onNativeMultiTouchChange: (Boolean) -> Unit,
    morphOrderCount: Int,
    onSendFiles: () -> Unit,
    onOpenRemoteFileDir: () -> Unit,
    onShowToast: (String) -> Unit,
    onClose: () -> Unit,
    onNavigate: (ControlCenterPage) -> Unit,
) {
    val zh = LocalUiChinese.current
    val pathKind by remember(liveStats) { derivedStateOf { liveStats.value.pathKind } }
    val showVpnHint by remember(liveStats, state.proxyVpnActive, state.sessionPhase) {
        derivedStateOf {
            if (!state.proxyVpnActive) {
                false
            } else {
                val stats = liveStats.value
                state.sessionPhase == SessionPhase.Paused ||
                    stats.pathKind == "public" ||
                    (stats.pathKind == "relay" && stats.rttMs >= 150)
            }
        }
    }
    val fallbackPc = MobileUiStrings.commonComputer(zh)
    val deviceTitle = state.activeDevice?.name?.ifBlank { fallbackPc } ?: fallbackPc
    val resSummary = when (state.quality.resPreset) {
        0 -> MobileUiStrings.sessionFsAuto(zh)
        1 -> MobileUiStrings.sessionFsNative(zh)
        else -> "${state.quality.resPreset}p"
    }
    val fpsSummary = if (state.quality.fpsPreset == 0) MobileUiStrings.sessionFsAuto(zh) else "${state.quality.fpsPreset}fps"
    val pathShort = when (pathKind) {
        "direct" -> MobileUiStrings.devicesStatusDirect(zh)
        "relay" -> MobileUiStrings.devicesStatusRelay(zh)
        else -> ""
    }
    val qualitySummary = if (pathShort.isNotEmpty()) {
        "$pathShort · $resSummary · $fpsSummary"
    } else {
        "$resSummary · $fpsSummary"
    }

    val pageGap = when {
        isTablet -> CcLayout.pageGapTablet
        isNarrow -> CcLayout.pageGapNarrow
        else -> CcLayout.pageGap
    }

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(pageGap),
    ) {
        ControlCenterTopBar(
            deviceTitle = deviceTitle,
            liveStats = liveStats,
            state = state,
            isDual = isDual,
            canCreateVirtualDisplay = canCreateVirtualDisplay,
            onSelectMonitor = onSelectMonitor,
            onOpenCreateVirtualDisplay = onOpenCreateVirtualDisplay,
            onManageDisplays = { onNavigate(ControlCenterPage.Display) },
            onClose = onClose,
        )
        if (showVpnHint) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(Color(0x24FFD166))
                    .border(0.5.dp, Color(0x57FFD166), RoundedCornerShape(12.dp))
                    .padding(horizontal = 10.dp, vertical = 6.dp),
            ) {
                Text(
                    text = MobileUiStrings.sessionFsVpnDegradeHint(zh),
                    color = CcWarn,
                    fontSize = 10.5.sp,
                    lineHeight = 14.sp,
                )
            }
        }

        val leftColumn: @Composable (Modifier) -> Unit = { colModifier ->
            Column(
                modifier = colModifier,
                verticalArrangement = Arrangement.spacedBy(
                    when {
                        isTablet -> CcLayout.pillsToAudioGapTablet
                        isDual -> CcLayout.pillsToAudioGapDual
                        else -> CcLayout.pillsToAudioGap
                    },
                ),
            ) {
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(
                        when {
                            isTablet -> CcLayout.orbToPillsGapTablet
                            isDual -> CcLayout.orbToPillsGapDual
                            else -> CcLayout.orbToPillsGap
                        },
                    ),
                ) {
                    ControlCenterOrbRow(
                        state = state,
                        isTablet = isTablet,
                        isNarrow = isNarrow,
                        gameMouseActive = gameMouseActive,
                        onToggleGameMouse = onToggleGameMouse,
                        onSetClipboardSyncEnabled = onSetClipboardSyncEnabled,
                        onTogglePrivacyScreen = onTogglePrivacyScreen,
                        edgeAutoHide = edgeAutoHide,
                        onToggleEdgeAutoHide = onToggleEdgeAutoHide,
                        onNativeMultiTouchChange = onNativeMultiTouchChange,
                        onShowToast = onShowToast,
                    )

                    ControlCenterSplitPills(
                        state = state,
                        isTablet = isTablet,
                        isNarrow = isNarrow,
                        onToggleVirtualGamepad = onToggleVirtualGamepad,
                        onToggleVirtualKbm = onToggleVirtualKbm,
                        onOpenGamepad = { onNavigate(ControlCenterPage.Gamepad) },
                        onOpenKbm = { onNavigate(ControlCenterPage.KeyboardMouse) },
                    )
                }

                ControlCenterAudioCard(
                    audio = state.audio,
                    isTablet = isTablet,
                    onToggleHostAudioMute = onToggleHostAudioMute,
                    onToggleAudioEnabled = onToggleAudioEnabled,
                    onEditVolume = onEditVolume,
                    onOpenAudioSettings = { onNavigate(ControlCenterPage.Audio) },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

        val rightColumn: @Composable (Modifier) -> Unit = { colModifier ->
            Column(
                modifier = colModifier,
                verticalArrangement = Arrangement.spacedBy(if (isTablet) CcLayout.cardGapTablet else CcLayout.cardGap),
            ) {
                ControlCenterUnifiedNavCard(
                    state = state,
                    isNarrow = isNarrow,
                    stretchRows = isDual,
                    qualitySummary = qualitySummary,
                    morphOrderCount = morphOrderCount,
                    onNavigate = onNavigate,
                    modifier = if (isDual) Modifier.fillMaxWidth().weight(1f) else Modifier.fillMaxWidth(),
                )

                ControlCenterFileTransferCard(
                    fileTransfers = fileTransfers,
                    isDual = isDual,
                    isTablet = isTablet,
                    isNarrow = isNarrow,
                    onSendFiles = onSendFiles,
                    onOpenRemoteFileDir = onOpenRemoteFileDir,
                    onOpenFiles = { onNavigate(ControlCenterPage.Files) },
                )
            }
        }

        if (isDual) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(IntrinsicSize.Min),
                    horizontalArrangement = Arrangement.spacedBy(if (isTablet) CcLayout.columnGapTablet else CcLayout.columnGap),
                    verticalAlignment = Alignment.Top,
                ) {
                    leftColumn(Modifier.weight(48f))
                    rightColumn(Modifier.weight(52f).fillMaxHeight())
                }
            }
        } else {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                leftColumn(Modifier.fillMaxWidth())
                rightColumn(Modifier.fillMaxWidth())
            }
        }
    }
}

@Composable
private fun ControlCenterTopBar(
    deviceTitle: String,
    liveStats: State<LiveStats>,
    state: RcUiState,
    isDual: Boolean,
    canCreateVirtualDisplay: Boolean,
    onSelectMonitor: (Int) -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
    onManageDisplays: () -> Unit,
    onClose: () -> Unit,
) {
    val zh = LocalUiChinese.current
    val telemetryBlock: @Composable () -> Unit = {
        val stats = liveStats.value
        val tnumStyle = TextStyle(fontFeatureSettings = "tnum")
        Row(
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "${stats.fps} fps",
                color = Color(0xE0FFFFFF),
                fontSize = 11.5.sp,
                fontWeight = FontWeight.Medium,
                style = tnumStyle,
                textAlign = TextAlign.End,
                maxLines = 1,
                softWrap = false,
                modifier = Modifier.widthIn(min = 46.dp),
            )
            Text(
                text = " · ",
                color = Color(0xE0FFFFFF),
                fontSize = 11.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                softWrap = false,
            )
            Text(
                text = "${stats.rttMs} ms",
                color = CcPingGreen,
                fontSize = 11.5.sp,
                fontWeight = FontWeight.SemiBold,
                style = tnumStyle,
                textAlign = TextAlign.Start,
                maxLines = 1,
                softWrap = false,
                modifier = Modifier.widthIn(min = 46.dp),
            )
        }
    }

    val dispGroup: @Composable (Modifier) -> Unit = { groupModifier ->
        Row(
            modifier = groupModifier
                .clip(CircleShape)
                .background(Color(0x16FFFFFF))
                .border(0.75.dp, CcGlassRimBrush, CircleShape)
                .padding(start = 2.dp, top = 2.dp, end = 4.dp, bottom = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(
                modifier = Modifier
                    .weight(1f, fill = !isDual)
                    .horizontalScroll(rememberScrollState()),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (state.monitors.isEmpty()) {
                    Text(
                        text = MobileUiStrings.displayVdNoDisplayTitle(zh),
                        color = CcText3,
                        fontSize = 11.sp,
                        maxLines = 1,
                        modifier = Modifier.padding(horizontal = 8.dp),
                    )
                } else {
                    state.monitors.forEachIndexed { idx, _ ->
                        val active = idx == state.currentMonitorIndex
                        val title = monitorTitle(zh, state.monitors, idx)
                        Box(
                            modifier = Modifier
                                .height(24.dp)
                                .clip(CircleShape)
                                .background(if (active) CcWhiteActive else Color.Transparent)
                                .liquidPress(pressedScale = 0.955f) { onSelectMonitor(idx) }
                                .padding(horizontal = 10.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = title,
                                color = if (active) CcInkDark else Color(0xE0FFFFFF),
                                fontSize = 11.sp,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                                maxLines = 1,
                            )
                        }
                    }
                }

                if (!state.hostMac || state.vdriverStatus == VDRIVER_INSTALLED) {
                    Box(
                        modifier = Modifier
                            .size(24.dp)
                            .clip(CircleShape)
                            .background(Color(0x1AFFFFFF))
                            .alpha(if (canCreateVirtualDisplay) 1f else 0.42f)
                            .semantics { contentDescription = MobileUiStrings.displayCreateVirtualDisplay(zh) }
                            .then(
                                if (canCreateVirtualDisplay) {
                                    Modifier.liquidPress(pressedScale = 0.92f, onClick = onOpenCreateVirtualDisplay)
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
                            modifier = Modifier.size(13.dp),
                        )
                    }
                }
            }

            Row(
                modifier = Modifier
                    .height(24.dp)
                    .clip(CircleShape)
                    .liquidPress(pressedScale = 0.955f, onClick = onManageDisplays)
                    .padding(start = 8.dp, end = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = MobileUiStrings.sessionFsManage(zh),
                    color = Color(0xD1FFFFFF),
                    fontSize = 11.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                )
                Icon(
                    imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                    contentDescription = null,
                    tint = CcText3,
                    modifier = Modifier.size(12.dp),
                )
            }
        }
    }

    val closeButton: @Composable () -> Unit = {
        CcCircleIconButton(
            icon = Icons.Rounded.Close,
            contentDescription = MobileUiStrings.commonClose(zh),
            onClick = onClose,
        )
    }

    if (isDual) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(30.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                StatusDot(color = CcGreen, size = 6.5.dp)
                Text(
                    text = deviceTitle,
                    color = Color.White,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.15).sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.widthIn(max = 148.dp),
                )
                Box(
                    modifier = Modifier
                        .width(1.dp)
                        .height(11.dp)
                        .background(CcHeaderSep),
                )
                telemetryBlock()
            }
            Box(
                modifier = Modifier
                    .width(1.dp)
                    .height(11.dp)
                    .background(CcHeaderSep),
            )
            Box(
                modifier = Modifier.weight(1f),
                contentAlignment = Alignment.CenterStart,
            ) {
                dispGroup(Modifier)
            }
            closeButton()
        }
    } else {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 28.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                Row(
                    modifier = Modifier.weight(1f),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(7.dp),
                ) {
                    StatusDot(color = CcGreen, size = 6.5.dp)
                    Text(
                        text = deviceTitle,
                        color = Color.White,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    Box(
                        modifier = Modifier
                            .width(1.dp)
                            .height(11.dp)
                            .background(CcHeaderSep),
                    )
                    telemetryBlock()
                }
                closeButton()
            }
            dispGroup(Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun CcCircleIconButton(
    icon: ImageVector,
    contentDescription: String,
    size: Dp = 28.dp,
    iconSize: Dp = 13.dp,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .size(size)
            .clip(CircleShape)
            .background(Color(0x1DFFFFFF))
            .border(0.75.dp, CcGlassRimBrush, CircleShape)
            .semantics { this.contentDescription = contentDescription }
            .liquidPress(pressedScale = 0.92f, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = Color(0xF0FFFFFF),
            modifier = Modifier.size(iconSize),
        )
    }
}

@Composable
private fun ControlCenterOrbRow(
    state: RcUiState,
    isTablet: Boolean,
    isNarrow: Boolean,
    gameMouseActive: Boolean,
    onToggleGameMouse: (() -> Unit)?,
    onSetClipboardSyncEnabled: (Boolean) -> Unit,
    onTogglePrivacyScreen: () -> Unit,
    edgeAutoHide: Boolean,
    onToggleEdgeAutoHide: (Boolean) -> Unit,
    onNativeMultiTouchChange: (Boolean) -> Unit,
    onShowToast: (String) -> Unit,
) {
    val zh = LocalUiChinese.current
    val orbSize = when {
        isTablet -> CcLayout.orbSizeTablet
        isNarrow -> CcLayout.orbSizeNarrow
        else -> CcLayout.orbSize
    }
    val privacyChecked = state.pendingPrivacy ?: state.privacyScreen
    val canTogglePrivacy = state.sessionPhase == SessionPhase.Connected &&
        state.privacyAllowed &&
        state.pendingPrivacy == null
    val direct = state.touchMode == TouchMode.Direct
    val canUseNativeTouch = !state.hostMac && direct && state.hostSupportsMultiTouch
    val nativeChecked = canUseNativeTouch && state.nativeMultiTouch

    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(CcLayout.orbGap),
        verticalAlignment = Alignment.Top,
    ) {
        OrbToggleItem(
            icon = Icons.Rounded.VisibilityOff,
            label = MobileUiStrings.securityPrivacyShort(zh),
            active = privacyChecked,
            enabled = canTogglePrivacy,
            orbSize = orbSize,
            isNarrow = isNarrow,
            onClick = {
                if (canTogglePrivacy) {
                    onTogglePrivacyScreen()
                } else if (!state.privacyAllowed) {
                    onShowToast(MobileUiStrings.securityPrivacyNoPerm(zh))
                }
            },
            modifier = Modifier.weight(1f),
        )
        OrbToggleItem(
            icon = Icons.Rounded.Mouse,
            label = MobileUiStrings.sessionGameMouse(zh),
            active = gameMouseActive,
            enabled = onToggleGameMouse != null,
            orbSize = orbSize,
            isNarrow = isNarrow,
            onClick = { onToggleGameMouse?.invoke() },
            modifier = Modifier.weight(1f),
        )
        OrbToggleItem(
            icon = Icons.Rounded.ContentPaste,
            label = MobileUiStrings.sessionCcClipboard(zh),
            active = state.clipboardSyncEnabled,
            enabled = true,
            orbSize = orbSize,
            isNarrow = isNarrow,
            onClick = { onSetClipboardSyncEnabled(!state.clipboardSyncEnabled) },
            modifier = Modifier.weight(1f),
        )
        OrbToggleItem(
            icon = Icons.Rounded.TouchApp,
            label = MobileUiStrings.sessionCcNativeTouch(zh),
            active = nativeChecked,
            enabled = canUseNativeTouch,
            orbSize = orbSize,
            isNarrow = isNarrow,
            onClick = {
                if (canUseNativeTouch) {
                    onNativeMultiTouchChange(!state.nativeMultiTouch)
                } else {
                    val hint = when {
                        state.hostMac -> if (!zh) "Unavailable on Mac host" else "Mac 被控端暂不支持原生多点触控"
                        !direct -> if (!zh) "Switch to Direct mode first" else "请先切换到直触模式"
                        else -> if (!zh) "Host does not support native multi-touch" else "需要支持此功能的 Windows 被控端"
                    }
                    onShowToast(hint)
                }
            },
            modifier = Modifier.weight(1f),
        )
        OrbToggleItem(
            icon = Icons.AutoMirrored.Rounded.ViewSidebar,
            label = MobileUiStrings.sessionEdgeHide(zh),
            active = edgeAutoHide,
            enabled = true,
            orbSize = orbSize,
            isNarrow = isNarrow,
            onClick = { onToggleEdgeAutoHide(!edgeAutoHide) },
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun OrbToggleItem(
    icon: ImageVector,
    label: String,
    active: Boolean,
    enabled: Boolean,
    orbSize: Dp,
    isNarrow: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val zh = LocalUiChinese.current
    val bg by animateColorAsState(
        targetValue = if (active) CcWhiteActive else Color(0x1BFFFFFF),
        animationSpec = tween(180),
        label = "orbBg",
    )
    val iconTint by animateColorAsState(
        targetValue = if (active) CcInkDark else Color(0xEBFFFFFF),
        animationSpec = tween(180),
        label = "orbIcon",
    )
    Column(
        modifier = modifier.alpha(if (enabled) 1f else 0.48f),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Box(
            modifier = Modifier
                .size(orbSize)
                .clip(CircleShape)
                .background(bg)
                .border(
                    width = 0.85.dp,
                    brush = if (active) CcWhiteActiveRimBrush else CcGlassRimBrush,
                    shape = CircleShape,
                )
                .liquidPress(pressedScale = 0.94f, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = label,
                tint = iconTint,
                modifier = Modifier.size(if (isNarrow) CcLayout.orbIconSizeNarrow else CcLayout.orbIconSize),
            )
        }
        Text(
            text = label,
            color = Color(0xEDFFFFFF),
            fontSize = if (isNarrow) 9.5.sp else 10.5.sp,
            lineHeight = 12.5.sp,
            letterSpacing = (-0.25).sp,
            fontWeight = FontWeight.Medium,
            textAlign = TextAlign.Center,
            maxLines = 1,
            softWrap = false,
        )
        Text(
            text = if (active) MobileUiStrings.sessionFsStateOn(zh) else MobileUiStrings.sessionFsStateOff(zh),
            color = if (active) Color(0xEBFFFFFF) else CcTextOff,
            fontSize = if (isNarrow) 9.sp else 9.5.sp,
            lineHeight = 11.sp,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun ControlCenterSplitPills(
    state: RcUiState,
    isTablet: Boolean,
    isNarrow: Boolean,
    onToggleVirtualGamepad: (Boolean) -> Unit,
    onToggleVirtualKbm: (Boolean) -> Unit,
    onOpenGamepad: () -> Unit,
    onOpenKbm: () -> Unit,
) {
    val zh = LocalUiChinese.current
    val pillH = when {
        isTablet -> CcLayout.splitPillHeightTablet
        isNarrow -> CcLayout.splitPillHeightNarrow
        else -> CcLayout.splitPillHeight
    }
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(CcLayout.splitPillGap),
    ) {
        if (!state.hostMac) {
            SplitTogglePill(
                icon = Icons.Rounded.SportsEsports,
                title = if (!zh) "Gamepad" else "虚拟手柄",
                active = state.virtualGamepadOpen,
                height = pillH,
                isNarrow = isNarrow,
                onToggle = { onToggleVirtualGamepad(!state.virtualGamepadOpen) },
                onOpenDetail = onOpenGamepad,
                modifier = Modifier.weight(1f),
            )
        }
        SplitTogglePill(
            icon = VirtualKbmIcon,
            title = MobileUiStrings.kbmTitle(zh),
            active = state.virtualKbmOpen,
            height = pillH,
            isNarrow = isNarrow,
            onToggle = { onToggleVirtualKbm(!state.virtualKbmOpen) },
            onOpenDetail = onOpenKbm,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun SplitTogglePill(
    icon: ImageVector,
    title: String,
    active: Boolean,
    height: Dp,
    isNarrow: Boolean,
    onToggle: () -> Unit,
    onOpenDetail: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val zh = LocalUiChinese.current
    val bg by animateColorAsState(
        targetValue = if (active) CcWhiteActive else Color(0x1AFFFFFF),
        animationSpec = tween(180),
        label = "splitBg",
    )
    val badgeBg by animateColorAsState(
        targetValue = if (active) Color(0x17141519) else Color(0x1FFFFFFF),
        animationSpec = tween(180),
        label = "splitBadgeBg",
    )
    val fg by animateColorAsState(
        targetValue = if (active) CcInkDark else Color(0xF5FFFFFF),
        animationSpec = tween(180),
        label = "splitFg",
    )
    val subFg by animateColorAsState(
        targetValue = if (active) Color(0xAD141519) else CcTextOff,
        animationSpec = tween(180),
        label = "splitSubFg",
    )
    val chevFg by animateColorAsState(
        targetValue = if (active) Color(0xA3141519) else Color(0xB3FFFFFF),
        animationSpec = tween(180),
        label = "splitChevFg",
    )
    val sepColor = if (active) Color(0x29141519) else Color(0x33FFFFFF)

    Row(
        modifier = modifier
            .height(height)
            .clip(CircleShape)
            .background(bg)
            .border(
                width = 0.85.dp,
                brush = if (active) CcWhiteActiveRimBrush else CcGlassRimBrush,
                shape = CircleShape,
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier = Modifier
                .weight(1f)
                .fillMaxHeight()
                .liquidPress(pressedScale = 0.96f, onClick = onToggle)
                .padding(start = 9.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(if (isNarrow) 24.dp else 26.dp)
                    .clip(CircleShape)
                    .background(badgeBg),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = fg,
                    modifier = Modifier.size(15.dp),
                )
            }
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(1.dp),
            ) {
                Text(
                    text = title,
                    color = fg,
                    fontSize = if (isNarrow) 11.sp else 11.5.sp,
                    lineHeight = 13.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = if (active) MobileUiStrings.sessionFsStateOn(zh) else MobileUiStrings.sessionFsStateOff(zh),
                    color = subFg,
                    fontSize = 9.5.sp,
                    lineHeight = 11.sp,
                    maxLines = 1,
                )
            }
        }
        Box(
            modifier = Modifier
                .width(0.5.dp)
                .height(20.dp)
                .background(sepColor),
        )
        Box(
            modifier = Modifier
                .width(if (isNarrow) 26.dp else 31.dp)
                .fillMaxHeight()
                .liquidPress(pressedScale = 0.92f, onClick = onOpenDetail)
                .padding(end = 3.dp),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = chevFg,
                modifier = Modifier.size(12.dp),
            )
        }
    }
}

@Composable
private fun ControlCenterAudioCard(
    audio: AudioState,
    isTablet: Boolean,
    onToggleHostAudioMute: () -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onEditVolume: (String, String, Int?) -> Unit,
    onOpenAudioSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val zh = LocalUiChinese.current
    val cardShape = RoundedCornerShape(24.dp)
    val sliderH = if (isTablet) CcLayout.sliderHeightTablet else CcLayout.sliderHeight

    Column(
        modifier = modifier
            .clip(cardShape)
            .background(CcGlassCardBrush)
            .border(0.9.dp, CcGlassRimBrush, cardShape)
            .padding(
                start = if (isTablet) 16.dp else 15.dp,
                top = if (isTablet) 14.dp else 13.dp,
                end = if (isTablet) 16.dp else 15.dp,
                bottom = if (isTablet) 15.dp else 14.dp,
            ),
        verticalArrangement = Arrangement.spacedBy(CcLayout.audioCardGap),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 20.dp)
                .padding(horizontal = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = MobileUiStrings.audioFsAudio(zh),
                color = CcText2,
                fontSize = 11.5.sp,
                lineHeight = 15.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
            )
            Spacer(modifier = Modifier.weight(1f))
            Row(
                modifier = Modifier
                    .clip(CircleShape)
                    .liquidPress(pressedScale = 0.95f, onClick = onOpenAudioSettings)
                    .padding(horizontal = 4.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = audio.statusSummary,
                    color = CcText3,
                    fontSize = 10.5.sp,
                    lineHeight = 14.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.widthIn(max = 185.dp),
                )
                Icon(
                    imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                    contentDescription = null,
                    tint = CcText3,
                    modifier = Modifier.size(12.dp),
                )
            }
        }

        LiquidCapsuleSlider(
            label = MobileUiStrings.audioFsHostSpeaker(zh),
            volume = audio.displayHostVolume,
            active = audio.displayHostVolume > 0,
            height = sliderH,
            activeIcon = Icons.AutoMirrored.Rounded.VolumeUp,
            mutedIcon = Icons.AutoMirrored.Rounded.VolumeOff,
            onToggleMute = onToggleHostAudioMute,
            onEdit = { stage, value -> onEditVolume("host_volume", stage, value) },
        )

        LiquidCapsuleSlider(
            label = MobileUiStrings.audioFsStreamToPhone(zh),
            volume = audio.displayVolume,
            active = audio.enabled && audio.volume > 0,
            height = sliderH,
            activeIcon = Icons.Rounded.Smartphone,
            mutedIcon = Icons.Rounded.PhonelinkOff,
            onToggleMute = onToggleAudioEnabled,
            onEdit = { stage, value -> onEditVolume("volume", stage, value) },
        )
    }
}

/**
 * In-bar capsule slider: full pill, NO circular knob, smooth rounded-pill clip mask,
 * dual-layer inverted-color clipping (#141519 dark ink on pure white fill, light ink on dark track).
 * Tapping the left icon zone toggles mute; dragging or tapping elsewhere scrubs volume.
 */
@Composable
private fun LiquidCapsuleSlider(
    label: String,
    volume: Int,
    active: Boolean,
    height: Dp,
    activeIcon: ImageVector = Icons.AutoMirrored.Rounded.VolumeUp,
    mutedIcon: ImageVector = Icons.AutoMirrored.Rounded.VolumeOff,
    onToggleMute: () -> Unit,
    onEdit: (String, Int?) -> Unit,
    modifier: Modifier = Modifier,
) {
    val zh = LocalUiChinese.current
    val context = LocalContext.current
    val density = LocalDensity.current
    val currentFeedbackPrefs by rememberUpdatedState(LocalFeedbackPrefs.current)
    val currentOnToggleMute by rememberUpdatedState(onToggleMute)
    val edit by rememberUpdatedState(onEdit)
    DisposableEffect(Unit) {
        onEdit("begin", null)
        onDispose { onEdit("dispose", null) }
    }

    var dragging by remember { mutableStateOf(false) }
    var dragFraction by remember { mutableStateOf(volume / 100f) }

    val shownVolume = if (dragging) (dragFraction * 100f).roundToInt().coerceIn(0, 100) else volume.coerceIn(0, 100)
    val targetFraction = (if (active) volume / 100f else 0f).coerceIn(0f, 1f)
    val animatedFraction by animateFloatAsState(
        targetValue = targetFraction,
        animationSpec = spring(dampingRatio = 0.85f, stiffness = 500f),
        label = "liquidSliderFrac",
    )
    val effectiveFraction = if (dragging) dragFraction.coerceIn(0f, 1f) else animatedFraction.coerceIn(0f, 1f)
    val isNowActive = if (dragging) shownVolume > 0 else active

    val fillAlpha by animateFloatAsState(
        targetValue = if (isNowActive) 1f else 0f,
        animationSpec = tween(160),
        label = "liquidSliderFillAlpha",
    )
    val dragScaleX by animateFloatAsState(
        targetValue = if (dragging) 1.01f else 1f,
        animationSpec = spring(dampingRatio = 0.8f, stiffness = 500f),
        label = "liquidSliderScaleX",
    )
    val dragScaleY by animateFloatAsState(
        targetValue = if (dragging) 1.07f else 1f,
        animationSpec = spring(dampingRatio = 0.8f, stiffness = 500f),
        label = "liquidSliderScaleY",
    )
    val iconTapZonePx = with(density) { 34.dp.toPx() }
    val valueText = if (!isNowActive) (if (!zh) "Muted" else "静音") else "$shownVolume%"

    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(height)
            .graphicsLayer {
                scaleX = dragScaleX
                scaleY = dragScaleY
            }
            .clip(CircleShape)
            .background(CcTrackDark)
            .border(0.5.dp, CcTrackRim, CircleShape)
            .pointerInput(iconTapZonePx) {
                fun xToFraction(xPx: Float): Float {
                    val w = size.width.toFloat().coerceAtLeast(1f)
                    return (xPx / w).coerceIn(0f, 1f)
                }

                val touchSlop = viewConfiguration.touchSlop
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = true)
                    var claimed = false
                    var lastFrac = xToFraction(down.position.x)
                    var lastPct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)

                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.firstOrNull { it.id == down.id } ?: break
                        if (change.isConsumed) return@awaitEachGesture
                        if (!change.pressed) {
                            change.consume()
                            if (down.position.x <= iconTapZonePx) {
                                playTouchHaptic(context, currentFeedbackPrefs.uiHaptic)
                                currentOnToggleMute()
                            } else {
                                lastFrac = xToFraction(change.position.x)
                                playTouchHaptic(context, currentFeedbackPrefs.uiHaptic)
                                edit("preview", (lastFrac * 100f).roundToInt().coerceIn(0, 100))
                                edit("finish", null)
                            }
                            return@awaitEachGesture
                        }
                        val delta = change.position - down.position
                        val absX = abs(delta.x)
                        val absY = abs(delta.y)
                        if (absX >= touchSlop || absY >= touchSlop) {
                            if (absX > absY * 1.15f) {
                                claimed = true
                                change.consume()
                                dragging = true
                                lastFrac = xToFraction(change.position.x)
                                dragFraction = lastFrac
                                lastPct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)
                                playTouchHaptic(context, currentFeedbackPrefs.uiHaptic)
                                edit("preview", lastPct)
                                break
                            } else {
                                return@awaitEachGesture
                            }
                        }
                    }

                    if (!claimed) return@awaitEachGesture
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
                                dragFraction = lastFrac
                                val pct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)
                                if (pct != lastPct) {
                                    lastPct = pct
                                    edit("preview", pct)
                                }
                            }
                        }
                    } finally {
                        dragging = false
                        edit("finish", null)
                    }
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        val contentRow: @Composable (Color, Color, Color) -> Unit = { iconInk, labelInk, valInk ->
            Row(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(start = 12.dp, end = 13.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(
                    imageVector = if (isNowActive) activeIcon else mutedIcon,
                    contentDescription = label,
                    tint = iconInk,
                    modifier = Modifier.size(14.dp),
                )
                Text(
                    text = label,
                    color = labelInk,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.1).sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = valueText,
                    color = valInk,
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    style = TextStyle(fontFeatureSettings = "tnum"),
                    maxLines = 1,
                )
            }
        }

        // Layer 1: Base text/icon on dark unfilled track (coral accent when muted)
        val baseIconColor = if (isNowActive) Color(0xE6FFFFFF) else CcMutedCoral
        val baseValColor = if (isNowActive) Color(0xE6FFFFFF) else CcMutedCoral
        contentRow(baseIconColor, Color(0xE6FFFFFF), baseValColor)

        // Layer 2: Pure-white fill + dark ink clipped by a smooth rounded-pill Path
        if (effectiveFraction > 0.001f && fillAlpha > 0.001f) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .graphicsLayer { alpha = fillAlpha }
                    .drawWithContent {
                        val fillW = (size.width * effectiveFraction).coerceIn(0f, size.width)
                        if (fillW > 0.5f) {
                            val r = (size.height / 2f).coerceAtMost(fillW / 2f)
                            val pillPath = Path().apply {
                                addRoundRect(
                                    RoundRect(
                                        left = 0f,
                                        top = 0f,
                                        right = fillW,
                                        bottom = size.height,
                                        cornerRadius = CornerRadius(r, r),
                                    ),
                                )
                            }
                            clipPath(pillPath) {
                                this@drawWithContent.drawContent()
                            }
                        }
                    }
                    .background(Color.White),
            ) {
                contentRow(CcInkDark, CcInkDark, CcInkDark)
            }
        }
    }
}

@Composable
private fun ControlCenterUnifiedNavCard(
    state: RcUiState,
    isNarrow: Boolean,
    stretchRows: Boolean = false,
    qualitySummary: String,
    morphOrderCount: Int,
    onNavigate: (ControlCenterPage) -> Unit,
    modifier: Modifier = Modifier,
) {
    val zh = LocalUiChinese.current
    val cardShape = RoundedCornerShape(if (isNarrow) 22.dp else 24.dp)

    Column(
        modifier = modifier
            .clip(cardShape)
            .background(CcGlassCardBrush)
            .border(0.9.dp, CcGlassRimBrush, cardShape),
    ) {
        val rowMod = if (stretchRows) {
            Modifier.fillMaxWidth().weight(1f).heightIn(min = CcLayout.navRowMinHeight)
        } else {
            Modifier.fillMaxWidth().heightIn(min = CcLayout.navRowMinHeight)
        }
        MobileUiTokens.controlCenterMenuOrder.forEachIndexed { i, item ->
            val (icon, title, summary) = when (item) {
                MobileControlCenterMenuItem.Quality -> Triple(Icons.Rounded.Tune, MobileUiStrings.sessionFsNavQualityTitle(zh), qualitySummary)
                MobileControlCenterMenuItem.Security -> Triple(Icons.Rounded.Shield, MobileUiStrings.securityFsNavSecurityTitle(zh),
                    if (state.privacyScreen) MobileUiStrings.securityFsPrivacyOnShort(zh) else MobileUiStrings.securityFsSystemControlShort(zh))
                MobileControlCenterMenuItem.KeyboardShortcuts -> Triple(Icons.Rounded.Keyboard, MobileUiStrings.sessionKeyboardShortcutsTitle(zh),
                    if (zh) "$morphOrderCount 键" else "$morphOrderCount keys")
                MobileControlCenterMenuItem.TouchFeedback -> Triple(Icons.Rounded.TouchApp, MobileUiStrings.feedbackSecTouchFeedback(zh),
                    if (state.feedbackPrefs == FeedbackPrefs()) MobileUiStrings.commonDefault(zh) else if (zh) "已自定义" else "Custom")
                MobileControlCenterMenuItem.Guide -> Triple(Icons.AutoMirrored.Rounded.HelpOutline, MobileUiStrings.sessionGuideTitle(zh),
                    if (state.touchMode == TouchMode.Direct) MobileUiStrings.sessionDirectModeShort(zh) else MobileUiStrings.sessionFsTrackpad(zh))
                MobileControlCenterMenuItem.Input -> error("Input is not an Android control-center row")
            }
            if (i != 0) NavHairline(isNarrow)
            UnifiedNavRow(icon, title, summary, isNarrow, { onNavigate(ControlCenterPage.valueOf(item.name)) }, rowMod)
        }
    }
}

@Composable
private fun NavHairline(isNarrow: Boolean = false) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .padding(
                start = if (isNarrow) CcLayout.navHairlineStartNarrow else CcLayout.navHairlineStart,
                end = if (isNarrow) CcLayout.navHairlineEndNarrow else CcLayout.navHairlineEnd,
            )
            .height(0.5.dp)
            .background(CcHairline),
    )
}

@Composable
private fun UnifiedNavRow(
    icon: ImageVector,
    title: String,
    summary: String,
    isNarrow: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .liquidPress(pressedScale = 0.985f, onClick = onClick)
            .padding(horizontal = if (isNarrow) CcLayout.navRowPadHNarrow else CcLayout.navRowPadH),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(if (isNarrow) CcLayout.navItemGapNarrow else CcLayout.navItemGap),
    ) {
        Box(
            modifier = Modifier
                .size(if (isNarrow) CcLayout.navIconBgSizeNarrow else CcLayout.navIconBgSize)
                .clip(CircleShape)
                .background(Color(0x19FFFFFF)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = Color(0xF0FFFFFF),
                modifier = Modifier.size(CcLayout.navIconSize),
            )
        }
        Text(
            text = title,
            color = CcText1,
            fontSize = if (isNarrow) 12.sp else 12.5.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Text(
            text = summary,
            color = CcText2,
            fontSize = if (isNarrow) 10.5.sp else 11.sp,
            style = TextStyle(fontFeatureSettings = "tnum"),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.widthIn(max = if (isNarrow) 108.dp else 136.dp),
        )
        Icon(
            imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
            contentDescription = null,
            tint = Color(0x8AFFFFFF),
            modifier = Modifier.size(12.dp),
        )
    }
}

@Composable
private fun ControlCenterFileTransferCard(
    fileTransfers: List<FileTransferSnapshot>,
    isDual: Boolean,
    isTablet: Boolean,
    isNarrow: Boolean,
    onSendFiles: () -> Unit,
    onOpenRemoteFileDir: () -> Unit,
    onOpenFiles: () -> Unit,
) {
    val zh = LocalUiChinese.current
    val cardH = when {
        isTablet -> 58.dp
        isDual -> 56.dp
        isNarrow -> 52.dp
        else -> 54.dp
    }
    val cardShape = RoundedCornerShape(if (isNarrow) 20.dp else 22.dp)
    val active = fileTransfers.filter { it.isActive }
    val subtitle = when {
        active.isNotEmpty() -> {
            val first = active.first()
            val pct = (first.progressFraction * 100f).roundToInt().coerceIn(0, 100)
            if (!zh) "${active.size} active · $pct%" else "${active.size} 项传输中 · $pct%"
        }
        fileTransfers.isNotEmpty() -> {
            if (!zh) "${fileTransfers.size} transfer records" else "共 ${fileTransfers.size} 条传输记录"
        }
        else -> {
            if (!zh) "Send files & view progress" else "传输文件与查看进度"
        }
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(cardH)
            .clip(cardShape)
            .background(CcGlassCardBrush)
            .border(0.9.dp, CcGlassRimBrush, cardShape)
            .liquidPress(pressedScale = 0.985f, onClick = onOpenFiles)
            .padding(start = 14.dp, end = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .size(28.dp)
                .clip(CircleShape)
                .background(Color(0x19FFFFFF)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.Rounded.SwapVert,
                contentDescription = null,
                tint = Color(0xF0FFFFFF),
                modifier = Modifier.size(15.dp),
            )
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(1.5.dp),
        ) {
            Text(
                text = MobileUiStrings.sessionCcFiles(zh),
                color = CcText1,
                fontSize = 12.5.sp,
                lineHeight = 15.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = subtitle,
                color = CcText3,
                fontSize = 10.sp,
                lineHeight = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(30.dp)
                    .clip(CircleShape)
                    .background(Color(0x1FFFFFFF))
                    .border(0.75.dp, CcGlassRimBrush, CircleShape)
                    .liquidPress(pressedScale = 0.94f, onClick = onOpenRemoteFileDir),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.FolderOpen,
                    contentDescription = MobileUiStrings.filesFileOpenDir(zh),
                    tint = CcText1,
                    modifier = Modifier.size(14.dp),
                )
            }
            Row(
                modifier = Modifier
                    .height(30.dp)
                    .clip(CircleShape)
                    .background(Color.White)
                    .liquidPress(pressedScale = 0.95f, onClick = onSendFiles)
                    .padding(horizontal = if (isNarrow) 10.dp else 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Icon(
                    imageVector = Icons.Rounded.Upload,
                    contentDescription = null,
                    tint = CcInkDark,
                    modifier = Modifier.size(13.dp),
                )
                Text(
                    text = MobileUiStrings.filesSendFilesShort(zh),
                    color = CcInkDark,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    softWrap = false,
                )
            }
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = Color(0x8AFFFFFF),
                modifier = Modifier.size(12.dp),
            )
        }
    }
}

// ─────────────────────────── Shared L2 Glass Primitives ───────────────────────────

@Composable
internal fun CcGlassCard(
    modifier: Modifier = Modifier,
    cornerRadius: Dp = 20.dp,
    contentPadding: PaddingValues = PaddingValues(horizontal = 13.dp, vertical = 11.dp),
    verticalArrangement: Arrangement.Vertical = Arrangement.spacedBy(9.dp),
    content: @Composable ColumnScope.() -> Unit,
) {
    val shape = RoundedCornerShape(cornerRadius)
    Column(
        modifier = modifier
            .clip(shape)
            .background(CcGlassCardBrush)
            .border(0.9.dp, CcGlassRimBrush, shape)
            .padding(contentPadding),
        verticalArrangement = verticalArrangement,
        content = content,
    )
}

@Composable
internal fun CcSubGrid2(
    wide: Boolean,
    leftWeight: Float,
    rightWeight: Float,
    modifier: Modifier = Modifier,
    left: @Composable () -> Unit,
    right: @Composable () -> Unit,
) {
    if (wide) {
        Row(
            modifier = modifier.fillMaxSize(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.Top,
        ) {
            Box(modifier = Modifier.weight(leftWeight).fillMaxHeight()) { left() }
            Box(modifier = Modifier.weight(rightWeight).fillMaxHeight()) { right() }
        }
    } else {
        Column(
            modifier = modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            left()
            right()
        }
    }
}

@Composable
private fun CcCardHeader(
    title: String,
    meta: String? = null,
    trailing: (@Composable () -> Unit)? = null,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = title,
            color = CcText2,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (trailing != null) {
            trailing()
        } else if (meta != null) {
            Text(
                text = meta,
                color = CcText3,
                fontSize = 10.5.sp,
                style = TextStyle(fontFeatureSettings = "tnum"),
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun CcHeaderActionPill(
    label: String,
    icon: ImageVector? = null,
    white: Boolean = true,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .height(26.dp)
            .clip(CircleShape)
            .background(if (white) Color.White else Color(0x1FFFFFFF))
            .then(
                if (white) Modifier else Modifier.border(0.75.dp, CcGlassRimBrush, CircleShape),
            )
            .alpha(if (enabled) 1f else 0.42f)
            .then(
                if (enabled) Modifier.liquidPress(pressedScale = 0.95f, onClick = onClick) else Modifier,
            )
            .padding(horizontal = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (icon != null) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = if (white) CcInkDark else CcText1,
                modifier = Modifier.size(13.dp),
            )
        }
        Text(
            text = label,
            color = if (white) CcInkDark else CcText1,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
        )
    }
}

// ─────────────────────────── Internal Level-2 Subpages ───────────────────────────

@Composable
private fun ControlCenterFilesPage(
    activePeerId: String?,
    peerName: String,
    transfers: List<FileTransferSnapshot>,
    isDual: Boolean,
    onSendFiles: () -> Unit,
    onOpenRemoteFileDir: () -> Unit,
    onCancel: (String) -> Unit,
    onRetry: (String) -> Unit,
    onDismiss: (String) -> Unit,
    onShowToast: (String) -> Unit,
    onBack: () -> Unit,
    onClose: () -> Unit,
) {
    val zh = LocalUiChinese.current
    val ctx = LocalContext.current

    Column(
        modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        P2SubHeader(
            title = MobileUiStrings.sessionCcFiles(zh),
            onBack = onBack,
            onClose = onClose,
            headerAction = {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    CcHeaderActionPill(
                        label = MobileUiStrings.filesFileOpenDir(zh),
                        icon = Icons.Rounded.FolderOpen,
                        white = false,
                        onClick = onOpenRemoteFileDir,
                    )
                    CcHeaderActionPill(
                        label = if (!zh) "Send Files" else "发送文件",
                        icon = Icons.Rounded.Upload,
                        white = true,
                        onClick = onSendFiles,
                    )
                }
            },
        )

        CcGlassCard(
            modifier = if (isDual) Modifier.fillMaxWidth().weight(1f) else Modifier.fillMaxWidth(),
        ) {
            CcCardHeader(
                title = if (!zh) "Transfers" else "传输任务",
                meta = if (!zh) "Saved to Download/RemoteControl/" else "接收目录：Download/RemoteControl/",
            )

            if (transfers.isEmpty()) {
                Box(
                    modifier = if (isDual) {
                        Modifier.fillMaxWidth().weight(1f)
                    } else {
                        Modifier.fillMaxWidth().padding(vertical = 24.dp)
                    },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = MobileUiStrings.filesFileEmpty(zh),
                        color = CcText3,
                        fontSize = 12.sp,
                        textAlign = TextAlign.Center,
                    )
                }
            } else {
                Column(
                    modifier = (if (isDual) Modifier.fillMaxWidth().weight(1f) else Modifier.fillMaxWidth().heightIn(max = 360.dp))
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(7.dp),
                ) {
                    transfers.forEach { job ->
                        key(job.jobId) {
                            ControlCenterFileTransferRow(
                                job = job,
                                peerName = if (job.peerId == activePeerId) peerName else job.peerId.take(8),
                                onCancel = { onCancel(job.jobId) },
                                onRetry = { onRetry(job.jobId) },
                                onOpenDir = when {
                                    job.isReceive && job.phase == "Completed" -> ({ openTransferDirectory(ctx, zh, onShowToast) })
                                    job.canOpenRemoteDirectory(activePeerId) -> onOpenRemoteFileDir
                                    else -> null
                                },
                                onDismiss = if (job.isTerminal) {
                                    { onDismiss(job.jobId) }
                                } else {
                                    null
                                },
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ControlCenterFileTransferRow(
    job: FileTransferSnapshot,
    peerName: String,
    onCancel: () -> Unit,
    onRetry: () -> Unit,
    onOpenDir: (() -> Unit)? = null,
    onDismiss: (() -> Unit)?,
) {
    val zh = LocalUiChinese.current
    val pct = (job.progressFraction * 100f).roundToInt().coerceIn(0, 100)
    val badgeText = when (job.phase) {
        "Preparing" -> MobileUiStrings.filesFilePreparing(zh)
        "Transferring" -> "$pct%"
        "Reconnecting" -> MobileUiStrings.filesFileReconnecting(zh)
        "Received" -> if (zh) "已接收" else "Received"
        "Completed" -> MobileUiStrings.filesFileComplete(zh)
        "Cancelled" -> MobileUiStrings.filesFileCancelled(zh)
        "Failed" -> MobileUiStrings.filesFileFailed(zh)
        else -> job.phase
    }
    val badgeBg = when (job.phase) {
        "Completed" -> CcBadgeGreenBg
        "Failed" -> CcDangerBg
        "Reconnecting" -> Color(0x2EFFD166)
        else -> Color(0x24FFFFFF)
    }
    val badgeFg = when (job.phase) {
        "Completed" -> CcBadgeGreenFg
        "Failed" -> CcDanger
        "Reconnecting" -> CcWarn
        else -> Color(0xE6FFFFFF)
    }
    val detailText = when {
        job.phase == "Failed" && !job.errorMessage.isNullOrBlank() -> job.errorMessage
        job.progressLine.isNotBlank() -> job.progressLine
        else -> badgeText
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(15.dp))
            .background(Color(0x11FFFFFF))
            .padding(horizontal = 11.dp, vertical = 9.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(9.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(26.dp)
                    .clip(CircleShape)
                    .background(Color(0x1FFFFFFF)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = if (job.isReceive) Icons.Rounded.Download else Icons.Rounded.Upload,
                    contentDescription = null,
                    tint = CcText1,
                    modifier = Modifier.size(13.dp),
                )
            }
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(1.5.dp),
            ) {
                Text(
                    text = job.title.ifBlank { MobileUiStrings.sessionCcFiles(zh) },
                    color = CcText1,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = if (peerName.isNotBlank() && job.phase == "Completed") {
                        "$detailText · $peerName"
                    } else {
                        detailText
                    },
                    color = if (job.phase == "Failed") CcDanger else CcText3,
                    fontSize = 10.sp,
                    style = TextStyle(fontFeatureSettings = "tnum"),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            Box(
                modifier = Modifier
                    .clip(CircleShape)
                    .background(badgeBg)
                    .padding(horizontal = 7.dp, vertical = 2.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = badgeText,
                    color = badgeFg,
                    fontSize = 9.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    style = TextStyle(fontFeatureSettings = "tnum"),
                    maxLines = 1,
                )
            }

            if (job.canCancel) {
                Box(
                    modifier = Modifier
                        .height(24.dp)
                        .clip(CircleShape)
                        .background(CcDangerBg)
                        .liquidPress(pressedScale = 0.94f, onClick = onCancel)
                        .padding(horizontal = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = MobileUiStrings.commonCancel(zh),
                        color = CcDanger,
                        fontSize = 10.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                    )
                }
            }
            if (job.canRetry) {
                Box(
                    modifier = Modifier
                        .height(24.dp)
                        .clip(CircleShape)
                        .background(Color(0x1DFFFFFF))
                        .border(0.75.dp, CcGlassRimBrush, CircleShape)
                        .liquidPress(pressedScale = 0.94f, onClick = onRetry)
                        .padding(horizontal = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = MobileUiStrings.commonRetry(zh),
                        color = CcText1,
                        fontSize = 10.5.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                    )
                }
            }
            if (onOpenDir != null) {
                Box(
                    modifier = Modifier
                        .height(24.dp)
                        .clip(CircleShape)
                        .background(Color(0x1DFFFFFF))
                        .border(0.75.dp, CcGlassRimBrush, CircleShape)
                        .liquidPress(pressedScale = 0.94f, onClick = onOpenDir)
                        .padding(horizontal = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = MobileUiStrings.filesFileOpenDir(zh),
                        color = CcText1,
                        fontSize = 10.5.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                    )
                }
            }
            if (onDismiss != null) {
                CcCircleIconButton(
                    icon = Icons.Rounded.Close,
                    contentDescription = MobileUiStrings.commonClose(zh),
                    size = 24.dp,
                    iconSize = 12.dp,
                    onClick = onDismiss,
                )
            }
        }

        // Hide progress bar when completed / failed / canceled
        if (job.isActive) {
            val barColor = if (job.phase == "Reconnecting") CcWarn else Color.White
            if (job.bytesTotal <= 0L) {
                LinearProgressIndicator(
                    color = barColor,
                    trackColor = CcTrackDark,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(4.dp)
                        .clip(CircleShape),
                )
            } else {
                LinearProgressIndicator(
                    progress = { job.progressFraction },
                    color = barColor,
                    trackColor = CcTrackDark,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(4.dp)
                        .clip(CircleShape),
                )
            }
        }
    }
}

@Composable
private fun ControlCenterTouchFeedbackPage(
    prefs: FeedbackPrefs,
    scrollSpeedPct: Int,
    trackpadSensitivityPct: Int,
    capsuleSize: CapsuleSize,
    capsuleAvoidCutout: Boolean,
    glassTranslucency: Int,
    glassBlur: Int,
    isDual: Boolean,
    onUpdate: ((FeedbackPrefs) -> FeedbackPrefs) -> Unit,
    onSetScrollSpeedPct: (Int) -> Unit,
    onSetTrackpadSensitivityPct: (Int) -> Unit,
    onCapsuleSizeChange: (CapsuleSize) -> Unit,
    onCapsuleAvoidCutoutChange: (Boolean) -> Unit,
    onSetGlassTranslucency: (Int, Boolean) -> Unit,
    onSetGlassBlur: (Int, Boolean) -> Unit,
    onReset: () -> Unit,
    onBack: () -> Unit,
    onClose: () -> Unit,
) {
    val zh = LocalUiChinese.current
    val clampedTranslucency = glassTranslucency.coerceIn(0, 100)
    var latestDraggedTranslucency by remember(clampedTranslucency) { mutableStateOf(clampedTranslucency) }
    val clampedBlur = glassBlur.coerceIn(0, 100)
    var latestDraggedBlur by remember(clampedBlur) { mutableStateOf(clampedBlur) }
    val isModified = prefs != FeedbackPrefs() ||
        scrollSpeedPct != 100 ||
        trackpadSensitivityPct != 100 ||
        capsuleSize != CapsuleSize.Medium ||
        capsuleAvoidCutout ||
        clampedTranslucency != DEFAULT_GLASS_TRANSLUCENCY ||
        clampedBlur != DEFAULT_GLASS_BLUR
    val resetAll = {
        onReset()
        if (scrollSpeedPct != 100) onSetScrollSpeedPct(100)
        if (trackpadSensitivityPct != 100) onSetTrackpadSensitivityPct(100)
        onCapsuleSizeChange(CapsuleSize.Medium)
        if (capsuleAvoidCutout) onCapsuleAvoidCutoutChange(false)
        onSetGlassTranslucency(DEFAULT_GLASS_TRANSLUCENCY, true)
        onSetGlassBlur(DEFAULT_GLASS_BLUR, true)
    }
    val appearanceCard: @Composable () -> Unit = {
        L2GlassCard(modifier = Modifier.fillMaxWidth(), contentSpacing = 4.dp) {
            Text(
                text = MobileUiStrings.feedbackFbAppearanceCardTitle(zh),
                color = L2Text2,
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                style = L2TightTextStyle,
                modifier = Modifier.padding(bottom = 2.dp),
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 40.dp)
                    .padding(vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = MobileUiStrings.feedbackFbCapsuleSizeShort(zh),
                    color = CcText1,
                    fontSize = 12.sp,
                    lineHeight = 15.sp,
                    fontWeight = FontWeight.Medium,
                    style = L2TightTextStyle,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                P2SegmentedBar(
                    options = listOf(
                        0 to MobileUiStrings.feedbackFbCapsuleSizeSmall(zh),
                        1 to MobileUiStrings.feedbackFbCapsuleSizeMedium(zh),
                        2 to MobileUiStrings.feedbackFbCapsuleSizeLarge(zh),
                    ),
                    selectedValue = capsuleSize.ordinal,
                    onSelect = { idx ->
                        CapsuleSize.entries.getOrNull(idx)?.let(onCapsuleSizeChange)
                    },
                    compactText = true,
                    modifier = Modifier
                        .width(114.dp)
                        .height(28.dp),
                )
            }
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(0.5.dp)
                    .background(Color(0x17FFFFFF)),
            )
            P2ToggleRow(
                title = if (zh) "避让横屏挖孔" else "Avoid Side Cutout",
                subtitle = if (zh) "横屏贴边时停在摄像头挖孔带内侧" else "Keep docked capsule clear of side cutout",
                checked = capsuleAvoidCutout,
                onCheckedChange = onCapsuleAvoidCutoutChange,
            )
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(0.5.dp)
                    .background(Color(0x17FFFFFF)),
            )
            L2SlimSlider(
                label = MobileUiStrings.settingsGlassTranslucencyTitle(zh),
                valueText = "$latestDraggedTranslucency%",
                fraction = latestDraggedTranslucency / 100f,
                onFractionChange = { frac ->
                    val next = (frac * 100f).roundToInt().coerceIn(0, 100)
                    latestDraggedTranslucency = next
                    onSetGlassTranslucency(next, false)
                },
                onValueChangeFinished = {
                    onSetGlassTranslucency(latestDraggedTranslucency, true)
                },
                modifier = Modifier.padding(top = 6.dp, bottom = 2.dp),
            )
            L2SlimSlider(
                label = MobileUiStrings.settingsGlassBlurTitle(zh),
                valueText = "$latestDraggedBlur%",
                fraction = latestDraggedBlur / 100f,
                onFractionChange = { frac ->
                    val next = (frac * 100f).roundToInt().coerceIn(0, 100)
                    latestDraggedBlur = next
                    onSetGlassBlur(next, false)
                },
                onValueChangeFinished = {
                    onSetGlassBlur(latestDraggedBlur, true)
                },
                modifier = Modifier.padding(top = 6.dp, bottom = 2.dp),
            )
        }
    }
    val resetChip: @Composable () -> Unit = {
        Box(
            modifier = Modifier
                .height(22.dp)
                .clip(CircleShape)
                .background(Color(0x14FFFFFF))
                .border(0.6.dp, Color(0x28FFFFFF), CircleShape)
                .clickable(onClick = resetAll)
                .padding(horizontal = 9.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = MobileUiStrings.feedbackFbResetDefault(zh),
                color = CcText2,
                fontSize = 10.5.sp,
                lineHeight = 13.sp,
                fontWeight = FontWeight.Medium,
                style = L2TightTextStyle,
                maxLines = 1,
            )
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(if (isDual) 10.dp else 8.dp),
    ) {
        P2SubHeader(
            title = MobileUiStrings.feedbackSecTouchFeedback(zh),
            onBack = onBack,
            onClose = onClose,
            titleAccessory = if (isModified) {
                { resetChip() }
            } else {
                null
            },
        )
        FeedbackMatrix(
            prefs = prefs,
            scrollSpeedPct = scrollSpeedPct,
            trackpadSensitivityPct = trackpadSensitivityPct,
            onSetScrollSpeedPct = onSetScrollSpeedPct,
            onSetTrackpadSensitivityPct = onSetTrackpadSensitivityPct,
            onUpdate = onUpdate,
            onReset = resetAll,
            darkOverlay = true,
            rightSecondaryCard = appearanceCard,
        )
    }
}

@Composable
private fun ControlCenterDisplayPage(
    state: RcUiState,
    isDual: Boolean,
    canCreate: Boolean,
    onBack: () -> Unit,
    onClose: () -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onSetVirtualMain: (Boolean) -> Unit,
    onSetMonitorDpi: (String, Int) -> Unit,
    onToggleRememberMonitorDpi: () -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
) {
    val zh = LocalUiChinese.current
    val monitors = state.monitors
    val currentIndex = state.currentMonitorIndex
    val vCount = monitors.count { it.isVirtual }
    val showCreatePill = !state.hostMac || state.vdriverStatus == VDRIVER_INSTALLED

    Column(
        modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        P2SubHeader(
            title = if (state.hostMac && state.vdriverStatus != VDRIVER_INSTALLED) {
                MobileUiStrings.displayFsNavDisplayTitleMac(zh)
            } else {
                MobileUiStrings.displayFsNavDisplayTitle(zh)
            },
            onBack = onBack,
            onClose = onClose,
        )

        CcSubGrid2(
            wide = isDual,
            leftWeight = 56f,
            rightWeight = 44f,
            modifier = if (isDual) Modifier.weight(1f) else Modifier,
            left = {
                Column(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (showCreatePill) {
                        val btnShape = RoundedCornerShape(16.dp)
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(40.dp)
                                .clip(btnShape)
                                .background(CcGlassCardBrush)
                                .border(0.9.dp, CcGlassRimBrush, btnShape)
                                .alpha(if (canCreate) 1f else 0.45f)
                                .then(
                                    if (canCreate) {
                                        Modifier.liquidPress(pressedScale = 0.985f, onClick = onOpenCreateVirtualDisplay)
                                    } else {
                                        Modifier
                                    },
                                )
                                .padding(horizontal = 11.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(22.dp)
                                    .clip(CircleShape)
                                    .background(Color(0x1EFFFFFF)),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.Add,
                                    contentDescription = null,
                                    tint = CcText1,
                                    modifier = Modifier.size(13.dp),
                                )
                            }
                            Text(
                                text = MobileUiStrings.displayCreateVirtualDisplay(zh),
                                color = CcText1,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                            Text(
                                text = "$vCount/$MAX_VIRTUAL_DISPLAYS",
                                color = CcText3,
                                fontSize = 10.5.sp,
                                fontWeight = FontWeight.Medium,
                                style = TextStyle(fontFeatureSettings = "tnum"),
                                maxLines = 1,
                            )
                            Box(
                                modifier = Modifier
                                    .size(22.dp)
                                    .clip(CircleShape)
                                    .background(Color.White),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.Add,
                                    contentDescription = MobileUiStrings.displayCreateVirtualDisplay(zh),
                                    tint = CcInkDark,
                                    modifier = Modifier.size(13.dp),
                                )
                            }
                        }
                    }

                    CcGlassCard(
                        modifier = if (isDual) Modifier.fillMaxWidth().weight(1f, fill = false) else Modifier.fillMaxWidth(),
                        contentPadding = PaddingValues(horizontal = 11.dp, vertical = 9.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        CcCardHeader(
                            title = MobileUiStrings.displayFsAllDisplays(zh),
                            meta = if (!zh) "${monitors.size} total" else "共 ${monitors.size} 块",
                        )

                        if (monitors.isEmpty()) {
                            Text(
                                text = MobileUiStrings.displayVdNoDisplayTitle(zh),
                                color = CcText3,
                                fontSize = 11.5.sp,
                                modifier = Modifier.padding(vertical = 8.dp),
                            )
                        } else {
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .verticalScroll(rememberScrollState()),
                                verticalArrangement = Arrangement.spacedBy(5.dp),
                            ) {
                                monitors.forEachIndexed { i, m ->
                                    val isCurrent = i == currentIndex
                                    val title = monitorTitle(zh, monitors, i)
                                    val spec = "${m.width}×${m.height} · ${m.hz}Hz${m.scaleLabel}"
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(12.dp))
                                            .background(if (isCurrent) Color(0x21FFFFFF) else Color(0x0FFFFFFF))
                                            .then(
                                                if (isCurrent) {
                                                    Modifier.border(0.5.dp, Color(0x47FFFFFF), RoundedCornerShape(12.dp))
                                                } else {
                                                    Modifier
                                                },
                                            )
                                            .clickable(
                                                interactionSource = remember { MutableInteractionSource() },
                                                indication = null,
                                            ) { onSelectMonitor(i) }
                                            .padding(horizontal = 9.dp, vertical = 6.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        Row(
                                            modifier = Modifier.weight(1f),
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                                        ) {
                                            Text(
                                                text = title,
                                                color = CcText1,
                                                fontSize = 11.5.sp,
                                                fontWeight = FontWeight.SemiBold,
                                                maxLines = 1,
                                                softWrap = false,
                                            )
                                            if (m.isVirtual) {
                                                Box(
                                                    modifier = Modifier
                                                        .clip(CircleShape)
                                                        .background(Color(0x24FFFFFF))
                                                        .padding(horizontal = 5.dp, vertical = 1.dp),
                                                ) {
                                                    Text(
                                                        text = MobileUiStrings.displayMonVirtual(zh),
                                                        color = Color(0xE6FFFFFF),
                                                        fontSize = 9.sp,
                                                        fontWeight = FontWeight.SemiBold,
                                                        maxLines = 1,
                                                        softWrap = false,
                                                    )
                                                }
                                            }
                                            Text(
                                                text = spec,
                                                color = CcText3,
                                                fontSize = 10.sp,
                                                style = TextStyle(fontFeatureSettings = "tnum"),
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                                modifier = Modifier.weight(1f, fill = false),
                                            )
                                        }

                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                                        ) {
                                            if (!isCurrent) {
                                                P2PillButton(
                                                    label = MobileUiStrings.displayFsSwitch(zh),
                                                    primary = false,
                                                    onClick = { onSelectMonitor(i) },
                                                )
                                            } else {
                                                Box(
                                                    modifier = Modifier
                                                        .clip(CircleShape)
                                                        .background(CcBadgeGreenBg)
                                                        .padding(horizontal = 7.dp, vertical = 2.5.dp),
                                                ) {
                                                    Text(
                                                        text = "● ${MobileUiStrings.displayFsCurrentBadge(zh)}",
                                                        color = CcBadgeGreenFg,
                                                        fontSize = 9.5.sp,
                                                        fontWeight = FontWeight.SemiBold,
                                                        maxLines = 1,
                                                        softWrap = false,
                                                    )
                                                }
                                            }
                                            if (m.isVirtual && m.kind != VDISP_KIND_PERSISTENT && m.id.isNotEmpty()) {
                                                P2PillButton(
                                                    label = MobileUiStrings.displayFsRemove(zh),
                                                    danger = true,
                                                    onClick = { onCloseVirtualDisplay(m.id) },
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
            right = {
                CcGlassCard(
                    modifier = Modifier.fillMaxWidth(),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (monitors.any { it.canPhysicalOff }) {
                        val physicalOff = monitors.any { it.physicalOff }
                        CcCardHeader(title = MobileUiStrings.displayVdRole(zh))
                        P2SegmentedBar(
                            options = listOf(
                                0 to MobileUiStrings.displayVdRoleSecond(zh),
                                1 to MobileUiStrings.displayVdRoleMain(zh),
                            ),
                            selectedValue = if (physicalOff) 1 else 0,
                            onSelect = { v -> onSetVirtualMain(v == 1) },
                        )
                        Text(
                            text = if (physicalOff) {
                                MobileUiStrings.displayVdRoleMainHint(zh)
                            } else {
                                MobileUiStrings.displayVdRoleSecondHint(zh)
                            },
                            color = CcText3,
                            fontSize = 11.sp,
                            lineHeight = 15.sp,
                        )
                    }
                    if (state.dpiMonitor != null) {
                        MonitorDpiRow(
                            state = state,
                            onSet = onSetMonitorDpi,
                            onToggleRememberMonitorDpi = onToggleRememberMonitorDpi,
                        )
                    } else {
                        CcCardHeader(
                            title = if (!zh) "Display Scaling" else "当前屏缩放",
                        )
                        Text(
                            text = if (!zh) {
                                "DPI scaling controls appear when the host reports supported scale steps."
                            } else {
                                "主机上报缩放档位后可在此实时调节显示器 DPI。"
                            },
                            color = CcText3,
                            fontSize = 11.sp,
                            lineHeight = 15.sp,
                        )
                    }
                }
            },
        )
    }
}

internal fun controlCenterStreamSizeText(state: RcUiState, zh: Boolean): String {
    val stream = state.streamMeta
    val size = if (stream.hasStreamSize) {
        "${stream.width}×${stream.height}"
    } else {
        state.monitors.getOrNull(state.currentMonitorIndex)?.let { "${it.width}×${it.height}" } ?: "—"
    }
    if (!stream.softwareEncoder) return size
    return if (zh) "$size · 软编" else "$size · Software"
}

internal fun controlCenterBitrateText(kbps: Int): String = when {
    kbps <= 0 -> "—"
    kbps < 1000 -> "$kbps kbps"
    else -> String.format(java.util.Locale.US, "%.1f Mbps", kbps / 1000f)
}

@Composable
private fun ControlCenterQualityPage(
    state: RcUiState,
    liveStats: State<LiveStats>,
    isDual: Boolean,
    onBack: () -> Unit,
    onClose: () -> Unit,
    onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
) {
    val zh = LocalUiChinese.current
    val q = state.quality
    val pathKind by remember(liveStats) { derivedStateOf { liveStats.value.pathKind } }
    val showRouteOption = state.relays.ownRelayCount > 0 || state.activeDevice?.hasSelfHostedRelay == true
    val pathLabel = when (pathKind) {
        "direct" -> MobileUiStrings.devicesStatusDirect(zh)
        "relay" -> MobileUiStrings.devicesStatusRelay(zh)
        "public" -> if (!zh) "Trying direct" else "等待直连"
        else -> if (q.relayOnly) MobileUiStrings.devicesStatusRelay(zh) else MobileUiStrings.devicesStatusDirect(zh)
    }

    val resOptions = remember(zh) {
        listOf(
            0 to MobileUiStrings.sessionFsAuto(zh),
            1 to MobileUiStrings.sessionFsNative(zh),
            1440 to "1440p",
            1080 to "1080p",
            720 to "720p",
        )
    }
    val fpsOptions = remember(zh) {
        listOf(
            0 to MobileUiStrings.sessionFsAuto(zh),
            15 to "15",
            30 to "30",
            60 to "60",
            90 to "90",
            120 to "120",
            144 to "144",
        )
    }
    val brOptions = remember(zh) {
        QualityPrefs.bitrateCapsMbps.map { mbps -> mbps to if (mbps == 0) MobileUiStrings.sessionFsAuto(zh) else "${mbps}M" }
    }
    val chromaOptions = remember(zh) {
        listOf(
            0 to MobileUiStrings.sessionFsChromaSave(zh),
            1 to MobileUiStrings.sessionFsChromaSharp(zh),
        )
    }

    Column(
        modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        P2SubHeader(title = MobileUiStrings.sessionFsNavQualityTitle(zh), onBack = onBack, onClose = onClose)

        CcSubGrid2(
            wide = isDual,
            leftWeight = 56f,
            rightWeight = 44f,
            modifier = if (isDual) Modifier.weight(1f) else Modifier,
            left = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                    verticalArrangement = if (isDual) Arrangement.SpaceBetween else Arrangement.spacedBy(9.dp),
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        P2SectionLabel(MobileUiStrings.sessionFsResolution(zh))
                        P2SegmentedBar(
                            options = resOptions,
                            selectedValue = q.resPreset,
                            onSelect = { v -> onUpdateQuality { it.copy(resPreset = v) } },
                        )
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        P2SectionLabel("${MobileUiStrings.sessionFsFps(zh)} (fps)")
                        P2SegmentedBar(
                            options = fpsOptions,
                            selectedValue = q.fpsPreset,
                            compactText = true,
                            onSelect = { v -> onUpdateQuality { it.copy(fpsPreset = v) } },
                        )
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        P2SectionLabel(MobileUiStrings.sessionFsBitrateLimit(zh))
                        P2SegmentedBar(
                            options = brOptions,
                            selectedValue = q.mbpsPreset,
                            compactText = true,
                            onSelect = { v -> onUpdateQuality { it.copy(mbpsPreset = v) } },
                        )
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        P2SectionLabel(MobileUiStrings.sessionFsChromaTitle(zh))
                        P2SegmentedBar(
                            options = chromaOptions,
                            selectedValue = if (q.yuv444) 1 else 0,
                            onSelect = { v -> onUpdateQuality { it.copy(yuv444 = v == 1) } },
                        )
                    }
                }
            },
            right = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                ) {
                    CcCardHeader(
                        title = if (!zh) "Connection & HUD" else "连接与状态浮层",
                        trailing = {
                            P2StatusBadge(text = pathLabel, accentGreen = true)
                        },
                    )

                    if (showRouteOption) {
                        P2ToggleRow(
                            title = MobileUiStrings.sessionFsRelayOnlyTitle(zh),
                            subtitle = "${MobileUiStrings.sessionFsRelayOnlySub(zh)} · ${if (!zh) "Now: $pathLabel" else "当前：$pathLabel"}",
                            checked = q.relayOnly,
                            onCheckedChange = { on -> onUpdateQuality { it.copy(relayOnly = on) } },
                        )
                        P2MenuSep(verticalPadding = 0.dp)
                    }

                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        P2SectionLabel(if (zh) "中转模式" else "Relay mode")
                        P2SegmentedBar(
                            options = remember(zh) {
                                listOf(0 to (if (zh) "智能" else "Auto"), 1 to (if (zh) "强制 TCP" else "Force TCP"))
                            },
                            selectedValue = if (q.relayTcp) 1 else 0,
                            onSelect = { v -> onUpdateQuality { it.copy(relayTcp = v == 1) } },
                        )
                    }
                    P2MenuSep(verticalPadding = 0.dp)

                    P2ToggleRow(
                        title = MobileUiStrings.sessionFsShowStatsHudTitle(zh),
                        subtitle = if (!zh) {
                            "Live fps, latency, bitrate & route overlay"
                        } else {
                            "实时显示 fps、延迟、码率与传输路径"
                        },
                        checked = q.showStatsHud,
                        onCheckedChange = { on -> onUpdateQuality { it.copy(showStatsHud = on) } },
                    )

                    if (isDual) {
                        Spacer(modifier = Modifier.weight(1f))
                    }

                    val resText = controlCenterStreamSizeText(state, zh)
                    val stats = liveStats.value
                    val bitrateText = controlCenterBitrateText(stats.kbps)
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(13.dp))
                            .background(Color(0x38000000))
                            .padding(horizontal = 11.dp, vertical = 9.dp),
                    ) {
                        Text(
                            text = if (!zh) {
                                "Stream: $resText · ${stats.fps} fps · $bitrateText\nDecode: Auto hardware fallback"
                            } else {
                                "当前流：$resText · ${stats.fps} fps · $bitrateText\n解码：硬件自动降级（不支持手动切换）"
                            },
                            color = CcText3,
                            fontSize = 10.5.sp,
                            lineHeight = 15.5.sp,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                }
            },
        )
    }
}

@Composable
private fun ControlCenterAudioPage(
    audio: AudioState,
    isDual: Boolean,
    onBack: () -> Unit,
    onClose: () -> Unit,
    onSetLossless: (Boolean) -> Unit,
    onSetChannels: (Int) -> Unit,
) {
    val zh = LocalUiChinese.current
    val codecOptions = remember(zh) {
        listOf(
            0 to MobileUiStrings.audioFsAudioStd(zh),
            1 to MobileUiStrings.audioFsAudioLosslessShort(zh),
        )
    }
    val channelOptions = remember(zh) {
        listOf(
            2 to MobileUiStrings.audioFsStereo(zh),
            1 to MobileUiStrings.audioFsMono(zh),
        )
    }
    val rateText = if (audio.activeRateHz > 0) {
        if (audio.activeRateHz % 1000 == 0) {
            "${audio.activeRateHz / 1000} kHz"
        } else {
            String.format(java.util.Locale.US, "%.1f kHz", audio.activeRateHz / 1000.0)
        }
    } else {
        "48 kHz"
    }

    Column(
        modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        P2SubHeader(title = MobileUiStrings.audioFsAudioSubTitle(zh), onBack = onBack, onClose = onClose)

        CcSubGrid2(
            wide = isDual,
            leftWeight = 50f,
            rightWeight = 50f,
            modifier = if (isDual) Modifier.weight(1f) else Modifier,
            left = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                ) {
                    CcCardHeader(
                        title = MobileUiStrings.audioFsAudioCodec(zh),
                        meta = if (audio.lossless) MobileUiStrings.audioFsAudioLosslessShort(zh) else "Opus",
                    )
                    P2SegmentedBar(
                        options = codecOptions,
                        selectedValue = if (audio.lossless) 1 else 0,
                        onSelect = { onSetLossless(it == 1) },
                    )
                    Text(
                        text = if (audio.lossless) {
                            if (!zh) {
                                "Lossless PCM: zero compression loss for LAN listening and media; higher bandwidth."
                            } else {
                                "无损 24-bit PCM：零压缩损耗，适合局域网监听与影音，带宽占用较高。"
                            }
                        } else {
                            if (!zh) {
                                "Standard Opus 48 kHz: ultra-low latency and bandwidth, stays stable on weak networks."
                            } else {
                                "标准 Opus 48 kHz：极低延迟与低带宽占用，弱网下依然稳定清晰。"
                            }
                        },
                        color = CcText3,
                        fontSize = 11.sp,
                        lineHeight = 16.sp,
                        modifier = Modifier.padding(top = 4.dp),
                    )
                }
            },
            right = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                ) {
                    CcCardHeader(
                        title = MobileUiStrings.audioFsAudioChannel(zh),
                        meta = if (audio.channels == 1) MobileUiStrings.audioFsMono(zh) else MobileUiStrings.audioFsStereo(zh),
                    )
                    P2SegmentedBar(
                        options = channelOptions,
                        selectedValue = audio.channels,
                        onSelect = { onSetChannels(it) },
                    )
                    if (isDual) {
                        Spacer(modifier = Modifier.weight(1f))
                    }
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Column(
                            modifier = Modifier.weight(1f),
                            verticalArrangement = Arrangement.spacedBy(1.5.dp),
                        ) {
                            Text(
                                text = if (!zh) "Sample Rate (Auto)" else "当前采样率（系统自动协商）",
                                color = CcText1,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                text = if (!zh) {
                                    "Matched to native AudioTrack output"
                                } else {
                                    "由本机 AudioTrack 原生输出采样率决定"
                                },
                                color = CcText3,
                                fontSize = 10.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        P2StatusBadge(text = rateText, accentGreen = false)
                    }
                }
            },
        )
    }
}

@Composable
private fun ControlCenterGamepadPage(
    virtualGamepadOpen: Boolean,
    gamepadDriverStatus: Int,
    gamepadDriverError: String,
    layout: VirtualGamepadLayoutConfig,
    isDual: Boolean,
    onBack: () -> Unit,
    onClose: () -> Unit,
    onToggleGamepad: (Boolean) -> Unit,
    onStartEditLayout: () -> Unit,
    onLayoutChange: (VirtualGamepadLayoutConfig) -> Unit,
    onInstallDriver: () -> Unit,
) {
    val zh = LocalUiChinese.current
    val context = LocalContext.current
    var lastPreviewMs by remember { mutableLongStateOf(0L) }
    val compact = LocalConfiguration.current.screenWidthDp < 560
    var sliderLayout by remember(compact, layout) { mutableStateOf(layout) }
    val alphaEdit = rememberSliderEdit(compact) { alpha ->
        sliderLayout = sliderLayout.withAlpha(alpha)
        onLayoutChange(sliderLayout)
    }
    val rumbleEdit = rememberSliderEdit(Unit) { strength ->
        sliderLayout = sliderLayout.withRumbleStrength(strength)
        onLayoutChange(sliderLayout)
    }
    val rumble = rumbleEdit.pending ?: layout.rumbleStrength
    LaunchedEffect(compact, rumble) {
        VirtualGamepadHaptics.setRumbleStrength(rumble)
        if (rumble <= 0f) VirtualGamepadHaptics.stopGameRumble(context)
    }

    Column(
        modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        P2SubHeader(title = MobileUiStrings.gamepadFsNavGamepadTitle(zh), onBack = onBack, onClose = onClose)

        CcSubGrid2(
            wide = isDual,
            leftWeight = 52f,
            rightWeight = 48f,
            modifier = if (isDual) Modifier.weight(1f) else Modifier,
            left = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    CcCardHeader(title = if (!zh) "Gamepad Mode" else "手柄模式")

                    P2ToggleRow(
                        title = MobileUiStrings.gamepadFsShowGamepad(zh),
                        subtitle = MobileUiStrings.gamepadFsShowGamepadSub(zh),
                        checked = virtualGamepadOpen,
                        onCheckedChange = onToggleGamepad,
                    )
                    P2MenuSep(verticalPadding = 0.dp)

                    val lockForced = layout.pureGamepadMode
                    P2ToggleRow(
                        title = if (!zh) "Lock Touch (No Mouse)" else "防误触锁定（屏蔽鼠标）",
                        subtitle = if (lockForced) {
                            if (!zh) "Locked on in Pure Gamepad mode" else "纯手柄模式下强制开启"
                        } else {
                            if (!zh) "Block stray touches outside buttons" else "开启后空白区域不再触发鼠标点击"
                        },
                        checked = layout.effectiveLockTouch,
                        enabled = !lockForced,
                        onCheckedChange = { next ->
                            onLayoutChange(layout.copy(lockTouch = next))
                        },
                    )
                    P2MenuSep(verticalPadding = 0.dp)

                    P2ToggleRow(
                        title = if (!zh) "Pure Gamepad (Black Screen)" else "纯手柄模式（黑屏省电）",
                        subtitle = if (!zh) "OLED black background, controls only" else "隐藏视频画面，仅将手机作为纯无线手柄",
                        checked = layout.pureGamepadMode,
                        onCheckedChange = { next ->
                            onLayoutChange(layout.copy(pureGamepadMode = next))
                            if (next && !virtualGamepadOpen) {
                                onToggleGamepad(true)
                            }
                        },
                    )

                    if (isDual) {
                        Spacer(modifier = Modifier.weight(1f))
                    }

                    P2ActionRow(
                        title = MobileUiStrings.gamepadFsEditGamepadLayout(zh),
                        trailingText = if (!zh) "Position · Size · Feel ›" else "位置 · 大小 · 单键手感 ›",
                        onClick = onStartEditLayout,
                    )
                }
            },
            right = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    CcCardHeader(title = if (!zh) "Opacity · Rumble · Driver" else "透明度 · 震动 · 驱动")

                    val transparency = (1f - (alphaEdit.pending ?: layout.alpha)).coerceIn(0f, 1f)
                    val transparencyPct = (transparency * 100f).roundToInt().coerceIn(0, 100)
                    P2GamepadSliderRow(
                        label = MobileUiStrings.gamepadFsGpOpacity(zh),
                        valueText = "$transparencyPct%",
                        fraction = transparency,
                        onValueChangeFinished = alphaEdit::finish,
                        onFractionChange = { f ->
                            alphaEdit.preview(1f - f.coerceIn(0f, 1f))
                        },
                    )

                    val rumPct = (rumble * 100f).roundToInt().coerceIn(0, 100)
                    P2GamepadSliderRow(
                        label = MobileUiStrings.gamepadFsGpGameRumble(zh),
                        valueText = if (rumPct == 0) (MobileUiStrings.feedbackFbToggleOff(zh)) else "$rumPct%",
                        fraction = rumble.coerceIn(0f, 1f),
                        onValueChangeFinished = rumbleEdit::finish,
                        onFractionChange = { f ->
                            rumbleEdit.preview(f)
                            VirtualGamepadHaptics.setRumbleStrength(f)
                            if (f <= 0f) VirtualGamepadHaptics.stopGameRumble(context)
                            val now = SystemClock.elapsedRealtime()
                            if (f > 0.01f && now - lastPreviewMs >= 160L) {
                                lastPreviewMs = now
                                VirtualGamepadHaptics.playRumblePreview(context, f)
                            }
                        },
                    )

                    if (isDual) {
                        Spacer(modifier = Modifier.weight(1f))
                    }

                    val driverSub = when (gamepadDriverStatus) {
                        GDRIVER_INSTALLED -> MobileUiStrings.gamepadFsGpDriverReadySub(zh)
                        GDRIVER_NOT_INSTALLED -> MobileUiStrings.gamepadFsGpDriverMissingSub(zh)
                        GDRIVER_INSTALLING -> MobileUiStrings.gamepadFsGpDriverInstallingSub(zh)
                        GDRIVER_FAILED -> gamepadDriverError.ifBlank { MobileUiStrings.gamepadFsGpDriverFailedSub(zh) }
                        else -> MobileUiStrings.gamepadFsGpDriverUnknownSub(zh)
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Column(
                            modifier = Modifier.weight(1f),
                            verticalArrangement = Arrangement.spacedBy(1.5.dp),
                        ) {
                            Text(
                                text = MobileUiStrings.gamepadFsGpDriverTitle(zh),
                                color = CcText1,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                text = driverSub,
                                color = if (gamepadDriverStatus == GDRIVER_FAILED) CcDanger else CcText3,
                                fontSize = 10.sp,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        when (gamepadDriverStatus) {
                            GDRIVER_INSTALLED -> P2StatusBadge(text = MobileUiStrings.gamepadFsGpDriverReadyBadge(zh), accentGreen = true)
                            GDRIVER_NOT_INSTALLED -> P2PillButton(
                                label = MobileUiStrings.gamepadBtnInstallGamepadDriver(zh),
                                primary = true,
                                onClick = onInstallDriver,
                            )
                            GDRIVER_INSTALLING -> Box(
                                modifier = Modifier
                                    .height(26.dp)
                                    .clip(CircleShape)
                                    .background(Color(0x1DFFFFFF))
                                    .border(0.75.dp, CcGlassRimBrush, CircleShape)
                                    .padding(horizontal = 12.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                CircularProgressIndicator(
                                    color = CcText1,
                                    strokeWidth = 2.dp,
                                    modifier = Modifier.size(13.dp),
                                )
                            }
                            GDRIVER_FAILED -> P2PillButton(
                                label = MobileUiStrings.commonRetry(zh),
                                danger = true,
                                onClick = onInstallDriver,
                            )
                            else -> P2StatusBadge(text = MobileUiStrings.gamepadFsGpDriverOldBadge(zh), accentGreen = false)
                        }
                    }
                }
            },
        )
    }
}

@Composable
private fun ControlCenterSecurityPage(
    state: RcUiState,
    isDual: Boolean,
    onBack: () -> Unit,
    onClose: () -> Unit,
    onTogglePrivacyScreen: () -> Unit,
    onToggleAutoPrivacy: () -> Unit,
    onSetPrivacyOverlay: (Boolean) -> Unit,
    onToggleLockOnDisconnect: () -> Unit,
    onUnlockNow: () -> Unit,
    onSendCtrlAltDel: () -> Unit,
    onShowToast: (String) -> Unit,
) {
    val zh = LocalUiChinese.current
    val canTogglePrivacy = state.sessionPhase == SessionPhase.Connected &&
        state.privacyAllowed &&
        state.pendingPrivacy == null
    val lockForced = state.privacyScreen
    val canSwitchMode = state.privacyAllowed && !state.privacyScreen && state.pendingPrivacy == null
    val activeOverlay = if (state.hostLinux) {
        true
    } else if (state.privacyScreen) {
        !state.privacyPhysical
    } else {
        state.vdisplayPref.privacyOverlay
    }
    val privacySub = when {
        !state.privacyAllowed -> MobileUiStrings.securityPrivacyNoPerm(zh)
        state.pendingPrivacy == true -> MobileUiStrings.securityPrivacyStarting(zh)
        state.pendingPrivacy == false -> MobileUiStrings.securityPrivacyStopping(zh)
        state.privacyScreen -> MobileUiStrings.securityPrivacyOnDesc(zh)
        else -> MobileUiStrings.securityPrivacyOffDesc(zh)
    }

    Column(
        modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        P2SubHeader(title = MobileUiStrings.securityFsNavSecurityTitle(zh), onBack = onBack, onClose = onClose)

        CcSubGrid2(
            wide = isDual,
            leftWeight = 54f,
            rightWeight = 46f,
            modifier = if (isDual) Modifier.weight(1f) else Modifier,
            left = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    CcCardHeader(
                        title = if (!zh) "Privacy & Auto-Lock" else "隐私屏与自动锁屏",
                        trailing = if (state.privacyScreen) {
                            { P2StatusBadge(text = MobileUiStrings.securityFsPrivacyOnShort(zh), accentGreen = true) }
                        } else {
                            null
                        },
                    )

                    P2ToggleRow(
                        title = MobileUiStrings.securityPrivacyScreen(zh),
                        subtitle = privacySub,
                        checked = state.pendingPrivacy ?: state.privacyScreen,
                        enabled = canTogglePrivacy,
                        onCheckedChange = { onTogglePrivacyScreen() },
                    )

                    if (state.privacyNotice.isNotEmpty()) {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(10.dp))
                                .background(CcDangerBg)
                                .padding(horizontal = 9.dp, vertical = 5.dp),
                        ) {
                            Text(
                                text = state.privacyNotice,
                                color = CcDanger,
                                fontSize = 10.5.sp,
                                lineHeight = 14.sp,
                            )
                        }
                    }

                    P2MenuSep(verticalPadding = 0.dp)

                    P2ToggleRow(
                        title = MobileUiStrings.securityPrivacyAutoEnable(zh),
                        subtitle = if (!zh) "Auto-enable when connecting to this PC" else "建立会话后自动启用隐私屏",
                        checked = state.vdisplayPref.autoPrivacy,
                        enabled = state.privacyAllowed,
                        onCheckedChange = { onToggleAutoPrivacy() },
                    )

                    P2MenuSep(verticalPadding = 0.dp)

                    P2ToggleRow(
                        title = MobileUiStrings.securityLockOnDisconnect(zh),
                        subtitle = when {
                            lockForced -> MobileUiStrings.securityFsPrivacyForcedLockSub(zh)
                            state.hostMac -> MobileUiStrings.securityFsLockOnDiscMacSub(zh)
                            else -> MobileUiStrings.securityFsLockOnDiscNormalSub(zh)
                        },
                        checked = state.vdisplayPref.lockOnDisconnect || lockForced,
                        enabled = state.privacyAllowed && !lockForced,
                        lockedBadge = if (lockForced) MobileUiStrings.securityFsPrivacyLockedBadge(zh) else null,
                        onDisabledClick = if (lockForced) {
                            { onShowToast(MobileUiStrings.securityFsPrivacyForcedLockSub(zh)) }
                        } else {
                            null
                        },
                        onCheckedChange = { onToggleLockOnDisconnect() },
                    )

                    if (!state.hostMac) {
                        if (isDual) {
                            Spacer(modifier = Modifier.weight(1f))
                        }
                        Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween,
                            ) {
                                Text(
                                    text = MobileUiStrings.securityPrivacyModeLabel(zh),
                                    color = CcText2,
                                    fontSize = 11.sp,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                )
                                if (state.privacyScreen) {
                                    Text(
                                        text = MobileUiStrings.securityPrivacyModeSwitchHint(zh),
                                        color = CcText3,
                                        fontSize = 10.sp,
                                        maxLines = 1,
                                    )
                                }
                            }
                            P2PrivacyModeSelector(
                                overlaySelected = activeOverlay,
                                overlayLabel = MobileUiStrings.securityPrivacyModeOverlay(zh),
                                physicalLabel = MobileUiStrings.securityPrivacyModePhysical(zh),
                                enabled = canSwitchMode,
                                physicalEnabled = !state.hostLinux,
                                onSelect = onSetPrivacyOverlay,
                                onDisabledClick = if (state.privacyScreen) {
                                    { onShowToast(MobileUiStrings.securityPrivacyModeSwitchHint(zh)) }
                                } else {
                                    null
                                },
                            )
                        }
                    }
                }
            },
            right = {
                CcGlassCard(
                    modifier = if (isDual) Modifier.fillMaxSize() else Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    CcCardHeader(title = MobileUiStrings.securityFsSystemControlShort(zh))

                    if (state.hostMac) {
                        P2ActionRow(
                            title = MobileUiStrings.securityFsForceQuitMac(zh),
                            trailingText = "⌥⌘Esc",
                            onClick = onSendCtrlAltDel,
                        )
                    } else {
                        P2ActionRow(
                            title = MobileUiStrings.securityFsSendCtrlAltDel(zh),
                            subtitle = if (!zh) "Open remote Windows security options" else "呼出远程 Windows 安全选项界面",
                            trailingText = "${MobileUiStrings.securityFsSecurityScreenHint(zh)} ›",
                            onClick = onSendCtrlAltDel,
                        )
                    }

                    if (state.remoteLocked && state.remoteCanUnlock) {
                        val hasSaved = state.activeDevice?.id?.let { state.unlockVaultMeta.containsKey(it) } == true
                        P2ActionRow(
                            title = if (!zh) {
                                if (hasSaved) "Unlock Now" else "Unlock Screen"
                            } else {
                                if (hasSaved) "一键解锁" else "解锁屏幕"
                            },
                            subtitle = if (!zh) {
                                "Enter PIN or password while locked"
                            } else {
                                "对方处于锁屏状态时输入 PIN / 密码解锁"
                            },
                            trailingText = if (!zh) {
                                "Unlock ›"
                            } else {
                                if (hasSaved) "已存凭据 ›" else "解锁 ›"
                            },
                            onClick = onUnlockNow,
                        )
                    }
                }
            },
        )
    }
}

@Composable
private fun P2PrivacyModeSelector(
    overlaySelected: Boolean,
    overlayLabel: String,
    physicalLabel: String,
    enabled: Boolean,
    physicalEnabled: Boolean = true,
    onSelect: (Boolean) -> Unit,
    onDisabledClick: (() -> Unit)? = null,
) {
    val currentOnSelect by rememberUpdatedState(onSelect)
    val context = LocalContext.current
    val currentFeedbackPrefs by rememberUpdatedState(LocalFeedbackPrefs.current)
    val thumbPos by animateFloatAsState(
        targetValue = if (overlaySelected) 0f else 1f,
        animationSpec = spring(dampingRatio = 0.85f, stiffness = Spring.StiffnessMediumLow),
        label = "privacyModeThumb",
    )
    val pillShape = CircleShape

    BoxWithConstraints(
        modifier = Modifier
            .fillMaxWidth()
            .height(30.dp)
            .alpha(if (enabled) 1f else 0.45f)
            .clip(pillShape)
            .background(CcSegTrackDark)
            .border(0.5.dp, CcTrackRim, pillShape)
            .padding(3.dp),
    ) {
        val segW = maxWidth / 2
        Box(
            modifier = Modifier
                .offset { IntOffset((segW.toPx() * thumbPos).roundToInt(), 0) }
                .width(segW)
                .fillMaxHeight()
                .clip(pillShape)
                .background(Color.White),
        )
        Row(
            modifier = Modifier.fillMaxSize(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            listOf(
                Triple(true, Icons.Rounded.VisibilityOff, overlayLabel),
                Triple(false, Icons.Rounded.DesktopAccessDisabled, physicalLabel),
            ).forEach { (isOverlay, icon, label) ->
                val selected = overlaySelected == isOverlay
                val optionAllowed = isOverlay || physicalEnabled
                val itemEnabled = enabled && optionAllowed
                val contentColor by animateColorAsState(
                    targetValue = when {
                        selected -> CcInkDark
                        !optionAllowed -> Color(0x47FFFFFF)
                        else -> Color(0xC7FFFFFF)
                    },
                    animationSpec = tween(150),
                    label = "privacyModeOptionColor",
                )
                Row(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .clickable(
                            enabled = itemEnabled || (!enabled && onDisabledClick != null),
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                        ) {
                            if (itemEnabled) {
                                if (!selected) {
                                    playTouchHaptic(context, currentFeedbackPrefs.uiHaptic)
                                    currentOnSelect(isOverlay)
                                }
                            } else if (!enabled) {
                                onDisabledClick?.invoke()
                            }
                        }
                        .padding(horizontal = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally),
                ) {
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = contentColor,
                        modifier = Modifier.size(13.dp),
                    )
                    Text(
                        text = label,
                        color = contentColor,
                        fontSize = 10.5.sp,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

// ─────────────────────────── Shared P2 Controls ───────────────────────────

@Composable
internal fun P2SubHeader(
    title: String,
    onBack: () -> Unit,
    onClose: (() -> Unit)? = null,
    headerAction: (@Composable RowScope.() -> Unit)? = null,
    titleAccessory: (@Composable RowScope.() -> Unit)? = null,
) {
    val zh = LocalUiChinese.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 30.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier
                .height(28.dp)
                .clip(CircleShape)
                .background(Color(0x1DFFFFFF))
                .border(0.75.dp, CcGlassRimBrush, CircleShape)
                .liquidPress(pressedScale = 0.95f, onClick = onBack)
                .padding(start = 7.dp, end = 11.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowLeft,
                contentDescription = null,
                tint = Color(0xF2FFFFFF),
                modifier = Modifier.size(14.dp),
            )
            Text(
                text = MobileUiStrings.commonBack(zh),
                color = Color(0xF2FFFFFF),
                fontSize = 11.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )
        }
        Box(
            modifier = Modifier
                .width(1.dp)
                .height(11.dp)
                .background(CcHeaderSep),
        )
        Row(
            modifier = Modifier.weight(1f),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = title,
                color = Color.White,
                fontSize = 13.5.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = (-0.15).sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            if (titleAccessory != null) {
                titleAccessory()
            }
        }
        if (headerAction != null) {
            headerAction()
        }
        if (onClose != null) {
            CcCircleIconButton(
                icon = Icons.Rounded.Close,
                contentDescription = MobileUiStrings.commonClose(zh),
                onClick = onClose,
            )
        }
    }
}

@Composable
internal fun P2SectionLabel(text: String) {
    Text(
        text = text,
        color = CcText2,
        fontSize = 11.sp,
        lineHeight = 14.sp,
        fontWeight = FontWeight.Medium,
        maxLines = 1,
        modifier = Modifier.padding(start = 2.dp, bottom = 3.dp),
    )
}

@Composable
internal fun P2MenuSep(verticalPadding: Dp = 4.dp) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = verticalPadding)
            .height(0.5.dp)
            .background(Color(0x17FFFFFF)),
    )
}

@Composable
internal fun P2ToggleRow(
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
            .padding(vertical = 3.dp),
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
                    color = CcText1,
                    fontSize = 12.sp,
                    lineHeight = 15.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (lockedBadge != null) {
                    Row(
                        modifier = Modifier
                            .clip(CircleShape)
                            .background(Color(0x24FFFFFF))
                            .padding(horizontal = 6.dp, vertical = 1.5.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Lock,
                            contentDescription = null,
                            tint = CcText2,
                            modifier = Modifier.size(9.5.dp),
                        )
                        Text(
                            text = lockedBadge,
                            color = CcText2,
                            fontSize = 9.5.sp,
                            lineHeight = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                        )
                    }
                }
            }
            if (!subtitle.isNullOrEmpty()) {
                Text(
                    text = subtitle,
                    color = CcText3,
                    fontSize = 10.sp,
                    lineHeight = 13.sp,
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
internal fun P2ActionRow(
    title: String,
    trailingText: String? = null,
    trailingIcon: ImageVector? = null,
    danger: Boolean = false,
    subtitle: String? = null,
    onClick: () -> Unit,
) {
    val bg = if (danger) CcDangerBg else Color(0x11FFFFFF)
    val contentColor = if (danger) CcDanger else CcText1

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(13.dp))
            .background(bg)
            .liquidPress(pressedScale = 0.985f, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(1.5.dp),
        ) {
            Text(
                text = title,
                color = contentColor,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (!subtitle.isNullOrEmpty()) {
                Text(
                    text = subtitle,
                    color = if (danger) CcDanger.copy(alpha = 0.75f) else CcText3,
                    fontSize = 10.sp,
                    lineHeight = 13.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (trailingText != null) {
            Text(
                text = trailingText,
                color = if (danger) CcDanger else CcText3,
                fontSize = 10.5.sp,
                maxLines = 1,
            )
        }
        if (trailingIcon != null) {
            Icon(
                imageVector = trailingIcon,
                contentDescription = null,
                tint = contentColor,
                modifier = Modifier.size(15.dp),
            )
        }
    }
}

@Composable
internal fun P2PillButton(
    label: String,
    primary: Boolean = false,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val bg = when {
        primary -> Color.White
        danger -> CcDangerBg
        else -> Color(0x1DFFFFFF)
    }
    val textColor = when {
        primary -> CcInkDark
        danger -> CcDanger
        else -> Color(0xF0FFFFFF)
    }
    Box(
        modifier = Modifier
            .height(if (danger) 24.dp else 28.dp)
            .clip(CircleShape)
            .background(bg)
            .then(
                if (!primary && !danger) {
                    Modifier.border(0.75.dp, CcGlassRimBrush, CircleShape)
                } else {
                    Modifier
                },
            )
            .liquidPress(pressedScale = 0.95f, onClick = onClick)
            .padding(horizontal = if (danger) 9.dp else 11.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = textColor,
            fontSize = if (danger) 10.5.sp else 11.sp,
            fontWeight = if (primary || danger) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
        )
    }
}

@Composable
internal fun P2StatusBadge(
    text: String,
    accentGreen: Boolean,
) {
    val bg = if (accentGreen) CcBadgeGreenBg else Color(0x24FFFFFF)
    val color = if (accentGreen) CcBadgeGreenFg else Color(0xE6FFFFFF)
    Box(
        modifier = Modifier
            .clip(CircleShape)
            .background(bg)
            .padding(horizontal = 8.dp, vertical = 2.5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            color = color,
            fontSize = 10.sp,
            fontWeight = FontWeight.SemiBold,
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
    val context = LocalContext.current
    val currentFeedbackPrefs by rememberUpdatedState(LocalFeedbackPrefs.current)
    val trackW = 38.dp
    val trackH = 22.dp
    val pad = 2.dp
    val knobSize = 18.dp
    val track by animateColorAsState(
        targetValue = if (checked) Color.White else Color(0x57000000),
        animationSpec = tween(180),
        label = "p2SwitchTrack",
    )
    val rim by animateColorAsState(
        targetValue = if (checked) Color.Transparent else Color(0x29FFFFFF),
        animationSpec = tween(180),
        label = "p2SwitchRim",
    )
    val knobColor by animateColorAsState(
        targetValue = if (checked) CcInkDark else Color(0xE0FFFFFF),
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
            .alpha(if (enabled) 1f else 0.45f)
            .clip(CircleShape)
            .background(track)
            .border(0.5.dp, rim, CircleShape)
            .clickable(
                enabled = enabled || onDisabledClick != null,
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
            ) {
                if (enabled) {
                    playTouchHaptic(context, currentFeedbackPrefs.uiHaptic)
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
internal fun P2SegmentedBar(
    options: List<Pair<Int, String>>,
    selectedValue: Int,
    onSelect: (Int) -> Unit,
    compactText: Boolean = false,
    modifier: Modifier = Modifier,
) {
    if (options.isEmpty()) return
    val currentOnSelect by rememberUpdatedState(onSelect)
    val context = LocalContext.current
    val currentFeedbackPrefs by rememberUpdatedState(LocalFeedbackPrefs.current)
    val selectedIndex = options.indexOfFirst { it.first == selectedValue }.coerceAtLeast(0)
    val thumbPosState = animateFloatAsState(
        targetValue = selectedIndex.toFloat(),
        animationSpec = spring(dampingRatio = 0.85f, stiffness = Spring.StiffnessMediumLow),
        label = "p2SegThumb",
    )
    val pillShape = CircleShape
    BoxWithConstraints(
        modifier = modifier
            .fillMaxWidth()
            .height(30.dp)
            .clip(pillShape)
            .background(CcSegTrackDark)
            .border(0.5.dp, CcTrackRim, pillShape)
            .padding(3.dp),
    ) {
        val segW = maxWidth / options.size
        Box(
            modifier = Modifier
                .offset { IntOffset((segW.toPx() * thumbPosState.value).roundToInt(), 0) }
                .width(segW)
                .fillMaxHeight()
                .clip(pillShape)
                .background(Color.White),
        )
        Row(modifier = Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
            options.forEachIndexed { i, (value, label) ->
                key(value) {
                    val selected = i == selectedIndex
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                            .clip(pillShape)
                            .liquidPress(pressedScale = 0.96f) {
                                if (!selected) {
                                    playTouchHaptic(context, currentFeedbackPrefs.uiHaptic)
                                    currentOnSelect(value)
                                }
                            }
                            .padding(horizontal = 3.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = label,
                            color = if (selected) CcInkDark else Color(0xC7FFFFFF),
                            fontSize = if (compactText) 11.sp else 11.sp,
                            lineHeight = 13.sp,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                            style = L2TightTextStyle,
                            textAlign = TextAlign.Center,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

internal class SliderEdit(private val commit: (Float) -> Unit) {
    private var closed = false
    var pending by mutableStateOf<Float?>(null)
        private set

    fun preview(value: Float) {
        if (!closed) pending = value
    }

    fun close() {
        closed = true
        finish()
    }

    fun finish() {
        val value = pending ?: return
        pending = null
        commit(value)
    }
}

@Composable
internal fun rememberSliderEdit(owner: Any, onCommit: (Float) -> Unit): SliderEdit = key(owner) {
    val latestCommit by rememberUpdatedState(onCommit)
    val edit = remember { SliderEdit { latestCommit(it) } }
    DisposableEffect(edit) { onDispose { edit.close() } }
    edit
}

@Composable
internal fun P2GamepadSliderRow(
    label: String,
    valueText: String,
    fraction: Float,
    onFractionChange: (Float) -> Unit,
    onValueChangeFinished: () -> Unit = {},
) {
    val currentOnFinish by rememberUpdatedState(onValueChangeFinished)
    val currentOnChange by rememberUpdatedState(onFractionChange)
    var dragging by remember { mutableStateOf(false) }

    Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = label,
                color = CcText1,
                fontSize = 11.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = valueText,
                color = CcText2,
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                style = TextStyle(fontFeatureSettings = "tnum"),
                maxLines = 1,
            )
        }
        P2Slider(
            fraction = fraction,
            dragging = dragging,
            accentColor = Color.White,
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
                currentOnFinish()
            },
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

/**
 * Slim full-capsule slider (.apple-track.slim, 20.dp height) for secondary pages:
 * pure white rounded pill fill over translucent dark track, animated drag stretch, NO circular knob.
 */
@Composable
internal fun P2Slider(
    fraction: Float,
    dragging: Boolean,
    accentColor: Color,
    onDragStart: (Float) -> Unit,
    onDragMove: (Float, Boolean) -> Unit,
    onDragEnd: (Float) -> Unit,
    modifier: Modifier = Modifier,
    trackColor: Color = Color(0x61000000),
) {
    val currentOnStart by rememberUpdatedState(onDragStart)
    val currentOnMove by rememberUpdatedState(onDragMove)
    val currentOnEnd by rememberUpdatedState(onDragEnd)

    val scaleX by animateFloatAsState(
        targetValue = if (dragging) 1.01f else 1f,
        animationSpec = spring(dampingRatio = 0.8f, stiffness = 500f),
        label = "p2SliderScaleX",
    )
    val scaleY by animateFloatAsState(
        targetValue = if (dragging) 1.08f else 1f,
        animationSpec = spring(dampingRatio = 0.8f, stiffness = 500f),
        label = "p2SliderScaleY",
    )

    Box(
        modifier = modifier
            .height(20.dp)
            .graphicsLayer {
                this.scaleX = scaleX
                this.scaleY = scaleY
            }
            .clip(CircleShape)
            .border(0.5.dp, CcTrackRim, CircleShape)
            .pointerInput(Unit) {
                fun xToFraction(xPx: Float): Float {
                    val w = size.width.toFloat().coerceAtLeast(1f)
                    return (xPx / w).coerceIn(0f, 1f)
                }

                val touchSlop = viewConfiguration.touchSlop
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = true)
                    var claimed = false
                    var lastFrac = xToFraction(down.position.x)
                    var lastPct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)

                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.firstOrNull { it.id == down.id } ?: break
                        if (change.isConsumed) return@awaitEachGesture
                        if (!change.pressed) {
                            change.consume()
                            lastFrac = xToFraction(change.position.x)
                            currentOnStart(lastFrac)
                            currentOnEnd(lastFrac)
                            return@awaitEachGesture
                        }
                        val delta = change.position - down.position
                        val absX = abs(delta.x)
                        val absY = abs(delta.y)
                        if (absX >= touchSlop || absY >= touchSlop) {
                            if (absX > absY * 1.2f) {
                                claimed = true
                                change.consume()
                                lastFrac = xToFraction(change.position.x)
                                lastPct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)
                                currentOnStart(lastFrac)
                                break
                            } else {
                                return@awaitEachGesture
                            }
                        }
                    }

                    if (!claimed) return@awaitEachGesture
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
        Canvas(modifier = Modifier.fillMaxSize()) {
            val r = size.height / 2f
            drawRoundRect(
                color = trackColor,
                cornerRadius = CornerRadius(r, r),
                size = size,
            )
            val fillW = (size.width * clamped).coerceIn(0f, size.width)
            if (fillW > 0.5f) {
                val fillR = r.coerceAtMost(fillW / 2f)
                drawRoundRect(
                    color = accentColor,
                    cornerRadius = CornerRadius(fillR, fillR),
                    size = Size(fillW, size.height),
                )
            }
        }
    }
}
