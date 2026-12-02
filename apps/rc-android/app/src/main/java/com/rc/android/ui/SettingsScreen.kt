package com.rc.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rc.android.model.NetworkCheckItem
import com.rc.android.model.NetworkCheckLevel
import com.rc.android.model.NetworkCheckPhase
import com.rc.android.model.OwnRelay
import com.rc.android.update.UpdatePhase
import kotlinx.coroutines.delay

@Composable
fun SettingsScreen(
    customName: String,
    modelName: String,
    maxNameLen: Int,
    onSetName: (String) -> Unit,
    ownRelays: List<OwnRelay>,
    onSetPrimaryRelay: (String) -> Unit,
    networkCheck: NetworkCheckPhase,
    onRunNetworkCheck: () -> Unit,
    onCopyNetworkReport: () -> Unit,
    version: String,
    update: UpdatePhase,
    onCheckUpdate: () -> Unit,
    onUpdateNow: () -> Unit,
    onRetryUpdate: () -> Unit,
    onInstall: () -> Unit,
    onBack: () -> Unit,
) {
    val c = RcThemeColors.current
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(c.bg),
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .widthIn(max = 640.dp)
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(52.dp)
                    .padding(start = 6.dp, end = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                NavBackButton(onClick = onBack)
                Text(
                    text = "设置",
                    color = c.label,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(start = 2.dp),
                )
            }

            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                SectionHead("本机")
                SettingsGroup {
                    NameRow(customName, modelName, maxNameLen, onSetName)
                }
                Footnote("电脑上看到的这台手机的名称，留空则使用手机型号")

                if (ownRelays.isNotEmpty()) {
                    Spacer(Modifier.height(22.dp))
                    SectionHead("首选中转")
                    SettingsGroup {
                        val none = ownRelays.none { it.primary }
                        ChoiceRow("不设首选（自动）", selected = none) { if (!none) onSetPrimaryRelay("") }
                        ownRelays.forEach { r ->
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(start = 16.dp)
                                    .height(0.5.dp)
                                    .background(RcThemeColors.current.separator),
                            )
                            ChoiceRow(r.host, selected = r.primary) { if (!r.primary) onSetPrimaryRelay(r.url) }
                        }
                    }
                    Footnote(
                        if (ownRelays.any { it.primary }) "走中转时固定走首选；它不可用时自动换到别的中转，恢复后再换回"
                        else "每次连接自动选最快的自建中转，变慢时中途换",
                    )
                }

                Spacer(Modifier.height(22.dp))
                SectionHead("网络")
                SettingsGroup {
                    NetworkCheckGroup(
                        phase = networkCheck,
                        onRun = onRunNetworkCheck,
                        onCopy = onCopyNetworkReport,
                    )
                }
                Footnote("仅作只读检测，不会修改手机网络设置；连不上或延迟高时可复制报告排查")

                Spacer(Modifier.height(22.dp))
                SectionHead("关于")
                SettingsGroup {
                    AboutRow(version, update, onCheckUpdate, onUpdateNow, onRetryUpdate, onInstall)
                }
                Spacer(Modifier.height(24.dp))
            }
        }
    }
}

@Composable
private fun SectionHead(text: String) {
    Text(
        text = text,
        color = RcThemeColors.current.label2,
        fontSize = 13.sp,
        fontWeight = FontWeight.Medium,
        modifier = Modifier.padding(start = 16.dp, bottom = 7.dp),
    )
}

@Composable
private fun Footnote(text: String) {
    Text(
        text = text,
        color = RcThemeColors.current.label3,
        fontSize = 12.5.sp,
        lineHeight = 17.sp,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 7.dp),
    )
}

@Composable
private fun SettingsGroup(content: @Composable () -> Unit) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(RcThemeColors.current.bgGrouped),
    ) {
        content()
    }
}

@Composable
private fun NameRow(customName: String, modelName: String, maxLen: Int, onSetName: (String) -> Unit) {
    val c = RcThemeColors.current
    val focus = LocalFocusManager.current
    var text by remember(customName) { mutableStateOf(customName) }
    var focused by remember { mutableStateOf(false) }
    var savedTick by remember { mutableIntStateOf(0) }
    var showSaved by remember { mutableStateOf(false) }

    LaunchedEffect(savedTick) {
        if (savedTick == 0) return@LaunchedEffect
        showSaved = true
        delay(1_500L)
        showSaved = false
    }

    fun commit() {
        val cleaned = text.trim()
        val effective = if (cleaned == modelName) "" else cleaned
        if (effective != customName) {
            onSetName(cleaned)
            savedTick++
        }
        text = effective
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text = "设备名称", color = c.label, fontSize = 16.sp)
        Spacer(Modifier.width(12.dp))
        AnimatedVisibility(visible = showSaved, enter = fadeIn(tween(120)), exit = fadeOut(tween(300))) {
            Text(text = "✓ 已保存", color = c.green, fontSize = 12.5.sp, modifier = Modifier.padding(end = 8.dp))
        }
        Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            if (text.isEmpty() && !focused) {
                Text(
                    text = modelName,
                    color = c.label2,
                    fontSize = 16.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    textAlign = TextAlign.End,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            BasicTextField(
                value = text,
                onValueChange = { v -> text = v.replace("\n", "").take(maxLen) },
                singleLine = true,
                textStyle = TextStyle(color = c.label, fontSize = 16.sp, textAlign = TextAlign.End),
                cursorBrush = SolidColor(c.accent),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
                modifier = Modifier
                    .fillMaxWidth()
                    .onFocusChanged { st ->
                        if (focused && !st.isFocused) commit()
                        focused = st.isFocused
                    },
            )
        }
    }
}

@Composable
private fun ChoiceRow(text: String, selected: Boolean, onClick: () -> Unit) {
    val c = RcThemeColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .liquidPress(pressedScale = 0.98f, onClick = onClick)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = text,
            color = c.label,
            fontSize = 16.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (selected) Text(text = "✓", color = c.accent, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun NetworkCheckGroup(
    phase: NetworkCheckPhase,
    onRun: () -> Unit,
    onCopy: () -> Unit,
) {
    val c = RcThemeColors.current
    var collapsed by remember { mutableStateOf(false) }
    LaunchedEffect(phase) {
        if (phase is NetworkCheckPhase.Running) {
            collapsed = false
        }
    }
    val hasItems = phase is NetworkCheckPhase.Done && phase.report.checks.isNotEmpty()
    val desc = when (phase) {
        NetworkCheckPhase.Idle -> "检测当前网络、IPv6、NAT 与中转连通性"
        NetworkCheckPhase.Running -> "正在检测，约 3~5 秒…"
        is NetworkCheckPhase.Done -> {
            val sec = "%.1f".format(phase.report.elapsedMs / 1000.0)
            "${phase.report.summary} · ${sec}s"
        }
        is NetworkCheckPhase.Failed -> "检测失败：${phase.message}"
    }
    val descColor = when (phase) {
        is NetworkCheckPhase.Failed -> c.red
        is NetworkCheckPhase.Done -> levelColor(phase.report.level, c, neutral = c.label2)
        else -> c.label2
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (hasItems) Modifier.clickable { collapsed = !collapsed } else Modifier,
            )
            .heightIn(min = 64.dp)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(text = "网络检测", color = c.label, fontSize = 16.sp)
            Text(
                text = desc,
                color = descColor,
                fontSize = 12.5.sp,
                lineHeight = 17.sp,
            )
        }
        Spacer(Modifier.width(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            when (phase) {
                NetworkCheckPhase.Idle -> PillButton("开始检测", onClick = onRun)
                NetworkCheckPhase.Running -> PillButton("检测中…", enabled = false, onClick = {})
                is NetworkCheckPhase.Done -> {
                    if (hasItems) {
                        PillButton(if (collapsed) "展开 ▾" else "收起 ▴", onClick = { collapsed = !collapsed })
                    }
                    PillButton("重测", onClick = onRun)
                }
                is NetworkCheckPhase.Failed -> PillButton("重试", onClick = onRun)
            }
        }
    }

    AnimatedVisibility(
        visible = hasItems && !collapsed,
        enter = expandVertically(animationSpec = tween(200)) + fadeIn(animationSpec = tween(160)),
        exit = shrinkVertically(animationSpec = tween(180)) + fadeOut(animationSpec = tween(120)),
    ) {
        val checks = (phase as? NetworkCheckPhase.Done)?.report?.checks.orEmpty()
        Column(modifier = Modifier.fillMaxWidth()) {
            checks.forEach { item ->
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = 16.dp)
                        .height(0.5.dp)
                        .background(c.separator),
                )
                NetworkCheckItemRow(item)
            }
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 16.dp)
                    .height(0.5.dp)
                    .background(c.separator),
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                PillButton("复制诊断报告", onClick = onCopy)
            }
        }
    }
}

@Composable
private fun NetworkCheckItemRow(item: NetworkCheckItem) {
    val c = RcThemeColors.current
    val dotColor = levelColor(item.level, c, neutral = c.accent)
    val valColor = levelColor(item.level, c, neutral = c.label2)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 11.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .size(7.dp)
                    .clip(CircleShape)
                    .background(dotColor),
            )
            Spacer(Modifier.width(9.dp))
            Text(
                text = item.title,
                color = c.label,
                fontSize = 14.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Spacer(Modifier.width(8.dp))
            Text(
                text = item.value,
                color = valColor,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )
        }
        if (item.detail.isNotEmpty()) {
            Text(
                text = item.detail,
                color = c.label2,
                fontSize = 12.5.sp,
                lineHeight = 17.sp,
                modifier = Modifier.padding(start = 16.dp, top = 3.dp),
            )
        }
    }
}

private fun levelColor(level: NetworkCheckLevel, c: RcColorPalette, neutral: Color): Color =
    when (level) {
        NetworkCheckLevel.Ok -> c.green
        NetworkCheckLevel.Info -> neutral
        NetworkCheckLevel.Warn -> c.warn
        NetworkCheckLevel.Error -> c.red
    }

@Composable
private fun AboutRow(
    version: String,
    phase: UpdatePhase,
    onCheck: () -> Unit,
    onUpdateNow: () -> Unit,
    onRetry: () -> Unit,
    onInstall: () -> Unit,
) {
    val c = RcThemeColors.current
    val desc = when (phase) {
        UpdatePhase.Idle -> "手动检查，不会主动打扰"
        UpdatePhase.Checking -> "正在检查更新…"
        UpdatePhase.UpToDate -> "已是最新版本"
        is UpdatePhase.Available -> {
            val note = phase.m.notes.lineSequence().firstOrNull()?.trim().orEmpty()
            if (note.isEmpty()) "发现新版本 v${phase.m.version}" else "发现新版本 v${phase.m.version} · $note"
        }
        is UpdatePhase.Downloading -> {
            val mb = { b: Long -> "%.1f".format(b / 1e6) }
            if (phase.total > 0) {
                val pct = (phase.done * 100 / phase.total).coerceIn(0, 100)
                "正在下载 v${phase.m.version} · $pct%（${mb(phase.done)} / ${mb(phase.total)} MB）"
            } else {
                "正在下载 v${phase.m.version}（${mb(phase.done)} MB）…"
            }
        }
        is UpdatePhase.Ready -> "v${phase.m.version} 已下载"
        is UpdatePhase.Failed -> "更新失败：${phase.message}"
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 64.dp)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(text = "Remote Control v$version", color = c.label, fontSize = 16.sp)
            Text(
                text = desc,
                color = if (phase is UpdatePhase.Failed) c.red else c.label2,
                fontSize = 12.5.sp,
                lineHeight = 17.sp,
            )
        }
        Spacer(Modifier.width(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            when (phase) {
                UpdatePhase.Idle -> PillButton("检查更新", onClick = onCheck)
                UpdatePhase.Checking -> PillButton("检查中…", enabled = false, onClick = {})
                UpdatePhase.UpToDate -> PillButton("再次检查", onClick = onCheck)
                is UpdatePhase.Available -> PillButton("立即更新", primary = true, onClick = onUpdateNow)
                is UpdatePhase.Downloading -> PillButton("更新中…", enabled = false, onClick = {})
                is UpdatePhase.Ready -> PillButton("安装", primary = true, onClick = onInstall)
                is UpdatePhase.Failed -> PillButton("重试", onClick = onRetry)
            }
        }
    }
}

@Composable
private fun PillButton(text: String, primary: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val c = RcThemeColors.current
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(if (primary) c.accent else c.bgField)
            .liquidPress(enabled = enabled, pressedScale = 0.94f, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 7.dp),
    ) {
        Text(
            text = text,
            color = when {
                primary -> Color.White
                enabled -> c.label
                else -> c.label3
            },
            fontSize = 13.5.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
        )
    }
}
