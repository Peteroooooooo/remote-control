package com.rc.android.ui

import android.content.Context
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

private val REPEAT_MORPH_KEY_IDS = setOf("bksp", "del", "left", "up", "down", "right", "space")

/**
 * P3 Morphing Capsule Keyboard — strict 1:1 port of the latest `docs/redesign/android-p3-morph.html`:
 *
 * - Main 5-button capsule hides and morphs in-place into [MorphKeyboardBar] (never auto-pops IME).
 * - Dual strictly-isolated IME modes ([MorphImeMode.Direct] via `Aa` button straight to PC,
 *   [MorphImeMode.Draft] via WeChat-style multiline draft box with auto-expanding height & Send).
 * - 43 built-in shortcut keys (default 6: 复制 / 粘贴 / 撤销 / ⌫ 删除 / Delete / ↵ 回车).
 * - Drag-and-drop shortcut customizer lives directly inside the `…` Control Center ([MorphShortcutCustomizerContent]).
 */
internal enum class MorphImeMode { None, Direct, Draft }

internal data class MorphShortcutDef(
    val id: String,
    val labelZh: String,
    val labelEn: String,
    val modifierScan: Int? = null,
    val mods: List<Int> = emptyList(),
    val scan: Int = 0,
    val danger: Boolean = false,
)

internal val ALL_MORPH_KEYS: List<MorphShortcutDef> = listOf(
    // 常用编辑 & 切换
    MorphShortcutDef("copy", "复制", "Copy", mods = listOf(Scan.CTRL), scan = 0x2E),
    MorphShortcutDef("paste", "粘贴", "Paste", mods = listOf(Scan.CTRL), scan = 0x2F),
    MorphShortcutDef("undo", "撤销", "Undo", mods = listOf(Scan.CTRL), scan = 0x2C),
    MorphShortcutDef("all", "全选", "All", mods = listOf(Scan.CTRL), scan = 0x1E),
    MorphShortcutDef("esc", "Esc", "Esc", scan = Scan.ESC),
    MorphShortcutDef("wintab", "切窗", "Switch", mods = listOf(Scan.ALT), scan = Scan.TAB),
    MorphShortcutDef("tab", "Tab", "Tab", scan = Scan.TAB),
    MorphShortcutDef("ctrl", "Ctrl", "Ctrl", modifierScan = Scan.CTRL),
    // 编辑 & 删除
    MorphShortcutDef("bksp", "⌫ 删除", "⌫ Bksp", scan = Scan.BACKSPACE),
    MorphShortcutDef("del", "Delete", "Delete", scan = Scan.DELETE),
    MorphShortcutDef("enter", "↵ 回车", "↵ Enter", scan = Scan.ENTER),
    MorphShortcutDef("space", "空格", "Space", scan = Scan.SPACE),
    MorphShortcutDef("cut", "剪切", "Cut", mods = listOf(Scan.CTRL), scan = 0x2D),
    MorphShortcutDef("redo", "重做", "Redo", mods = listOf(Scan.CTRL), scan = 0x15),
    MorphShortcutDef("save", "保存", "Save", mods = listOf(Scan.CTRL), scan = 0x1F),
    MorphShortcutDef("find", "查找", "Find", mods = listOf(Scan.CTRL), scan = 0x21),
    MorphShortcutDef("replace", "替换", "Replace", mods = listOf(Scan.CTRL), scan = 0x23),
    // 方向 & 翻页导航
    MorphShortcutDef("left", "←", "←", scan = Scan.LEFT),
    MorphShortcutDef("up", "↑", "↑", scan = Scan.UP),
    MorphShortcutDef("down", "↓", "↓", scan = Scan.DOWN),
    MorphShortcutDef("right", "→", "→", scan = Scan.RIGHT),
    MorphShortcutDef("home", "Home", "Home", scan = Scan.HOME),
    MorphShortcutDef("end", "End", "End", scan = Scan.END),
    MorphShortcutDef("pgup", "PgUp", "PgUp", scan = 0xE049),
    MorphShortcutDef("pgdn", "PgDn", "PgDn", scan = 0xE051),
    // 粘滞修饰键
    MorphShortcutDef("shift", "Shift", "Shift", modifierScan = Scan.SHIFT),
    MorphShortcutDef("alt", "Alt", "Alt", modifierScan = Scan.ALT),
    MorphShortcutDef("win", "Win", "Win", modifierScan = Scan.WIN),
    // 窗口 / 浏览器 / 系统常用
    MorphShortcutDef("taskview", "多任务", "Task View", mods = listOf(Scan.WIN), scan = Scan.TAB),
    MorphShortcutDef("desk", "桌面", "Desktop", mods = listOf(Scan.WIN), scan = 0x20),
    MorphShortcutDef("minwin", "最小化", "Minimize", mods = listOf(Scan.WIN), scan = Scan.DOWN),
    MorphShortcutDef("explorer", "文件", "Files", mods = listOf(Scan.WIN), scan = 0x12),
    MorphShortcutDef("shot", "截图", "Snip", mods = listOf(Scan.WIN, Scan.SHIFT), scan = 0x1F),
    MorphShortcutDef("newtab", "新标签", "New Tab", mods = listOf(Scan.CTRL), scan = 0x14),
    MorphShortcutDef("clstab", "关标签", "Close Tab", mods = listOf(Scan.CTRL), scan = 0x11),
    MorphShortcutDef("refresh", "刷新", "Refresh", scan = Scan.f(5)),
    MorphShortcutDef("rename", "F2重命名", "F2 Rename", scan = Scan.f(2)),
    MorphShortcutDef("f11", "F11全屏", "F11 Full", scan = Scan.f(11)),
    MorphShortcutDef("f12", "F12调试", "F12 Dev", scan = Scan.f(12)),
    MorphShortcutDef("task", "任务管理", "Task Mgr", mods = listOf(Scan.CTRL, Scan.SHIFT), scan = Scan.ESC),
    MorphShortcutDef("lock", "锁屏", "Lock", mods = listOf(Scan.WIN), scan = 0x26),
    MorphShortcutDef("close", "Alt+F4", "Alt+F4", mods = listOf(Scan.ALT), scan = Scan.f(4), danger = true),
    MorphShortcutDef("cad", "安全界", "Ctrl+Alt+Del", mods = listOf(Scan.CTRL, Scan.ALT), scan = Scan.DELETE, danger = true),
)

internal val DEFAULT_MORPH_KEY_IDS: List<String> = listOf("copy", "paste", "undo", "bksp", "del", "enter")

internal object MorphKeyStore {
    private const val PREFS = "rc_fullscreen_capsule"
    private const val KEY_ORDER = "p3m_sc_order_v2"

    fun loadOrder(context: Context): List<String> {
        val raw = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_ORDER, null)
            ?: return DEFAULT_MORPH_KEY_IDS
        val valid = ALL_MORPH_KEYS.map { it.id }.toSet()
        val parsed = raw.split(',').map { it.trim() }.filter { it in valid }.distinct()
        return parsed.ifEmpty { DEFAULT_MORPH_KEY_IDS }
    }

    fun saveOrder(context: Context, order: List<String>) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_ORDER, order.joinToString(","))
            .apply()
    }

    fun loadPos(context: Context, landscape: Boolean): Offset? =
        CapsuleLayoutStore.loadPanelPos(context, "p3m_bar", landscape)

    fun savePos(context: Context, landscape: Boolean, pos: Offset) =
        CapsuleLayoutStore.savePanelPos(context, "p3m_bar", landscape, pos)

    fun clearPos(context: Context, landscape: Boolean) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .remove("p3m_bar_${if (landscape) "land" else "port"}_v1")
            .apply()
    }
}

internal const val MORPH_DRAFT_SENTINEL = "\u200B"

@Composable
internal fun MorphKeyboardBar(
    isWide: Boolean,
    isPhoneLandscape: Boolean,
    isEn: Boolean,
    draftField: TextFieldValue,
    onDraftFieldChange: (TextFieldValue) -> Unit,
    imeMode: MorphImeMode,
    pcKeyboardOpen: Boolean,
    dragging: Boolean,
    shortcutOrder: List<String>,
    modStates: Map<Int, KeyBarModState>,
    focusRequester: FocusRequester,
    onBackToCapsule: () -> Unit,
    onBackToShortcuts: () -> Unit,
    onFocusDraftInput: () -> Unit,
    onDraftFocusChanged: (Boolean) -> Unit,
    onToggleDirectIme: () -> Unit,
    onSendDraft: (text: String, withEnter: Boolean) -> Unit,
    onClearDraft: () -> Unit,
    onEmptyBackspace: () -> Unit,
    onHitShortcut: (MorphShortcutDef) -> Unit,
    onTogglePcKeyboard: () -> Unit,
    onModifierDown: ((Int) -> Unit)? = null,
    onModifierLongPress: ((Int) -> Boolean)? = null,
    onModifierUp: ((Int, Boolean) -> Unit)? = null,
    onGrabBoundsChanged: (Rect) -> Unit = {},
    onDraftBoxBoundsChanged: (Rect) -> Unit = {},
    onKeysStripBoundsChanged: (Rect) -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val cleanDraft = draftField.text.removePrefix(MORPH_DRAFT_SENTINEL)
    val hasDraft = cleanDraft.isNotEmpty()
    // Wide-screen in-place horizontal takeover: when wide & focused on Draft Box, collapse shortcuts
    // into a single [⚡] icon, temporarily hide [全键盘], and let the SAME BasicTextField span full width.
    val wideTakeover = isWide && imeMode == MorphImeMode.Draft
    val wideIdle = isWide && !wideTakeover
    val barShape = RoundedCornerShape(
        when {
            wideIdle -> 999.dp
            wideTakeover -> if (isPhoneLandscape) 18.dp else 22.dp
            else -> 20.dp
        },
    )
    val keyMap = remember { ALL_MORPH_KEYS.associateBy { it.id } }
    val repeatScope = rememberCoroutineScope()
    val density = androidx.compose.ui.platform.LocalDensity.current
    val repeatCancelPx = with(density) { 8.dp.toPx() }
    val latestOnHitShortcut by rememberUpdatedState(onHitShortcut)
    val latestOnModifierDown by rememberUpdatedState(onModifierDown)
    val latestOnModifierLongPress by rememberUpdatedState(onModifierLongPress)
    val latestOnModifierUp by rememberUpdatedState(onModifierUp)
    val morphHaptics = LocalHapticFeedback.current
    val slim = isPhoneLandscape

    Box(
        modifier = modifier
            .then(
                if (slim) {
                    Modifier.widthIn(max = 560.dp).fillMaxWidth()
                } else if (isWide) {
                    Modifier.widthIn(max = 700.dp).fillMaxWidth()
                } else {
                    Modifier.fillMaxWidth()
                },
            )
            .shadow(if (dragging) 16.dp else 10.dp, barShape)
            .clip(barShape)
            .background(Color(0xEB14151A))
            .border(
                width = if (dragging) 1.25.dp else 0.75.dp,
                color = if (dragging) Color(0x75FFFFFF) else Color(0x38FFFFFF),
                shape = barShape,
            ),
    ) {
        // Top-center 0ms instant drag handle: 60×10dp rim touch target around a 30×3dp pill (24×2dp in slim landscape).
        Box(
            modifier = Modifier
                .align(Alignment.TopCenter)
                .width(60.dp)
                .height(10.dp)
                .onGloballyPositioned { coords ->
                    if (coords.isAttached) onGrabBoundsChanged(coords.boundsInRoot())
                },
            contentAlignment = Alignment.TopCenter,
        ) {
            Box(
                modifier = Modifier
                    .padding(top = 1.5.dp)
                    .width(if (dragging) (if (slim) 32.dp else 38.dp) else (if (slim) 24.dp else 30.dp))
                    .height(if (slim) 2.dp else 3.dp)
                    .clip(CircleShape)
                    .background(if (dragging) Color(0xD1FFFFFF) else Color(0x47FFFFFF)),
            )
        }

        val leftBtn: @Composable () -> Unit = {
            Box(
                modifier = Modifier
                    .size(if (slim) 26.dp else 32.dp)
                    .clip(CircleShape)
                    .background(Color(0x1FFFFFFF))
                    .semantics {
                        contentDescription = if (wideTakeover) {
                            if (isEn) "Back to shortcuts" else "切回快捷键栏"
                        } else {
                            if (isEn) "Back to capsule" else "变回主胶囊"
                        }
                    }
                    .liquidPress(
                        pressedScale = 0.90f,
                        onClick = if (wideTakeover) onBackToShortcuts else onBackToCapsule,
                    ),
                contentAlignment = Alignment.Center,
            ) {
                if (wideTakeover) {
                    Icon(
                        imageVector = Icons.Rounded.Bolt,
                        contentDescription = null,
                        tint = Color.White,
                        modifier = Modifier.size(if (slim) 13.5.dp else 16.dp),
                    )
                } else {
                    Text(
                        text = "‹",
                        color = Color.White,
                        fontSize = if (slim) 15.sp else 18.sp,
                        fontWeight = FontWeight.SemiBold,
                        lineHeight = if (slim) 15.sp else 18.sp,
                    )
                }
            }
        }

        val shortcutStrip: @Composable (Modifier) -> Unit = { stripMod ->
            Row(
                modifier = stripMod
                    .height(if (slim) 26.dp else 34.dp)
                    .alpha(if (hasDraft) 0.62f else 1f)
                    .onGloballyPositioned { coords ->
                        if (coords.isAttached) onKeysStripBoundsChanged(coords.boundsInRoot())
                    }
                    .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
                    .drawWithContent {
                        drawContent()
                        drawRect(
                            brush = Brush.horizontalGradient(
                                0f to Color.Black,
                                0.88f to Color.Black,
                                1f to Color.Transparent,
                            ),
                            blendMode = BlendMode.DstIn,
                        )
                    }
                    .horizontalScroll(rememberScrollState())
                    .padding(end = if (slim) 8.dp else 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(if (slim) 4.dp else 5.dp),
            ) {
                shortcutOrder.forEach { id ->
                    val def = keyMap[id] ?: return@forEach
                    val isRepeatKey = id in REPEAT_MORPH_KEY_IDS
                    var holding by remember(id) { mutableStateOf(false) }
                    val modSt = def.modifierScan?.let { modStates[it] ?: KeyBarModState.Off } ?: KeyBarModState.Off
                    val bg = when {
                        holding -> Color(0x52FFFFFF)
                        modSt == KeyBarModState.Locked -> Color(0xFFF5F5F7)
                        modSt == KeyBarModState.Armed -> Color(0x47FFFFFF)
                        def.danger -> Color(0x29FF453A)
                        else -> Color(0x1AFFFFFF)
                    }
                    val borderCol = when {
                        modSt == KeyBarModState.Locked -> Color.White
                        modSt == KeyBarModState.Armed -> Color(0x8CFFFFFF)
                        def.danger -> Color(0x57FF453A)
                        else -> Color(0x21FFFFFF)
                    }
                    val fg = when {
                        modSt == KeyBarModState.Locked -> Color(0xFF141519)
                        def.danger -> Color(0xFFFF6961)
                        else -> Color.White
                    }
                    val keyScale by animateFloatAsState(
                        targetValue = if (holding) 0.93f else 1f,
                        animationSpec = spring(dampingRatio = 0.75f, stiffness = 550f),
                        label = "morphKeyScale_$id",
                    )
                    Box(
                        modifier = Modifier
                            .graphicsLayer { scaleX = keyScale; scaleY = keyScale }
                            .height(if (slim) 24.dp else 30.dp)
                            .widthIn(min = if (slim) 28.dp else 34.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(bg)
                            .border(0.5.dp, borderCol, RoundedCornerShape(999.dp))
                            .then(
                                when {
                                    def.modifierScan != null &&
                                        onModifierDown != null &&
                                        onModifierLongPress != null &&
                                        onModifierUp != null -> {
                                        val modScan = def.modifierScan
                                        Modifier.pointerInput(id) {
                                            awaitEachGesture {
                                                val down = awaitFirstDown(requireUnconsumed = false)
                                                val pid = down.id
                                                val downPos = down.position
                                                var canceled = false
                                                holding = true
                                                latestOnModifierDown?.invoke(modScan)
                                                val job = repeatScope.launch {
                                                    delay(MODIFIER_LONG_PRESS_MS)
                                                    if (canceled) return@launch
                                                    if (latestOnModifierLongPress?.invoke(modScan) == true) {
                                                        morphHaptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                                    }
                                                }
                                                try {
                                                    while (true) {
                                                        val ev = awaitPointerEvent()
                                                        val ch = ev.changes.firstOrNull { it.id == pid }
                                                        if (ch == null) {
                                                            canceled = true
                                                            break
                                                        }
                                                        if ((ch.position - downPos).getDistance() > repeatCancelPx) {
                                                            canceled = true
                                                            job.cancel()
                                                            break
                                                        }
                                                        if (!ch.pressed) {
                                                            ch.consume()
                                                            break
                                                        }
                                                    }
                                                } finally {
                                                    job.cancel()
                                                    holding = false
                                                    latestOnModifierUp?.invoke(modScan, canceled)
                                                }
                                            }
                                        }
                                    }
                                    isRepeatKey -> {
                                        Modifier.pointerInput(id) {
                                            awaitEachGesture {
                                                val down = awaitFirstDown(requireUnconsumed = false)
                                                val pid = down.id
                                                val downPos = down.position
                                                var canceled = false
                                                var repeated = false
                                                val job = repeatScope.launch {
                                                    delay(300L)
                                                    if (canceled) return@launch
                                                    repeated = true
                                                    holding = true
                                                    var step = 0
                                                    while (!canceled) {
                                                        latestOnHitShortcut(def)
                                                        step++
                                                        delay((120L - step * 15L).coerceAtLeast(55L))
                                                    }
                                                }
                                                try {
                                                    while (true) {
                                                        val ev = awaitPointerEvent()
                                                        val ch = ev.changes.firstOrNull { it.id == pid } ?: break
                                                        if (!repeated && (ch.position - downPos).getDistance() > repeatCancelPx) {
                                                            canceled = true
                                                            job.cancel()
                                                            break
                                                        }
                                                        if (!ch.pressed) {
                                                            if (!canceled && !repeated) {
                                                                ch.consume()
                                                                latestOnHitShortcut(def)
                                                            }
                                                            break
                                                        }
                                                    }
                                                } finally {
                                                    canceled = true
                                                    job.cancel()
                                                    holding = false
                                                }
                                            }
                                        }
                                    }
                                    else -> {
                                        Modifier.liquidPress(pressedScale = 0.93f) { onHitShortcut(def) }
                                    }
                                },
                            )
                            .padding(horizontal = if (slim) 7.dp else 9.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = if (isEn) def.labelEn else def.labelZh,
                            color = fg,
                            fontSize = if (slim) 10.5.sp else 11.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            softWrap = false,
                        )
                    }
                }
            }
        }

        val latestDraftField by rememberUpdatedState(draftField)
        val latestCleanDraft by rememberUpdatedState(cleanDraft)
        val latestImeMode by rememberUpdatedState(imeMode)
        val latestWideIdle by rememberUpdatedState(wideIdle)
        val latestWideTakeover by rememberUpdatedState(wideTakeover)
        val latestIsPhoneLandscape by rememberUpdatedState(isPhoneLandscape)
        val latestIsEn by rememberUpdatedState(isEn)
        val latestOnDraftFieldChange by rememberUpdatedState(onDraftFieldChange)
        val latestOnFocusDraftInput by rememberUpdatedState(onFocusDraftInput)
        val latestOnDraftFocusChanged by rememberUpdatedState(onDraftFocusChanged)
        val latestOnSendDraft by rememberUpdatedState(onSendDraft)
        val latestOnClearDraft by rememberUpdatedState(onClearDraft)
        val latestOnEmptyBackspace by rememberUpdatedState(onEmptyBackspace)
        val latestOnDraftBoxBoundsChanged by rememberUpdatedState(onDraftBoxBoundsChanged)

        val draftInputBox: @Composable (Modifier) -> Unit = { boxMod ->
            val curDraft = latestDraftField
            val curClean = latestCleanDraft
            val curHasDraft = curClean.isNotEmpty()
            val curWideIdle = latestWideIdle
            val curWideTakeover = latestWideTakeover
            val curPhoneLand = latestIsPhoneLandscape
            val curEn = latestIsEn
            val draftFocused = latestImeMode == MorphImeMode.Draft
            val inputShape = RoundedCornerShape(
                when {
                    curWideIdle -> 999.dp
                    curWideTakeover -> 18.dp
                    else -> 16.dp
                },
            )
            val draftMaxLines = when {
                curWideIdle -> 1
                curPhoneLand -> 3
                else -> 4
            }
            val draftMaxH = when {
                curWideIdle -> if (curPhoneLand) 20.dp else 24.dp
                curPhoneLand -> 54.dp
                else -> 92.dp
            }
            val inputBg = when {
                curWideIdle && curHasDraft -> Color(0x26FFFFFF)
                draftFocused -> Color(0x21FFFFFF)
                else -> Color(0x17FFFFFF)
            }
            val inputBorder = when {
                curWideIdle && curHasDraft -> Color(0x52FFFFFF)
                draftFocused -> Color(0x5CFFFFFF)
                else -> Color(0x24FFFFFF)
            }
            val boxH = if (curPhoneLand) 26.dp else 32.dp
            Row(
                modifier = boxMod
                    .onGloballyPositioned { coords ->
                        if (coords.isAttached) latestOnDraftBoxBoundsChanged(coords.boundsInRoot())
                    }
                    .then(
                        if (curWideIdle) Modifier.height(boxH) else Modifier.heightIn(min = boxH),
                    )
                    .clip(inputShape)
                    .background(inputBg)
                    .border(width = 0.5.dp, color = inputBorder, shape = inputShape)
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = { latestOnFocusDraftInput() },
                    )
                    .padding(
                        start = if (curPhoneLand) 9.dp else 11.dp,
                        end = if (curPhoneLand) 3.dp else 4.dp,
                        top = if (curWideIdle) 0.dp else if (curPhoneLand) 2.dp else 3.dp,
                        bottom = if (curWideIdle) 0.dp else if (curPhoneLand) 2.dp else 3.dp,
                    ),
                verticalAlignment = if (curWideIdle) Alignment.CenterVertically else Alignment.Bottom,
                horizontalArrangement = Arrangement.spacedBy(if (curWideIdle) 5.dp else 8.dp),
            ) {
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = if (curPhoneLand) 22.dp else 26.dp, max = draftMaxH)
                        .pointerInput(Unit) {
                            // Non-consuming tap watcher on Initial pass so tapping ANYWHERE on BasicTextField
                            // (even when it already holds Compose focus) ALWAYS re-invokes onFocusDraftInput().
                            awaitEachGesture {
                                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                                val pid = down.id
                                val downPos = down.position
                                var moved = false
                                while (true) {
                                    val ev = awaitPointerEvent(PointerEventPass.Initial)
                                    val ch = ev.changes.firstOrNull { it.id == pid } ?: break
                                    if ((ch.position - downPos).getDistance() > 24f) moved = true
                                    if (!ch.pressed) {
                                        if (!moved) latestOnFocusDraftInput()
                                        break
                                    }
                                }
                            }
                        },
                    contentAlignment = Alignment.CenterStart,
                ) {
                    if (curClean.isEmpty()) {
                        Text(
                            text = when {
                                curWideTakeover -> if (curEn) "Type here, auto-wraps & scrolls…" else "输入文字，超长自动换行可上下滑改…"
                                curWideIdle -> if (curEn) "Type here…" else "点此打字…"
                                else -> if (curEn) "Tap to type (multi-line)…" else "点此打字（支持多行长文本）…"
                            },
                            color = Color(0x70EBEBF5),
                            fontSize = if (curPhoneLand) 11.sp else 12.5.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    BasicTextField(
                        value = curDraft,
                        onValueChange = { incoming ->
                            if (!incoming.text.startsWith(MORPH_DRAFT_SENTINEL)) {
                                if (curClean.isEmpty()) {
                                    latestOnEmptyBackspace()
                                }
                                val restored = MORPH_DRAFT_SENTINEL + incoming.text
                                val sel = incoming.selection
                                latestOnDraftFieldChange(
                                    TextFieldValue(
                                        text = restored,
                                        selection = TextRange(
                                            (sel.start + 1).coerceIn(1, restored.length),
                                            (sel.end + 1).coerceIn(1, restored.length),
                                        ),
                                        composition = null,
                                    ),
                                )
                            } else {
                                val s0 = incoming.selection.start.coerceAtLeast(1)
                                val s1 = incoming.selection.end.coerceAtLeast(1)
                                latestOnDraftFieldChange(
                                    if (s0 != incoming.selection.start || s1 != incoming.selection.end) {
                                        incoming.copy(selection = TextRange(s0, s1))
                                    } else {
                                        incoming
                                    },
                                )
                            }
                        },
                        // NEVER flip singleLine between true/false — changing ImeOptions.singleLine
                        // restarts TextInputSession and drops the Android soft keyboard on ColorOS/Gboard!
                        singleLine = false,
                        maxLines = draftMaxLines,
                        textStyle = TextStyle(
                            color = Color.White,
                            fontSize = if (curPhoneLand) 11.5.sp else 13.sp,
                            lineHeight = if (curPhoneLand) 16.sp else 19.sp,
                        ),
                        cursorBrush = SolidColor(Color(0xFFF5F5F7)),
                        modifier = Modifier
                            .fillMaxWidth()
                            .focusRequester(focusRequester)
                            .onFocusChanged { st -> latestOnDraftFocusChanged(st.isFocused) },
                    )
                }

                // Clear [×] button: ONLY visible when draft is non-empty, spaced >= 8dp from [发送] in multiline.
                if (curHasDraft) {
                    Box(
                        modifier = Modifier
                            .padding(bottom = if (curWideIdle) 0.dp else if (curPhoneLand) 1.5.dp else 2.dp)
                            .size(if (curPhoneLand) 17.dp else 20.dp)
                            .clip(CircleShape)
                            .background(Color(0x24FFFFFF))
                            .semantics { contentDescription = if (curEn) "Clear draft" else "清空草稿" }
                            .clickable(onClick = { latestOnClearDraft() }),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = "×",
                            color = Color(0xC7FFFFFF),
                            fontSize = if (curPhoneLand) 10.5.sp else 12.sp,
                            lineHeight = if (curPhoneLand) 10.5.sp else 12.sp,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                }

                Box(
                    modifier = Modifier
                        .padding(bottom = if (curWideIdle) 0.dp else 1.dp)
                        .height(if (curPhoneLand) 20.dp else 24.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(if (curHasDraft) Color(0xFFF5F5F7) else Color(0x1FFFFFFF))
                        .semantics { contentDescription = if (curEn) "Send text" else "发送" }
                        .clickable {
                            val txt = latestDraftField.text.removePrefix(MORPH_DRAFT_SENTINEL)
                            if (txt.isNotEmpty()) {
                                latestOnSendDraft(txt, false)
                                latestOnDraftFieldChange(TextFieldValue(MORPH_DRAFT_SENTINEL, TextRange(1)))
                            }
                        }
                        .padding(horizontal = if (curPhoneLand) 7.dp else 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = if (curEn) "Send" else "发送",
                        color = if (curHasDraft) Color(0xFF141519) else Color(0x73FFFFFF),
                        fontSize = if (curPhoneLand) 10.sp else 11.sp,
                        fontWeight = FontWeight.Bold,
                        maxLines = 1,
                    )
                }
            }
        }

        val directImeBtn: @Composable () -> Unit = {
            val isImeOn = imeMode != MorphImeMode.None
            val fg = if (isImeOn) Color(0xFF141519) else Color(0xE6FFFFFF)
            Row(
                modifier = Modifier
                    .height(if (slim) 24.dp else 30.dp)
                    .widthIn(min = if (slim) 26.dp else 32.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (isImeOn) Color(0xFFF5F5F7) else Color(0x1CFFFFFF))
                    .semantics {
                        contentDescription = if (isImeOn) {
                            if (isEn) "Hide system IME" else "关闭系统输入法"
                        } else {
                            if (isEn) "Open system IME" else "开启系统输入法"
                        }
                    }
                    .liquidPress(pressedScale = 0.92f, onClick = onToggleDirectIme)
                    .padding(horizontal = if (slim) 6.5.dp else 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(if (slim) 2.5.dp else 3.dp),
            ) {
                Text(
                    text = "Aa",
                    color = fg,
                    fontSize = if (slim) 10.5.sp else 11.5.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                )
                if (isWide) {
                    Text(
                        text = if (isEn) "IME" else "输入法",
                        color = fg,
                        fontSize = if (slim) 10.sp else 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                    )
                }
            }
        }

        val pcBtn: @Composable (Boolean) -> Unit = { withLabel ->
            val fg = if (pcKeyboardOpen) Color(0xFF141519) else Color(0xE6FFFFFF)
            Row(
                modifier = Modifier
                    .height(if (slim) 24.dp else 30.dp)
                    .widthIn(min = if (slim) 24.dp else 30.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (pcKeyboardOpen) Color(0xFFF5F5F7) else Color(0x1CFFFFFF))
                    .semantics { contentDescription = if (isEn) "Full PC keyboard" else "电脑全键盘" }
                    .liquidPress(pressedScale = 0.92f, onClick = onTogglePcKeyboard)
                    .padding(horizontal = if (withLabel) (if (slim) 7.dp else 9.dp) else 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(if (slim) 2.5.dp else 3.dp),
            ) {
                Icon(
                    imageVector = Icons.Rounded.Keyboard,
                    contentDescription = null,
                    tint = fg,
                    modifier = Modifier.size(if (slim) 12.dp else 14.5.dp),
                )
                if (withLabel) {
                    Text(
                        text = if (isEn) "PC" else "全键盘",
                        color = fg,
                        fontSize = if (slim) 10.sp else 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                    )
                }
            }
        }

        // Unified single Layout keeps draftInputBox (child 3) in the EXACT same fixed slot across
        // wide-idle / wide-takeover / portrait layouts so BasicTextField NEVER detaches or drops IME!
        Layout(
            content = {
                leftBtn() // 0: [‹] or [⚡] in wideTakeover
                shortcutStrip(Modifier) // 1: collapsed (0x0) in wideTakeover
                Box(
                    modifier = Modifier
                        .width(0.5.dp)
                        .height(if (slim) 16.dp else 20.dp)
                        .background(Color(0x29FFFFFF)),
                ) // 2: divider in wideIdle only
                draftInputBox(Modifier) // 3: SAME BasicTextField always
                directImeBtn() // 4: [Aa] / [Aa 输入法]
                pcBtn(isWide) // 5: hidden (0x0) in wideTakeover
            },
            modifier = Modifier
                .fillMaxWidth()
                .padding(
                    horizontal = if (slim) 5.dp else 6.dp,
                    vertical = when {
                        slim -> 3.dp
                        isWide -> 4.dp
                        else -> 6.dp
                    },
                ),
        ) { measurables, constraints ->
            val gap = (if (slim) 4.dp else if (wideTakeover) 6.dp else 5.dp).roundToPx()
            val maxW = constraints.maxWidth.coerceAtLeast(0)
            val loose = constraints.copy(minWidth = 0, minHeight = 0)
            val leftP = measurables[0].measure(loose)
            val directP = measurables[4].measure(loose)

            when {
                wideTakeover -> {
                    // Wide focused takeover: [⚡] [Full-width auto-growing Draft Box] [Aa 输入法], bottom-aligned!
                    val stripP = measurables[1].measure(Constraints.fixed(0, 0))
                    val divP = measurables[2].measure(Constraints.fixed(0, 0))
                    val pcP = measurables[5].measure(Constraints.fixed(0, 0))
                    val draftW = (maxW - leftP.width - directP.width - gap * 2).coerceAtLeast(0)
                    val draftP = measurables[3].measure(
                        Constraints(minWidth = draftW, maxWidth = draftW, minHeight = 0, maxHeight = loose.maxHeight),
                    )
                    val baseLineH = maxOf(
                        (if (slim) 26.dp else 32.dp).roundToPx(),
                        leftP.height,
                        directP.height,
                    )
                    val rowH = maxOf(baseLineH, draftP.height)
                    layout(maxW, rowH) {
                        stripP.placeRelative(0, 0)
                        divP.placeRelative(0, 0)
                        pcP.placeRelative(0, 0)
                        var x = 0
                        // Align [⚡] and [Aa 输入法] to the vertical center of the bottom line of Draft Box:
                        // dead-center when 1 line, cleanly pinned to bottom line when multiline!
                        val bottomLineTop = rowH - baseLineH
                        leftP.placeRelative(x, bottomLineTop + (baseLineH - leftP.height) / 2); x += leftP.width + gap
                        draftP.placeRelative(x, rowH - draftP.height); x += draftP.width + gap
                        directP.placeRelative(x, bottomLineTop + (baseLineH - directP.height) / 2)
                    }
                }
                wideIdle -> {
                    // Wide idle single row: [‹] [Shortcuts scroll] | [Draft preview] [Aa 输入法] [⌨ 全键盘]
                    val divP = measurables[2].measure(loose)
                    val pcP = measurables[5].measure(loose)
                    val draftMinW = (if (slim) 96.dp else 110.dp).roundToPx()
                    val draftMaxW = (if (slim) 176.dp else 230.dp).roundToPx()
                    val fixedW = leftP.width + divP.width + directP.width + pcP.width + gap * 5
                    val avail = (maxW - fixedW).coerceAtLeast(draftMinW)
                    val targetDraftW = draftMaxW.coerceAtMost((avail * 0.42f).toInt().coerceAtLeast(draftMinW)).coerceAtMost(avail)
                    val draftP = measurables[3].measure(
                        Constraints(minWidth = targetDraftW, maxWidth = targetDraftW, minHeight = 0, maxHeight = loose.maxHeight),
                    )
                    val stripW = (maxW - fixedW - draftP.width).coerceAtLeast(0)
                    val stripP = measurables[1].measure(
                        Constraints(minWidth = stripW, maxWidth = stripW, minHeight = 0, maxHeight = loose.maxHeight),
                    )
                    val rowH = maxOf((if (slim) 28.dp else 36.dp).roundToPx(), leftP.height, stripP.height, divP.height, draftP.height, directP.height, pcP.height)
                    layout(maxW, rowH) {
                        var x = 0
                        leftP.placeRelative(x, (rowH - leftP.height) / 2); x += leftP.width + gap
                        stripP.placeRelative(x, (rowH - stripP.height) / 2); x += stripP.width + gap
                        divP.placeRelative(x, (rowH - divP.height) / 2); x += divP.width + gap
                        draftP.placeRelative(x, (rowH - draftP.height) / 2); x += draftP.width + gap
                        directP.placeRelative(x, (rowH - directP.height) / 2); x += directP.width + gap
                        pcP.placeRelative(x, (rowH - pcP.height) / 2)
                    }
                }
                else -> {
                    // Portrait (narrow): compact 2 rows with full-width 4-line auto-growing Draft Box on Row 2
                    val divP = measurables[2].measure(Constraints.fixed(0, 0))
                    val pcP = measurables[5].measure(loose)
                    val row1Fixed = leftP.width + directP.width + pcP.width + gap * 3
                    val stripW = (maxW - row1Fixed).coerceAtLeast(0)
                    val stripP = measurables[1].measure(
                        Constraints(minWidth = stripW, maxWidth = stripW, minHeight = 0, maxHeight = loose.maxHeight),
                    )
                    val draftP = measurables[3].measure(
                        Constraints(minWidth = maxW, maxWidth = maxW, minHeight = 0, maxHeight = loose.maxHeight),
                    )
                    val row1H = maxOf(leftP.height, stripP.height, directP.height, pcP.height)
                    val totalH = row1H + gap + draftP.height
                    layout(maxW, totalH) {
                        var x = 0
                        leftP.placeRelative(x, (row1H - leftP.height) / 2); x += leftP.width + gap
                        stripP.placeRelative(x, (row1H - stripP.height) / 2); x += stripP.width + gap
                        directP.placeRelative(x, (row1H - directP.height) / 2); x += directP.width + gap
                        pcP.placeRelative(x, (row1H - pcP.height) / 2)
                        divP.placeRelative(0, 0)
                        draftP.placeRelative(0, row1H + gap)
                    }
                }
            }
        }
    }
}

/**
 * Embedded inside the `…` 3-dot Control Center (`ControlCenterPage.KeyboardShortcuts`),
 * matching `android-p3-morph.html` (`pg === 'kbsc'`) 1:1.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun MorphShortcutCustomizerContent(
    isEn: Boolean,
    order: List<String>,
    onBack: () -> Unit,
    onOrderChange: (List<String>) -> Unit,
    onResetDefault: () -> Unit,
    onShowToast: (String) -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val keyMap = remember { ALL_MORPH_KEYS.associateBy { it.id } }
    val chipBounds = remember { mutableStateMapOf<String, Rect>() }
    var draggingId by remember { mutableStateOf<String?>(null) }
    var overId by remember { mutableStateOf<String?>(null) }
    val latestOrder by rememberUpdatedState(order)
    val latestOnOrderChange by rememberUpdatedState(onOrderChange)

    LaunchedEffect(order) {
        chipBounds.keys.retainAll(order.toSet())
    }

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // Header: ‹ 返回 | 自定义键盘快捷键 | [重置默认]
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 4.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
                modifier = Modifier.weight(1f),
            ) {
                Box(
                    modifier = Modifier
                        .height(26.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(Color(0x1AFFFFFF))
                        .border(0.5.dp, Color(0x1AFFFFFF), RoundedCornerShape(999.dp))
                        .clickable(onClick = onBack)
                        .padding(start = 7.dp, end = 10.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = if (isEn) "‹ Back" else "‹ 返回",
                        color = Color.White,
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
                Text(
                    text = if (isEn) "Keyboard Shortcuts" else "自定义键盘快捷键",
                    color = Color.White,
                    fontSize = 13.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Box(
                modifier = Modifier
                    .height(26.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(Color(0x1FFFFFFF))
                    .border(0.5.dp, Color(0x24FFFFFF), RoundedCornerShape(999.dp))
                    .clickable(onClick = onResetDefault)
                    .padding(horizontal = 10.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = if (isEn) "Reset" else "重置默认",
                    color = Color.White,
                    fontSize = 11.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }

        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(0.5.dp)
                .background(Color(0x17FFFFFF)),
        )

        Text(
            text = if (isEn) {
                "Enabled (hold & drag to reorder; saved automatically)"
            } else {
                "已启用（按住左右/上下拖动排顺序，松手即记住）"
            },
            color = Color(0x8FEBEBF5),
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
        )

        val slotShape = RoundedCornerShape(14.dp)
        FlowRow(
            modifier = Modifier
                .fillMaxWidth()
                .clip(slotShape)
                .background(Color(0x0DFFFFFF))
                .border(0.5.dp, Color(0x29FFFFFF), slotShape)
                .padding(8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            order.forEachIndexed { idx, id ->
                val def = keyMap[id] ?: return@forEachIndexed
                val isDrag = draggingId == id
                val isOver = overId == id
                var chipCoords by remember(id) { mutableStateOf<LayoutCoordinates?>(null) }
                val sc by animateFloatAsState(
                    targetValue = if (isDrag) 1.08f else 1f,
                    animationSpec = spring(dampingRatio = 0.7f, stiffness = 500f),
                    label = "kbscDragScale_$id",
                )
                Row(
                    modifier = Modifier
                        .onGloballyPositioned { coords ->
                            chipCoords = coords
                            if (coords.isAttached) chipBounds[id] = coords.boundsInRoot()
                        }
                        .graphicsLayer { scaleX = sc; scaleY = sc }
                        .height(30.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(if (isDrag) Color(0xFFF5F5F7) else Color(0x21FFFFFF))
                        .border(
                            width = if (isOver) 1.5.dp else 0.5.dp,
                            color = when {
                                isOver -> Color(0xB3FFFFFF)
                                isDrag -> Color.White
                                else -> Color(0x33FFFFFF)
                            },
                            shape = RoundedCornerShape(999.dp),
                        )
                        .pointerInput(id) {
                            awaitEachGesture {
                                val down = awaitFirstDown(requireUnconsumed = false)
                                val pid = down.id
                                val aborted = withTimeoutOrNull(140L) {
                                    while (true) {
                                        val ev = awaitPointerEvent(PointerEventPass.Initial)
                                        val ch = ev.changes.firstOrNull { it.id == pid } ?: return@withTimeoutOrNull true
                                        if (!ch.pressed) return@withTimeoutOrNull true
                                    }
                                    @Suppress("UNREACHABLE_CODE") true
                                } ?: false
                                if (aborted) return@awaitEachGesture
                                draggingId = id
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                try {
                                    while (true) {
                                        val ev = awaitPointerEvent(PointerEventPass.Initial)
                                        val ch = ev.changes.firstOrNull { it.id == pid } ?: break
                                        ch.consume()
                                        if (!ch.pressed) break
                                        val c = chipCoords?.takeIf { it.isAttached } ?: continue
                                        val rootPos = c.localToRoot(ch.position)
                                        val cur = latestOrder.toMutableList()
                                        val target = chipBounds.entries.firstOrNull { (k, rect) ->
                                            k != id && k in cur && rect.contains(rootPos)
                                        }?.key
                                        overId = target
                                        if (target != null) {
                                            val from = cur.indexOf(id)
                                            val to = cur.indexOf(target)
                                            if (from >= 0 && to >= 0 && from != to) {
                                                cur.removeAt(from)
                                                cur.add(to, id)
                                                latestOnOrderChange(cur)
                                            }
                                        }
                                    }
                                } finally {
                                    draggingId = null
                                    overId = null
                                }
                            }
                        }
                        .padding(start = 8.dp, end = 5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        text = "${idx + 1}",
                        color = if (isDrag) Color(0x99141519) else Color(0x8CFFFFFF),
                        fontSize = 9.5.sp,
                        fontFamily = FontFamily.Monospace,
                    )
                    Text(
                        text = if (isEn) def.labelEn else def.labelZh,
                        color = if (isDrag) Color(0xFF141519) else Color.White,
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                    )
                    Box(
                        modifier = Modifier
                            .size(18.dp)
                            .clip(CircleShape)
                            .background(Color(0x24FFFFFF))
                            .clickable {
                                if (order.size <= 1) {
                                    onShowToast(if (isEn) "Keep at least 1 shortcut" else "至少保留 1 个快捷键")
                                } else {
                                    onOrderChange(order.filter { it != id })
                                }
                            },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = "×",
                            color = Color(0xD9FFFFFF),
                            fontSize = 11.sp,
                            lineHeight = 11.sp,
                        )
                    }
                }
            }
        }

        val pool = ALL_MORPH_KEYS.filter { it.id !in order }
        Text(
            text = if (isEn) {
                "Available keys (tap to add · ${pool.size})"
            } else {
                "可添加按键（点按加入 · 共 ${pool.size} 个）"
            },
            color = Color(0x8FEBEBF5),
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
        )

        FlowRow(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 210.dp)
                .verticalScroll(rememberScrollState())
                .padding(bottom = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            pool.forEach { def ->
                Box(
                    modifier = Modifier
                        .height(29.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(Color(0x12FFFFFF))
                        .border(0.5.dp, Color(0x29FFFFFF), RoundedCornerShape(999.dp))
                        .clickable {
                            if (def.id !in order) onOrderChange(order + def.id)
                        }
                        .padding(horizontal = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = "＋ ${if (isEn) def.labelEn else def.labelZh}",
                        color = Color(0xD6FFFFFF),
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
        }
    }
}
