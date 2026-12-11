package com.rc.android.ui

import android.content.ClipboardManager
import android.content.Context
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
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
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs

internal enum class KeyBarModState { Off, Armed, Locked }

internal enum class KbTab { Ime, Pc, Shortcuts }

private enum class ScCategory { Edit, Sys, Dev, Num }

/** One key on the full PC keyboard. `mod` marks Ctrl/Alt/Shift/Win (sticky). */
internal data class K(
    val label: String,
    val scan: Int,
    val w: Float = 1f,
    val repeat: Boolean = false,
    val mod: Boolean = false,
    val caps: Boolean = false,
    val isLetter: Boolean = false,
    val shiftLabel: String? = null,
)

/** One shortcut button in the P2.3 4-category shortcut panel. */
private data class ScItem(
    val labelZh: String,
    val labelEn: String,
    val subZh: String,
    val subEn: String = subZh,
    val mods: List<Int> = emptyList(),
    val scan: Int,
    val repeat: Boolean = false,
    val danger: Boolean = false,
)

private fun letters(row: String, base: Int) = row.mapIndexed { i, c ->
    K(c.toString(), base + i, isLetter = true, shiftLabel = c.uppercase())
}

private val PcRows: List<List<K>> = listOf(
    listOf(K("Esc", Scan.ESC)) + (1..12).map { K("F$it", Scan.f(it)) } + K("Del", Scan.DELETE, repeat = true),
    listOf(K("`", 0x29, shiftLabel = "~")) +
        "1234567890".mapIndexed { i, c ->
            K(c.toString(), 0x02 + i, shiftLabel = ")!@#$%^&*(".let { s -> s[(i + 1) % 10].toString() })
        } +
        listOf(
            K("-", 0x0C, shiftLabel = "_"),
            K("=", 0x0D, shiftLabel = "+"),
            K("Bksp", Scan.BACKSPACE, w = 1.6f, repeat = true),
        ),
    listOf(K("Tab", Scan.TAB, w = 1.4f)) + letters("qwertyuiop", 0x10) +
        listOf(K("[", 0x1A, shiftLabel = "{"), K("]", 0x1B, shiftLabel = "}"), K("\\", 0x2B, w = 1.2f, shiftLabel = "|")),
    listOf(K("Caps", Scan.CAPS, w = 1.7f, caps = true)) + letters("asdfghjkl", 0x1E) +
        listOf(K(";", 0x27, shiftLabel = ":"), K("'", 0x28, shiftLabel = "\""), K("Enter", Scan.ENTER, w = 1.9f)),
    listOf(K("Shift", Scan.SHIFT, w = 2.4f, mod = true)) + letters("zxcvbnm", 0x2C) +
        listOf(
            K(",", 0x33, shiftLabel = "<"),
            K(".", 0x34, shiftLabel = ">"),
            K("/", 0x35, shiftLabel = "?"),
            K("↑", Scan.UP, w = 1.2f, repeat = true),
            K("Home", Scan.HOME),
        ),
    listOf(
        K("Ctrl", Scan.CTRL, w = 1.4f, mod = true),
        K("Win", Scan.WIN, w = 1.2f, mod = true),
        K("Alt", Scan.ALT, w = 1.2f, mod = true),
        K("Space", Scan.SPACE, w = 6.2f),
        K("←", Scan.LEFT, w = 1.2f, repeat = true),
        K("↓", Scan.DOWN, w = 1.2f, repeat = true),
        K("→", Scan.RIGHT, w = 1.2f, repeat = true),
        K("End", Scan.END),
    ),
)

private val ScEditItems = listOf(
    ScItem("全选", "Select All", "Ctrl+A", mods = listOf(Scan.CTRL), scan = 0x1E),
    ScItem("复制", "Copy", "Ctrl+C", mods = listOf(Scan.CTRL), scan = 0x2E),
    ScItem("粘贴", "Paste", "Ctrl+V", mods = listOf(Scan.CTRL), scan = 0x2F),
    ScItem("剪切", "Cut", "Ctrl+X", mods = listOf(Scan.CTRL), scan = 0x2D),
    ScItem("撤销", "Undo", "Ctrl+Z", mods = listOf(Scan.CTRL), scan = 0x2C),
    ScItem("重做", "Redo", "Ctrl+Y", mods = listOf(Scan.CTRL), scan = 0x15),
    ScItem("保存", "Save", "Ctrl+S", mods = listOf(Scan.CTRL), scan = 0x1F),
    ScItem("查找", "Find", "Ctrl+F", mods = listOf(Scan.CTRL), scan = 0x21),
    ScItem("Home", "Home", "行首", "Line Start", scan = Scan.HOME),
    ScItem("End", "End", "行尾", "Line End", scan = Scan.END),
    ScItem("Del", "Del", "向后删", "Fwd Del", scan = Scan.DELETE, repeat = true),
    ScItem("Bksp", "Bksp", "退格", "Backspace", scan = Scan.BACKSPACE, repeat = true),
)

private val ScSysItems = listOf(
    ScItem("切窗", "Switch", "Alt+Tab", mods = listOf(Scan.ALT), scan = Scan.TAB),
    ScItem("桌面", "Desktop", "Win+D", mods = listOf(Scan.WIN), scan = 0x20),
    ScItem("多任务", "Task View", "Win+Tab", mods = listOf(Scan.WIN), scan = Scan.TAB),
    ScItem("关窗", "Close", "Alt+F4", mods = listOf(Scan.ALT), scan = Scan.f(4)),
    ScItem("文件", "Explorer", "Win+E", mods = listOf(Scan.WIN), scan = 0x12),
    ScItem("任务管理", "Task Mgr", "Ctrl+Shift+Esc", mods = listOf(Scan.CTRL, Scan.SHIFT), scan = Scan.ESC),
    ScItem("锁屏", "Lock", "Win+L", mods = listOf(Scan.WIN), scan = 0x26),
    ScItem("截图", "Snip", "Win+Shift+S", mods = listOf(Scan.WIN, Scan.SHIFT), scan = 0x1F),
    ScItem("运行", "Run", "Win+R", mods = listOf(Scan.WIN), scan = 0x13),
    ScItem("中/英", "IME", "Win+Space", mods = listOf(Scan.WIN), scan = Scan.SPACE),
    ScItem("最小化", "Minimize", "Win+↓", mods = listOf(Scan.WIN), scan = Scan.DOWN),
    ScItem("安全界", "Security", "Ctrl+Alt+Del", mods = listOf(Scan.CTRL, Scan.ALT), scan = Scan.DELETE, danger = true),
)

private val ScDevItems = listOf(
    ScItem("中断", "Interrupt", "Ctrl+C", mods = listOf(Scan.CTRL), scan = 0x2E),
    ScItem("命令板", "Palette", "Ctrl+Shift+P", mods = listOf(Scan.CTRL, Scan.SHIFT), scan = 0x19),
    ScItem("全局搜", "Find All", "Ctrl+Shift+F", mods = listOf(Scan.CTRL, Scan.SHIFT), scan = 0x21),
    ScItem("注释", "Comment", "Ctrl+/", mods = listOf(Scan.CTRL), scan = 0x35),
    ScItem("终端", "Terminal", "Ctrl+`", mods = listOf(Scan.CTRL), scan = 0x29),
    ScItem("格式化", "Format", "Shift+Alt+F", mods = listOf(Scan.SHIFT, Scan.ALT), scan = 0x21),
    ScItem("跳定义", "Go to Def", "F12", scan = Scan.f(12)),
    ScItem("运行", "Run", "F5", scan = Scan.f(5)),
    ScItem("重命名", "Rename", "F2", scan = Scan.f(2)),
    ScItem("清屏", "Clear", "Ctrl+L", mods = listOf(Scan.CTRL), scan = 0x26),
    ScItem("上一条", "Prev Cmd", "↑", scan = Scan.UP, repeat = true),
    ScItem("补全", "Complete", "Tab", scan = Scan.TAB),
)

private val ScNumItems = listOf(
    ScItem("7", "7", "", scan = 0x08),
    ScItem("8", "8", "", scan = 0x09),
    ScItem("9", "9", "", scan = 0x0A),
    ScItem("⌫", "⌫", "Bksp", "Bksp", scan = Scan.BACKSPACE, repeat = true),
    ScItem("4", "4", "", scan = 0x05),
    ScItem("5", "5", "", scan = 0x06),
    ScItem("6", "6", "", scan = 0x07),
    ScItem("PgUp", "PgUp", "上页", "Page Up", scan = Scan.PGUP, repeat = true),
    ScItem("1", "1", "", scan = 0x02),
    ScItem("2", "2", "", scan = 0x03),
    ScItem("3", "3", "", scan = 0x04),
    ScItem("PgDn", "PgDn", "下页", "Page Dn", scan = Scan.PGDN, repeat = true),
    ScItem("0", "0", "", scan = 0x0B),
    ScItem(".", ".", "", scan = 0x34),
    ScItem("-", "-", "", scan = 0x0C),
    ScItem("Enter", "Enter", "回车", "Return", scan = Scan.ENTER),
)

/**
 * P2.3 Apple Dark Liquid Glass Keyboard System (Zero Draft Box):
 * - Top 3-tab full-round segmented bar (`系统输入法 | 电脑全键盘 | 快捷键`) + collapse chevron
 * - Horizontally scrollable top accessory bar (`◄ 光标滑轨 ►`, `粘贴`, `Esc`, `Tab`, `Ctrl`, `Alt`,
 *   `Shift`, `Win`, `←`, `↑`, `↓`, `→`, `Del`) shown across all 3 tabs
 * - Direct Android native IME sink (zero draft box), full PC keyboard, and 4-category shortcuts
 */
@Composable
internal fun RemoteKeyBar(
    compact: Boolean,
    phoneKeyboardOn: Boolean,
    pcKeyboardOpen: Boolean,
    hasHardwareKeyboard: Boolean,
    modStates: Map<Int, KeyBarModState>,
    onToggleModifier: (Int) -> Unit,
    onKey: (Int) -> Unit,
    onChord: (Int, Int) -> Unit,
    onSendDraft: (text: String, withEnter: Boolean) -> Unit,
    onModifierChordText: (String) -> Unit,
    onDraftFocused: () -> Unit,
    onTogglePhoneKeyboard: () -> Unit,
    onTogglePcKeyboard: () -> Unit,
    modifier: Modifier = Modifier,
    activeTab: KbTab = if (pcKeyboardOpen) KbTab.Pc else KbTab.Ime,
    suspendDirectIme: Boolean = false,
    panelDragModifier: Modifier = Modifier,
    onSendKey: ((Int, Boolean) -> Unit)? = null,
    onCollapse: (() -> Unit)? = null,
    onShowToast: ((String) -> Unit)? = null,
    onModifierDown: ((Int) -> Long)? = null,
    onModifierLongPress: ((Int, Long) -> Boolean)? = null,
    onModifierUp: ((Int, Boolean, Long) -> Unit)? = null,
    macHost: Boolean = false,
) {
    val isZh = !RcL10n.current.isEn
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current

    val pcH = if (compact) 25.dp else 34.dp
    val gap = if (compact) 4.dp else 5.dp
    val shift = (modStates[Scan.SHIFT] ?: KeyBarModState.Off) != KeyBarModState.Off
    var capsOn by remember { mutableStateOf(false) }
    var kbTab by remember(activeTab) { mutableStateOf(activeTab) }
    var imeView by remember { mutableStateOf<RemoteDirectImeView?>(null) }

    val currentOnKey by rememberUpdatedState(onKey)
    val currentOnChord by rememberUpdatedState(onChord)
    val currentOnToggleModifier by rememberUpdatedState(onToggleModifier)
    val currentOnSendDraft by rememberUpdatedState(onSendDraft)
    val currentOnModifierChordText by rememberUpdatedState(onModifierChordText)
    val currentOnDraftFocused by rememberUpdatedState(onDraftFocused)
    val currentModStates by rememberUpdatedState(modStates)
    val currentOnSendKey by rememberUpdatedState(onSendKey)

    val imeListener = remember {
        object : RemoteDirectImeView.Listener {
            override fun onCommitText(text: String, withEnter: Boolean) {
                currentOnSendDraft(text, withEnter)
            }

            override fun onKey(scan: Int) {
                currentOnKey(scan)
            }

            override fun onModifierChordText(text: String) {
                currentOnModifierChordText(text)
            }

            override fun modifierActive(): Boolean = currentModStates.values.any { it != KeyBarModState.Off }

            override fun onFocused() {
                currentOnDraftFocused()
            }
        }
    }

    val currentSuspendDirectIme by rememberUpdatedState(suspendDirectIme)

    // Show/hide the real Android native IME when on the System IME tab (paused when floating draft pill is focused).
    LaunchedEffect(kbTab, phoneKeyboardOn, pcKeyboardOpen, hasHardwareKeyboard, suspendDirectIme, imeView) {
        val view = imeView ?: return@LaunchedEffect
        if (suspendDirectIme) return@LaunchedEffect
        if (kbTab == KbTab.Ime && !pcKeyboardOpen) {
            if (phoneKeyboardOn) {
                if (hasHardwareKeyboard) {
                    view.requestFocus()
                } else {
                    view.showKeyboard()
                    // Re-assert focus after a short beat in case a closing Draft Pill BasicTextField
                    // just detached and Android IMM was mid-transition.
                    delay(80L)
                    if (!currentSuspendDirectIme && kbTab == KbTab.Ime && !pcKeyboardOpen && phoneKeyboardOn) {
                        view.showKeyboard()
                    }
                }
            } else {
                view.hideKeyboard()
            }
        } else {
            view.hideKeyboard()
        }
    }

    LaunchedEffect(imeView, kbTab, suspendDirectIme) {
        val view = imeView ?: return@LaunchedEffect
        if (suspendDirectIme) return@LaunchedEffect
        if (kbTab == KbTab.Ime && !pcKeyboardOpen && !phoneKeyboardOn) {
            currentOnDraftFocused()
            if (hasHardwareKeyboard) view.requestFocus() else view.showKeyboard()
        }
    }

    // Only hide the Android IME when RemoteKeyBar itself leaves composition (NOT when swapping
    // imeView instances during Draft Pill open/close, which must keep the System IME open).
    DisposableEffect(Unit) {
        onDispose {
            if (!currentSuspendDirectIme) {
                imeView?.hideKeyboard()
            }
            imeView?.clearBuffer()
        }
    }

    /** Sends a real single key, 2-key chord, or 3-key multi-modifier chord to the remote PC. */
    fun fireShortcut(mods: List<Int>, scan: Int) {
        when (mods.size) {
            0 -> currentOnKey(scan)
            1 -> currentOnChord(mods[0], scan)
            else -> {
                val rawSend = currentOnSendKey
                if (rawSend != null) {
                    mods.forEach { rawSend(it, true) }
                    currentOnKey(scan)
                    mods.asReversed().forEach { rawSend(it, false) }
                } else {
                    // Arm leading modifiers via onToggleModifier (sends KeyDown), then fire
                    // onChord(lastMod, scan) which taps the final chord and releases armed mods.
                    val leading = mods.dropLast(1)
                    for (m in leading) {
                        if ((currentModStates[m] ?: KeyBarModState.Off) == KeyBarModState.Off) {
                            currentOnToggleModifier(m)
                        }
                    }
                    currentOnChord(mods.last(), scan)
                }
            }
        }
    }

    /** Reads Android clipboard text and sends it straight to the PC, or falls back to Ctrl+V. */
    fun pasteClipboardToRemote() {
        val clipText = runCatching {
            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            val clip = cm?.primaryClip
            if (clip != null && clip.itemCount > 0) {
                clip.getItemAt(0)?.coerceToText(context)?.toString()
            } else {
                null
            }
        }.getOrNull()
        if (!clipText.isNullOrEmpty()) {
            currentOnSendDraft(clipText, false)
        } else {
            currentOnChord(Scan.CTRL, 0x2F)
        }
    }

    fun selectTab(target: KbTab) {
        kbTab = target
        when (target) {
            KbTab.Ime -> {
                onDraftFocused()
                imeView?.let { v ->
                    if (hasHardwareKeyboard) v.requestFocus() else v.showKeyboard()
                }
            }
            KbTab.Pc -> {
                imeView?.hideKeyboard()
                if (!pcKeyboardOpen) onTogglePcKeyboard()
            }
            KbTab.Shortcuts -> {
                imeView?.hideKeyboard()
                if (pcKeyboardOpen) onTogglePcKeyboard()
                if (phoneKeyboardOn) onTogglePhoneKeyboard()
            }
        }
    }

    fun collapseKeyboard() {
        imeView?.hideKeyboard()
        if (onCollapse != null) {
            onCollapse()
            return
        }
        if (pcKeyboardOpen) onTogglePcKeyboard()
        if (phoneKeyboardOn) onTogglePhoneKeyboard()
        if (kbTab == KbTab.Shortcuts) kbTab = KbTab.Ime
    }

    // Hidden 1dp native IME sink: ONLY mounted in System IME mode when the floating Draft Pill is NOT open,
    // so BasicTextField in the Draft Pill gets 100% exclusive Android IME focus with zero keystroke leakage.
    Box(modifier = modifier) {
        if (kbTab == KbTab.Ime && !suspendDirectIme) {
            AndroidView(
                factory = { ctx ->
                    RemoteDirectImeView(ctx).also {
                        it.listener = imeListener
                        imeView = it
                    }
                },
                update = { view ->
                    view.listener = imeListener
                },
                modifier = Modifier.size(1.dp),
            )
        }

        // 2. Pure PC Full Keyboard (bottom-docked, dedicated top edge drag handle, red-tinted × close at end of Row 0)
        if (kbTab == KbTab.Pc) {
            val shape = RoundedCornerShape(20.dp)
            Column(
                modifier = Modifier
                    .widthIn(max = 740.dp)
                    .fillMaxWidth()
                    .clip(shape)
                    .background(Color(0xEB16171C))
                    .border(0.75.dp, Color(0x29FFFFFF), shape)
                    .pointerInput(Unit) {
                        awaitEachGesture { awaitFirstDown(requireUnconsumed = false).consume() }
                    }
                    .padding(
                        start = if (compact) 8.dp else 6.dp,
                        end = if (compact) 8.dp else 6.dp,
                        top = 2.dp,
                        bottom = if (compact) 5.dp else 7.dp,
                    ),
            ) {
                // Dedicated top edge grab strip: long-press / drag ONLY here to reposition the keyboard
                // so individual keys (repeat Bksp/arrows, sticky modifiers) are never hijacked.
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(16.dp)
                        .then(panelDragModifier),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        modifier = Modifier
                            .width(34.dp)
                            .height(3.dp)
                            .clip(CircleShape)
                            .background(Color(0x40FFFFFF)),
                    )
                }
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(gap),
                ) {
                    (if (macHost) MacPcRows else PcRows).forEachIndexed { ri, row ->
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(if (ri == 0) 2.5.dp else 3.5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            row.forEach { k ->
                                PcKey(
                                    k = k,
                                    height = pcH,
                                    shift = shift,
                                    capsOn = capsOn,
                                    modStates = modStates,
                                    onToggleModifier = onToggleModifier,
                                    onModifierDown = onModifierDown,
                                    onModifierLongPress = onModifierLongPress,
                                    onModifierUp = onModifierUp,
                                    onToggleCaps = {
                                        capsOn = !capsOn
                                        currentOnKey(Scan.CAPS)
                                    },
                                    onKey = currentOnKey,
                                )
                            }
                            if (ri == 0) {
                                Box(
                                    modifier = Modifier
                                        .width(24.dp)
                                        .height(pcH)
                                        .clip(RoundedCornerShape(7.dp))
                                        .background(Color(0x2EFF453A))
                                        .border(0.5.dp, Color(0x4DFF453A), RoundedCornerShape(7.dp))
                                        .clickable { collapseKeyboard() },
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Text(
                                        text = "×",
                                        color = Color(0xFFFF857D),
                                        fontSize = 13.sp,
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3. P2.7 Clean Symmetric 12-Key Floating Shortcut Card (4×3 portrait, 6×2 landscape)
        if (kbTab == KbTab.Shortcuts) {
            val p27Items = remember {
                listOf(
                    ScItem("复制", "Copy", "Ctrl+C", mods = listOf(Scan.CTRL), scan = 0x2E),
                    ScItem("粘贴", "Paste", "Ctrl+V", mods = listOf(Scan.CTRL), scan = 0x2F),
                    ScItem("撤销", "Undo", "Ctrl+Z", mods = listOf(Scan.CTRL), scan = 0x2C),
                    ScItem("全选", "All", "Ctrl+A", mods = listOf(Scan.CTRL), scan = 0x1E),
                    ScItem("保存", "Save", "Ctrl+S", mods = listOf(Scan.CTRL), scan = 0x1F),
                    ScItem("切窗", "Switch", "Alt+Tab", mods = listOf(Scan.ALT), scan = Scan.TAB),
                    ScItem("桌面", "Desktop", "Win+D", mods = listOf(Scan.WIN), scan = 0x20),
                    ScItem("关窗", "Close", "Alt+F4", mods = listOf(Scan.ALT), scan = Scan.f(4)),
                    ScItem("任务管理", "Task Mgr", "Ctrl+Shift+Esc", mods = listOf(Scan.CTRL, Scan.SHIFT), scan = Scan.ESC),
                    ScItem("截图", "Snip", "Win+Shift+S", mods = listOf(Scan.WIN, Scan.SHIFT), scan = 0x1F),
                    ScItem("锁屏", "Lock", "Win+L", mods = listOf(Scan.WIN), scan = 0x26),
                    ScItem("安全界", "Security", "Ctrl+Alt+Del", mods = listOf(Scan.CTRL, Scan.ALT), scan = Scan.DELETE, danger = true),
                )
            }
            val cols = if (compact) 6 else 4
            val cardShape = RoundedCornerShape(22.dp)
            Column(
                modifier = Modifier
                    .widthIn(max = if (compact) 640.dp else 420.dp)
                    .fillMaxWidth()
                    .clip(cardShape)
                    .background(Color(0xEB16171C))
                    .border(0.75.dp, Color(0x29FFFFFF), cardShape)
                    .pointerInput(Unit) {
                        awaitEachGesture { awaitFirstDown(requireUnconsumed = false).consume() }
                    }
                    .padding(start = 10.dp, end = 10.dp, top = 8.dp, bottom = 10.dp),
                verticalArrangement = Arrangement.spacedBy(if (compact) 5.dp else 7.dp),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(panelDragModifier)
                        .padding(horizontal = 2.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = if (isZh) "常用快捷键" else "Shortcuts",
                        color = Color(0x94EBEBF5),
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Box(
                        modifier = Modifier
                            .width(28.dp)
                            .height(3.dp)
                            .clip(CircleShape)
                            .background(Color(0x38FFFFFF)),
                    )
                    Box(
                        modifier = Modifier
                            .size(24.dp)
                            .clip(CircleShape)
                            .background(Color(0x1AFFFFFF))
                            .clickable { collapseKeyboard() },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = "×",
                            color = Color(0xC7FFFFFF),
                            fontSize = 13.sp,
                            lineHeight = 13.sp,
                        )
                    }
                }
                p27Items.chunked(cols).forEach { rowItems ->
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(if (compact) 5.dp else 6.dp),
                    ) {
                        rowItems.forEach { item ->
                            val pillShape = RoundedCornerShape(if (compact) 10.dp else 12.dp)
                            Column(
                                modifier = Modifier
                                    .weight(1f)
                                    .heightIn(min = if (compact) 34.dp else 40.dp)
                                    .clip(pillShape)
                                    .background(if (item.danger) Color(0x24FF453A) else Color(0x14FFFFFF))
                                    .border(
                                        0.5.dp,
                                        if (item.danger) Color(0x52FF453A) else Color(0x1FFFFFFF),
                                        pillShape,
                                    )
                                    .clickable {
                                        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                        fireShortcut(item.mods, item.scan)
                                        onShowToast?.invoke(
                                            if (isZh) "已发送 ${item.subZh}（${item.labelZh}）"
                                            else "Sent ${item.subEn} (${item.labelEn})",
                                        )
                                    }
                                    .padding(horizontal = 4.dp, vertical = if (compact) 4.dp else 5.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
                            ) {
                                Text(
                                    text = if (isZh) item.labelZh else item.labelEn,
                                    color = if (item.danger) Color(0xFFFF6961) else Color.White,
                                    fontSize = 11.5.sp,
                                    lineHeight = 13.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    text = if (isZh) item.subZh else item.subEn,
                                    color = Color(0x85EBEBF5),
                                    fontSize = 9.sp,
                                    lineHeight = 10.sp,
                                    fontFamily = FontFamily.Monospace,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

/**
 * Full-round Apple Liquid Glass segmented control (`.mseg`), matching `android-p2.html`.
 */
@Composable
private fun GlassSegmentedControl(
    labels: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val haptics = LocalHapticFeedback.current
    val currentOnSelect by rememberUpdatedState(onSelect)
    val trackShape = RoundedCornerShape(999.dp)
    val thumbShape = RoundedCornerShape(999.dp)
    val thumbBrush = remember {
        Brush.verticalGradient(listOf(Color(0x42FFFFFF), Color(0x24FFFFFF)))
    }

    Row(
        modifier = modifier
            .height(34.dp)
            .clip(trackShape)
            .background(Color(0x13FFFFFF))
            .border(0.75.dp, Color(0x17FFFFFF), trackShape)
            .padding(3.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        labels.forEachIndexed { idx, label ->
            val selected = idx == selectedIndex
            val showDivider = idx < labels.lastIndex && !selected && idx + 1 != selectedIndex
            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(28.dp)
                    .clip(thumbShape)
                    .then(
                        if (selected) {
                            Modifier
                                .background(thumbBrush, thumbShape)
                                .border(0.75.dp, Color(0x38FFFFFF), thumbShape)
                        } else {
                            Modifier
                        },
                    )
                    .pointerInput(idx) {
                        awaitEachGesture {
                            awaitFirstDown(requireUnconsumed = false).consume()
                            val up = waitForUpOrCancellation()
                            if (up != null) {
                                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                currentOnSelect(idx)
                            }
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = label,
                    color = if (selected) Color.White else Color(0xADFFFFFF),
                    fontSize = 11.5.sp,
                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (showDivider) {
                Box(
                    modifier = Modifier
                        .width(0.75.dp)
                        .height(14.dp)
                        .background(Color(0x1FFFFFFF)),
                )
            }
        }
    }
}

@Composable
private fun CollapseChevronButton(
    contentDescription: String,
    onPress: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val currentOnPress by rememberUpdatedState(onPress)
    var pressed by remember { mutableStateOf(false) }

    Box(
        modifier = Modifier
            .size(32.dp)
            .clip(CircleShape)
            .background(if (pressed) Color(0x33FFFFFF) else Color(0x1AFFFFFF))
            .border(0.75.dp, Color(0x1EFFFFFF), CircleShape)
            .semantics { this.contentDescription = contentDescription }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    pressed = true
                    val up = waitForUpOrCancellation()
                    pressed = false
                    if (up != null) {
                        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                        currentOnPress()
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = Icons.Rounded.KeyboardArrowDown,
            contentDescription = null,
            tint = Color.White,
            modifier = Modifier.size(18.dp),
        )
    }
}

/**
 * Interactive horizontal cursor scrub pill (`◄ 光标滑轨 ►`).
 * Dragging left/right past a ~14dp step threshold fires real Left/Right arrow keys.
 */
@Composable
private fun CursorScrubPill(
    label: String,
    onStep: (dir: Int) -> Unit,
) {
    val density = LocalDensity.current
    val stepPx = with(density) { 14.dp.toPx() }
    val currentOnStep by rememberUpdatedState(onStep)
    var scrubbing by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(999.dp)

    Box(
        modifier = Modifier
            .height(28.dp)
            .clip(shape)
            .background(if (scrubbing) Color.White else Color(0x21FFFFFF))
            .border(
                width = 0.75.dp,
                color = if (scrubbing) Color.White else Color(0x33FFFFFF),
                shape = shape,
            )
            .pointerInput(stepPx) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    scrubbing = true
                    var anchorX = down.position.x
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) {
                                change.consume()
                                break
                            }
                            change.consume()
                            val dx = change.position.x - anchorX
                            if (abs(dx) >= stepPx) {
                                val dir = if (dx > 0f) 1 else -1
                                val steps = (abs(dx) / stepPx).toInt().coerceAtMost(8)
                                repeat(steps) { currentOnStep(dir) }
                                anchorX += dir * steps * stepPx
                            }
                        }
                    } finally {
                        scrubbing = false
                    }
                }
            }
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = if (scrubbing) Color(0xFF111111) else Color(0xE8FFFFFF),
            fontSize = 11.5.sp,
            fontWeight = if (scrubbing) FontWeight.SemiBold else FontWeight.Medium,
            letterSpacing = 0.3.sp,
            maxLines = 1,
            softWrap = false,
        )
    }
}

/** Pill button inside the horizontally scrollable top accessory bar (`.p2-ak`). */
@Composable
private fun AccPill(
    label: String,
    state: KeyBarModState,
    repeat: Boolean,
    onPress: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val currentOnPress by rememberUpdatedState(onPress)
    var pressed by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(999.dp)

    val bg = when {
        state == KeyBarModState.Locked -> Color.White
        state == KeyBarModState.Armed -> Color(0x42FFFFFF)
        pressed -> Color(0x38FFFFFF)
        else -> Color(0x17FFFFFF)
    }
    val borderColor = when {
        state == KeyBarModState.Locked -> Color.White
        state == KeyBarModState.Armed -> Color(0x66FFFFFF)
        else -> Color(0x1CFFFFFF)
    }
    val textColor = when {
        state == KeyBarModState.Locked -> Color(0xFF111111)
        state == KeyBarModState.Armed -> Color.White
        else -> Color(0xE0FFFFFF)
    }

    Box(
        modifier = Modifier
            .height(28.dp)
            .clip(shape)
            .background(bg)
            .border(0.75.dp, borderColor, shape)
            .pointerInput(repeat) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    pressed = true
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    currentOnPress()
                    var job: Job? = null
                    if (repeat) {
                        job = scope.launch {
                            delay(400L)
                            while (true) {
                                currentOnPress()
                                delay(45L)
                            }
                        }
                    }
                    waitForUpOrCancellation()
                    job?.cancel()
                    pressed = false
                }
            }
            .padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = textColor,
            fontSize = 11.5.sp,
            fontWeight = when (state) {
                KeyBarModState.Locked -> FontWeight.Bold
                KeyBarModState.Armed -> FontWeight.SemiBold
                KeyBarModState.Off -> FontWeight.Medium
            },
            maxLines = 1,
            softWrap = false,
        )
    }
}

/** 4-category shortcut panel (`常用编辑 | 窗口系统 | 开发终端 | F键&数字`). */
@Composable
private fun ShortcutsPanel(
    isZh: Boolean,
    compact: Boolean,
    selectedCategory: ScCategory,
    onSelectCategory: (ScCategory) -> Unit,
    onFireShortcut: (mods: List<Int>, scan: Int) -> Unit,
    onKey: (Int) -> Unit,
) {
    val items = when (selectedCategory) {
        ScCategory.Edit -> ScEditItems
        ScCategory.Sys -> ScSysItems
        ScCategory.Dev -> ScDevItems
        ScCategory.Num -> ScNumItems
    }
    val keyMinH = if (compact) 36.dp else 42.dp

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(Color(0xF5121317))
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        GlassSegmentedControl(
            labels = if (isZh) {
                listOf("常用编辑", "窗口系统", "开发终端", "F键&数字")
            } else {
                listOf("Edit", "System", "Dev", "F & Num")
            },
            selectedIndex = selectedCategory.ordinal,
            onSelect = { idx -> onSelectCategory(ScCategory.entries[idx]) },
            modifier = Modifier.fillMaxWidth(),
        )

        if (selectedCategory == ScCategory.Num) {
            // 2 x 6 F1-F12 strip at top
            Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                listOf(1..6, 7..12).forEach { range ->
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        range.forEach { n ->
                            FnStripKey(
                                label = "F$n",
                                modifier = Modifier.weight(1f),
                                onPress = { onKey(Scan.f(n)) },
                            )
                        }
                    }
                }
            }
        }

        // 4-column grid
        items.chunked(4).forEach { rowItems ->
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                rowItems.forEach { item ->
                    val primary = if (isZh) item.labelZh else item.labelEn
                    val secondary = if (isZh) item.subZh else item.subEn
                    ShortcutGridKey(
                        label = primary,
                        sub = secondary.takeIf { it.isNotEmpty() && it != primary },
                        danger = item.danger,
                        repeat = item.repeat,
                        minHeight = keyMinH,
                        modifier = Modifier.weight(1f),
                        onPress = { onFireShortcut(item.mods, item.scan) },
                    )
                }
            }
        }
    }
}

@Composable
private fun FnStripKey(
    label: String,
    modifier: Modifier,
    onPress: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val currentOnPress by rememberUpdatedState(onPress)
    var pressed by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(8.dp)

    Box(
        modifier = modifier
            .height(28.dp)
            .clip(shape)
            .background(if (pressed) Color(0x38FFFFFF) else Color(0x14FFFFFF))
            .border(0.75.dp, Color(0x1AFFFFFF), shape)
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    pressed = true
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    currentOnPress()
                    waitForUpOrCancellation()
                    pressed = false
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = Color.White,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun ShortcutGridKey(
    label: String,
    sub: String?,
    danger: Boolean,
    repeat: Boolean,
    minHeight: Dp,
    modifier: Modifier,
    onPress: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val currentOnPress by rememberUpdatedState(onPress)
    var pressed by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(11.dp)

    val bg = when {
        danger && pressed -> Color(0x3DFF453A)
        danger -> Color(0x1FFF453A)
        pressed -> Color(0x38FFFFFF)
        else -> Color(0x14FFFFFF)
    }
    val borderColor = if (danger) Color(0x40FF453A) else Color(0x1AFFFFFF)
    val titleColor = if (danger) Color(0xFFFF6961) else Color.White

    Box(
        modifier = modifier
            .heightIn(min = minHeight)
            .clip(shape)
            .background(bg)
            .border(0.75.dp, borderColor, shape)
            .pointerInput(repeat) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    pressed = true
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    currentOnPress()
                    var job: Job? = null
                    if (repeat) {
                        job = scope.launch {
                            delay(400L)
                            while (true) {
                                currentOnPress()
                                delay(45L)
                            }
                        }
                    }
                    waitForUpOrCancellation()
                    job?.cancel()
                    pressed = false
                }
            }
            .padding(horizontal = 4.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = label,
                color = titleColor,
                fontSize = 11.5.sp,
                fontWeight = FontWeight.SemiBold,
                lineHeight = 13.sp,
                maxLines = 1,
                softWrap = false,
                overflow = TextOverflow.Ellipsis,
            )
            if (sub != null) {
                Text(
                    text = sub,
                    color = Color(0x85EBEBF5),
                    fontSize = 9.5.sp,
                    fontFamily = FontFamily.Monospace,
                    lineHeight = 10.sp,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun RowScope.PcKey(
    k: K,
    height: Dp,
    shift: Boolean,
    capsOn: Boolean,
    modStates: Map<Int, KeyBarModState>,
    onToggleModifier: (Int) -> Unit,
    onModifierDown: ((Int) -> Long)?,
    onModifierLongPress: ((Int, Long) -> Boolean)?,
    onModifierUp: ((Int, Boolean, Long) -> Unit)?,
    onToggleCaps: () -> Unit,
    onKey: (Int) -> Unit,
) {
    val st = when {
        k.mod -> modStates[k.scan] ?: KeyBarModState.Off
        k.caps && capsOn -> KeyBarModState.Armed
        else -> KeyBarModState.Off
    }
    val useShiftLabel = if (k.isLetter) (shift xor capsOn) else shift
    val label = if (useShiftLabel && k.shiftLabel != null) k.shiftLabel else k.label
    if (k.mod && onModifierDown != null && onModifierLongPress != null && onModifierUp != null) {
        ModifierKeyCap(
            label = label,
            height = height,
            highlight = st,
            modifier = Modifier.weight(k.w),
            onDown = { onModifierDown(k.scan) },
            onLongPress = { gesture -> onModifierLongPress(k.scan, gesture) },
            onUp = { canceled, gesture -> onModifierUp(k.scan, canceled, gesture) },
        )
    } else {
        KeyCap(label, height, st, k.repeat, Modifier.weight(k.w)) {
            when {
                k.mod -> onToggleModifier(k.scan)
                k.caps -> onToggleCaps()
                else -> onKey(k.scan)
            }
        }
    }
}

/**
 * Modifier key cap (Shift / Ctrl / Alt / Win) supporting:
 * - Short tap (< 350ms): one-shot toggle (or Win Start Menu tap)
 * - Long press (350ms): haptic buzz + sticky lock
 * - Hold + companion key/click: live two-handed chord, released on lift
 */
@Composable
private fun ModifierKeyCap(
    label: String,
    height: Dp,
    highlight: KeyBarModState,
    modifier: Modifier,
    onDown: () -> Long,
    onLongPress: (gesture: Long) -> Boolean,
    onUp: (canceled: Boolean, gesture: Long) -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val currentOnDown by rememberUpdatedState(onDown)
    val currentOnLongPress by rememberUpdatedState(onLongPress)
    val currentOnUp by rememberUpdatedState(onUp)
    var pressed by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(7.dp)
    val bg = when {
        highlight == KeyBarModState.Locked -> Color.White
        highlight == KeyBarModState.Armed -> Color(0x47FFFFFF)
        pressed -> Color(0x3DFFFFFF)
        else -> Color(0x1AFFFFFF)
    }
    val borderColor = when {
        highlight == KeyBarModState.Locked -> Color.White
        highlight == KeyBarModState.Armed || pressed -> Color(0x66FFFFFF)
        else -> Color(0x1AFFFFFF)
    }
    val keyFontSp = when {
        height < 30.dp -> if (label.length >= 3) 8.5.sp else 10.sp
        label.length >= 3 -> 9.5.sp
        label.length == 2 -> 10.5.sp
        else -> 12.sp
    }
    Box(
        modifier = modifier
            .height(height)
            .clip(shape)
            .background(bg)
            .border(0.5.dp, borderColor, shape)
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    pressed = true
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    val gesture = currentOnDown()
                    val longPressJob = scope.launch {
                        delay(MODIFIER_LONG_PRESS_MS)
                        if (currentOnLongPress(gesture)) {
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        }
                    }
                    val up = try {
                        waitForUpOrCancellation()
                    } finally {
                        longPressJob.cancel()
                        pressed = false
                    }
                    currentOnUp(up == null, gesture)
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = if (highlight == KeyBarModState.Locked) Color(0xFF111111) else Color.White,
            fontSize = keyFontSp,
            fontWeight = if (highlight != KeyBarModState.Off) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            softWrap = false,
        )
    }
}

/**
 * A key that fires on press like a real keyboard and repeats while held when `repeat` is set.
 * It never takes input focus, so it does not disturb the phone keyboard.
 */
@Composable
private fun KeyCap(
    label: String,
    height: Dp,
    highlight: KeyBarModState,
    repeat: Boolean,
    modifier: Modifier,
    onPress: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val currentOnPress by rememberUpdatedState(onPress)
    var pressed by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(7.dp)
    val bg = when {
        highlight == KeyBarModState.Locked -> Color.White
        highlight == KeyBarModState.Armed -> Color(0x47FFFFFF)
        pressed -> Color(0x3DFFFFFF)
        else -> Color(0x1AFFFFFF)
    }
    val borderColor = when (highlight) {
        KeyBarModState.Locked -> Color.White
        KeyBarModState.Armed -> Color(0x66FFFFFF)
        KeyBarModState.Off -> Color(0x1AFFFFFF)
    }
    val keyFontSp = when {
        height < 30.dp -> if (label.length >= 3) 8.5.sp else 10.sp
        label.length >= 3 -> 9.5.sp
        label.length == 2 -> 10.5.sp
        else -> 12.sp
    }
    Box(
        modifier = modifier
            .height(height)
            .clip(shape)
            .background(bg)
            .border(0.5.dp, borderColor, shape)
            .pointerInput(repeat) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    pressed = true
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    currentOnPress()
                    var job: Job? = null
                    if (repeat) {
                        job = scope.launch {
                            delay(400L)
                            while (true) {
                                currentOnPress()
                                delay(45L)
                            }
                        }
                    }
                    waitForUpOrCancellation()
                    job?.cancel()
                    pressed = false
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = if (highlight == KeyBarModState.Locked) Color(0xFF111111) else Color.White,
            fontSize = keyFontSp,
            fontWeight = if (highlight != KeyBarModState.Off) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            softWrap = false,
        )
    }
}
