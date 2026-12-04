package com.rc.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rc.android.model.MAX_VIRTUAL_DISPLAYS
import com.rc.android.model.MonitorInfo
import com.rc.android.model.PhoneDisplaySpec
import com.rc.android.model.VDRIVER_FAILED
import com.rc.android.model.VDRIVER_INSTALLED
import com.rc.android.model.VDRIVER_INSTALLING
import com.rc.android.model.VdisplayPref
import com.rc.android.model.vdisplaySpecValid

private val ResPresets = listOf(
    1920 to 1080,
    2560 to 1440,
    2560 to 1600,
    3440 to 1440,
    3840 to 2160,
)

private val HzPresets = listOf(60, 90, 120, 144, 165, 240)

@Composable
fun NoDisplayHintContent(
    vdriverStatus: Int,
    vdriverError: String,
    compact: Boolean = false,
    onInstallDriver: () -> Unit,
    onOpenCreate: () -> Unit,
) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(if (compact) 8.dp else 12.dp),
        modifier = Modifier.padding(horizontal = 20.dp),
    ) {
        Icon(
            imageVector = Icons.Rounded.DesktopWindows,
            contentDescription = null,
            tint = Color(0xCCFFFFFF),
            modifier = Modifier.size(if (compact) 26.dp else 34.dp),
        )
        when (vdriverStatus) {
            VDRIVER_INSTALLING -> {
                Text(
                    text = s.vdInstallingDriver,
                    color = Color.White,
                    fontSize = if (compact) 13.sp else 14.5.sp,
                    fontWeight = FontWeight.Medium,
                )
                Text(
                    text = if (s.isEn) "You can create a virtual display once installed" else "安装完成后可立即新建虚拟屏",
                    color = Color(0x99FFFFFF),
                    fontSize = 12.sp,
                )
            }
            VDRIVER_FAILED -> {
                Text(
                    text = if (vdriverError.isNotEmpty()) {
                        if (s.isEn) "${s.vdDriverFailed}: $vdriverError" else "${s.vdDriverFailed}：$vdriverError"
                    } else {
                        s.vdDriverFailed
                    },
                    color = c.red,
                    fontSize = if (compact) 12.5.sp else 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                GlassPillActionButton(
                    label = if (s.isEn) "Retry Install" else "重试安装",
                    accent = true,
                    onClick = onInstallDriver,
                )
            }
            VDRIVER_INSTALLED -> {
                Text(
                    text = s.vdNoDisplayTitle,
                    color = Color.White,
                    fontSize = if (compact) 13.sp else 15.sp,
                    fontWeight = FontWeight.Medium,
                )
                GlassPillActionButton(
                    label = s.createVirtualDisplay,
                    accent = true,
                    onClick = onOpenCreate,
                )
            }
            else -> {
                Text(
                    text = s.vdNoDriverTitle,
                    color = Color.White,
                    fontSize = if (compact) 12.5.sp else 14.5.sp,
                    fontWeight = FontWeight.Medium,
                )
                GlassPillActionButton(
                    label = s.vdInstallDriverBtn,
                    accent = true,
                    onClick = onInstallDriver,
                )
            }
        }
    }
}

@Composable
private fun GlassPillActionButton(
    label: String,
    accent: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .alpha(if (enabled) 1f else 0.45f)
            .clip(RoundedCornerShape(999.dp))
            .background(if (accent) RcInk.accent else Color(0x30FFFFFF))
            .border(
                width = 0.6.dp,
                color = if (accent) Color(0x55FFFFFF) else Color(0x33FFFFFF),
                shape = RoundedCornerShape(999.dp),
            )
            .liquidPress(enabled = enabled, pressedScale = 0.94f, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = if (accent) RcInk.onAccent else Color.White,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
        )
    }
}

@Composable
fun CreateVirtualDisplayOverlay(
    visible: Boolean,
    forNoDisplay: Boolean,
    vdriverStatus: Int,
    vdriverError: String,
    virtualCount: Int,
    phoneSpec: PhoneDisplaySpec,
    pref: VdisplayPref,
    onDismiss: () -> Unit,
    onInstallDriver: () -> Unit,
    onCreate: (autoMode: Boolean, width: Int, height: Int, hz: Int) -> Unit,
) {
    AnimatedVisibility(
        visible = visible,
        enter = fadeIn(tween(150)) + scaleIn(initialScale = 0.94f),
        exit = fadeOut(tween(120)) + scaleOut(targetScale = 0.95f),
    ) {
        val c = RcThemeColors.current
        val s = RcL10n.current
        var autoMode by remember(visible, pref.autoMode) { mutableStateOf(pref.autoMode) }
        var widthText by remember(visible, pref.customW) {
            mutableStateOf(pref.customW.coerceIn(640, 3840).toString())
        }
        var heightText by remember(visible, pref.customH) {
            mutableStateOf(pref.customH.coerceIn(480, 2160).toString())
        }
        var hzText by remember(visible, pref.customHz) {
            mutableStateOf(pref.customHz.coerceIn(60, 240).toString())
        }

        LaunchedEffect(visible, pref.autoMode, pref.customW, pref.customH, pref.customHz) {
            if (visible) {
                autoMode = pref.autoMode
                widthText = pref.customW.toString()
                heightText = pref.customH.toString()
                hzText = pref.customHz.toString()
            }
        }

        val parsedW = widthText.toIntOrNull()
        val parsedH = heightText.toIntOrNull()
        val parsedHz = hzText.toIntOrNull()
        val customValid = parsedW != null && parsedH != null && parsedHz != null &&
            vdisplaySpecValid(parsedW, parsedH, parsedHz)
        val atLimit = virtualCount >= MAX_VIRTUAL_DISPLAYS

        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color(0x88000000))
                .imePadding()
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = onDismiss,
                )
                .padding(horizontal = 20.dp, vertical = 24.dp),
            contentAlignment = Alignment.Center,
        ) {
            FloatingGlass(
                cornerRadius = 22.dp,
                darkOverlay = true,
                elevation = 24.dp,
                modifier = Modifier
                    .widthIn(max = 380.dp)
                    .fillMaxWidth()
                    .heightIn(max = 540.dp)
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = {},
                    ),
            ) {
                Column(
                    modifier = Modifier
                        .background(Color(0xAD141418))
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 18.dp, vertical = 18.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = if (forNoDisplay) s.vdNoDisplayTitle else s.vdModalTitle,
                                color = RcInk.primary,
                                fontSize = 17.sp,
                                fontWeight = FontWeight.SemiBold,
                            )
                            if (forNoDisplay) {
                                Text(
                                    text = if (s.isEn) "Create a virtual display to start controlling" else "新建一块虚拟屏即可开始控制",
                                    color = RcInk.secondary,
                                    fontSize = 12.5.sp,
                                    modifier = Modifier.padding(top = 2.dp),
                                )
                            }
                        }
                        Box(
                            modifier = Modifier
                                .size(30.dp)
                                .clip(CircleShape)
                                .background(Color(0x1EFFFFFF))
                                .liquidPress(pressedScale = 0.9f, onClick = onDismiss),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Close,
                                contentDescription = s.close,
                                tint = RcInk.secondary,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                    }

                    if (vdriverStatus != VDRIVER_INSTALLED) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(14.dp))
                                .background(Color(0x18FFFFFF))
                                .padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            when (vdriverStatus) {
                                VDRIVER_INSTALLING -> {
                                    Text(
                                        text = s.vdInstallingDriver,
                                        color = RcInk.primary,
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                    )
                                    Text(
                                        text = if (s.isEn) "Administrator permission is required, please wait" else "安装需要管理员权限，请稍候",
                                        color = RcInk.secondary,
                                        fontSize = 12.sp,
                                    )
                                }
                                VDRIVER_FAILED -> {
                                    Text(
                                        text = if (vdriverError.isNotEmpty()) {
                                            if (s.isEn) "${s.vdDriverFailed}: $vdriverError" else "${s.vdDriverFailed}：$vdriverError"
                                        } else {
                                            s.vdDriverFailed
                                        },
                                        color = c.red,
                                        fontSize = 13.sp,
                                    )
                                    GlassPillActionButton(
                                        label = if (s.isEn) "Retry Install" else "重试安装",
                                        accent = true,
                                        onClick = onInstallDriver,
                                    )
                                }
                                else -> {
                                    Text(
                                        text = if (s.isEn) "Virtual display driver is not installed on host. Install remotely?" else "对方尚未安装虚拟屏驱动，是否远程安装？",
                                        color = RcInk.primary,
                                        fontSize = 13.5.sp,
                                    )
                                    GlassPillActionButton(
                                        label = s.vdInstallDriverBtn,
                                        accent = true,
                                        onClick = onInstallDriver,
                                    )
                                }
                            }
                        }
                    } else {
                        // 自动 / 自定义 toggle
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(11.dp))
                                .background(RcInk.fill)
                                .padding(3.dp),
                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            ModeSegmentChip(
                                label = s.vdModeAuto,
                                selected = autoMode,
                                modifier = Modifier.weight(1f),
                                onClick = { autoMode = true },
                            )
                            ModeSegmentChip(
                                label = s.vdModeCustom,
                                selected = !autoMode,
                                modifier = Modifier.weight(1f),
                                onClick = { autoMode = false },
                            )
                        }

                        if (autoMode) {
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(Color(0x16FFFFFF))
                                    .padding(horizontal = 14.dp, vertical = 12.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                Text(
                                    text = if (s.isEn) "Matched to this device's landscape display" else "按本机横屏规格自动匹配",
                                    color = RcInk.primary,
                                    fontSize = 13.5.sp,
                                    fontWeight = FontWeight.Medium,
                                )
                                Text(
                                    text = "${phoneSpec.width} × ${phoneSpec.height} · ${phoneSpec.hz} Hz",
                                    color = RcInk.secondary,
                                    fontSize = 13.sp,
                                    style = TextStyle(fontFeatureSettings = "tnum"),
                                )
                            }
                        } else {
                            Text(
                                text = s.fsResolution,
                                color = RcInk.secondary,
                                fontSize = 12.sp,
                            )
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .horizontalScroll(rememberScrollState()),
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                ResPresets.forEach { (pw, ph) ->
                                    val sel = parsedW == pw && parsedH == ph
                                    PresetChip(
                                        label = "$pw×$ph",
                                        selected = sel,
                                        onClick = {
                                            widthText = pw.toString()
                                            heightText = ph.toString()
                                        },
                                    )
                                }
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                NumericSpecField(
                                    label = if (s.isEn) "W" else "宽",
                                    value = widthText,
                                    onValueChange = { widthText = it.filter(Char::isDigit).take(4) },
                                    modifier = Modifier.weight(1f),
                                )
                                Text("×", color = RcInk.secondary, fontSize = 14.sp)
                                NumericSpecField(
                                    label = if (s.isEn) "H" else "高",
                                    value = heightText,
                                    onValueChange = { heightText = it.filter(Char::isDigit).take(4) },
                                    modifier = Modifier.weight(1f),
                                )
                            }

                            Text(
                                text = if (s.isEn) "Refresh Rate (Hz)" else "刷新率 (Hz)",
                                color = RcInk.secondary,
                                fontSize = 12.sp,
                            )
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .horizontalScroll(rememberScrollState()),
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                HzPresets.forEach { hz ->
                                    PresetChip(
                                        label = "${hz}Hz",
                                        selected = parsedHz == hz,
                                        onClick = { hzText = hz.toString() },
                                    )
                                }
                            }
                            NumericSpecField(
                                label = if (s.isEn) "Refresh Rate" else "刷新率",
                                value = hzText,
                                onValueChange = { hzText = it.filter(Char::isDigit).take(3) },
                                modifier = Modifier.fillMaxWidth(),
                            )

                            if (!customValid) {
                                Text(
                                    text = if (s.isEn) {
                                        "Long side 1280–3840, short side 720–2160 (either orientation), 60–240 Hz"
                                    } else {
                                        "长边 1280–3840，短边 720–2160（横竖都行），刷新率 60–240 Hz"
                                    },
                                    color = c.warn,
                                    fontSize = 11.5.sp,
                                )
                            }
                        }

                        if (atLimit) {
                            Text(
                                text = if (s.isEn) {
                                    "Virtual display limit reached (max $MAX_VIRTUAL_DISPLAYS)"
                                } else {
                                    "虚拟屏已达上限（最多 $MAX_VIRTUAL_DISPLAYS 块）"
                                },
                                color = c.warn,
                                fontSize = 12.sp,
                            )
                        }

                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(top = 4.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .height(38.dp)
                                    .clip(RoundedCornerShape(11.dp))
                                    .background(Color(0x1EFFFFFF))
                                    .liquidPress(pressedScale = 0.96f, onClick = onDismiss),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    text = s.cancel,
                                    color = RcInk.primary,
                                    fontSize = 14.sp,
                                    fontWeight = FontWeight.Medium,
                                )
                            }

                            val canCreate = !atLimit && (autoMode || customValid)
                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .height(38.dp)
                                    .alpha(if (canCreate) 1f else 0.45f)
                                    .clip(RoundedCornerShape(11.dp))
                                    .background(RcInk.accent)
                                    .liquidPress(enabled = canCreate, pressedScale = 0.96f) {
                                        if (autoMode) {
                                            onCreate(true, phoneSpec.width, phoneSpec.height, phoneSpec.hz)
                                        } else {
                                            val w = ((parsedW ?: 1920).coerceIn(640, 3840)) and 1.inv()
                                            val h = ((parsedH ?: 1080).coerceIn(480, 2160)) and 1.inv()
                                            val hz = (parsedHz ?: 60).coerceIn(60, 240)
                                            onCreate(false, w, h, hz)
                                        }
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    text = s.vdCreateBtn,
                                    color = RcInk.onAccent,
                                    fontSize = 14.sp,
                                    fontWeight = FontWeight.SemiBold,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ModeSegmentChip(
    label: String,
    selected: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    Box(
        modifier = modifier
            .height(32.dp)
            .clip(RoundedCornerShape(8.5.dp))
            .background(if (selected) RcInk.thumb else Color.Transparent)
            .liquidPress(pressedScale = 0.96f, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = if (selected) RcInk.primary else RcInk.secondary,
            fontSize = 13.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
        )
    }
}

@Composable
private fun PresetChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(8.dp))
            .background(if (selected) RcInk.accent else Color(0x18FFFFFF))
            .border(
                width = 0.7.dp,
                color = if (selected) RcInk.accent else Color(0x26FFFFFF),
                shape = RoundedCornerShape(8.dp),
            )
            .liquidPress(pressedScale = 0.95f, onClick = onClick)
            .padding(horizontal = 9.dp, vertical = 5.dp),
    ) {
        Text(
            text = label,
            color = if (selected) RcInk.onAccent else RcInk.secondary,
            fontSize = 11.5.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            style = TextStyle(fontFeatureSettings = "tnum"),
        )
    }
}

@Composable
private fun NumericSpecField(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .height(36.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(Color(0x1EFFFFFF))
            .border(0.6.dp, Color(0x26FFFFFF), RoundedCornerShape(10.dp))
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            text = label,
            color = RcInk.secondary,
            fontSize = 12.sp,
        )
        BasicTextField(
            value = value,
            onValueChange = onValueChange,
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            textStyle = TextStyle(
                color = RcInk.primary,
                fontSize = 13.5.sp,
                fontWeight = FontWeight.Medium,
                fontFeatureSettings = "tnum",
            ),
            cursorBrush = SolidColor(RcInk.accent),
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
fun PrivacyAndLockSection(
    privacyScreen: Boolean = false,
    privacyAllowed: Boolean = true,
    autoPrivacy: Boolean = false,
    lockOnDisconnect: Boolean = false,
    pendingPrivacy: Boolean? = null,
    canTogglePrivacy: Boolean = false,
    onTogglePrivacyScreen: () -> Unit = {},
    onToggleAutoPrivacy: () -> Unit = {},
    onToggleLockOnDisconnect: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    val effectiveLock = privacyScreen || lockOnDisconnect
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(if (privacyScreen) c.green.copy(alpha = 0.16f) else Color(0x14FFFFFF))
            .border(
                width = 0.75.dp,
                color = if (privacyScreen) c.green.copy(alpha = 0.45f) else Color(0x22FFFFFF),
                shape = RoundedCornerShape(10.dp),
            ),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = if (privacyScreen) s.privacyActive else s.privacyScreen,
                    color = if (privacyScreen) c.green else if (privacyAllowed) RcInk.primary else RcInk.secondary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = when {
                        !privacyAllowed -> s.privacyNoPerm
                        privacyScreen -> s.privacyOnDesc
                        else -> s.privacyOffDesc
                    },
                    color = RcInk.secondary,
                    fontSize = 11.sp,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Box(
                modifier = Modifier
                    .alpha(if (canTogglePrivacy) 1f else 0.42f)
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (privacyScreen) c.red.copy(alpha = 0.24f) else c.accent)
                    .border(
                        width = 0.6.dp,
                        color = if (privacyScreen) c.red.copy(alpha = 0.45f) else Color.Transparent,
                        shape = RoundedCornerShape(999.dp),
                    )
                    .liquidPress(enabled = canTogglePrivacy && pendingPrivacy == null, pressedScale = 0.94f, onClick = onTogglePrivacyScreen)
                    .padding(horizontal = 10.dp, vertical = 5.dp),
            ) {
                Text(
                    text = when (pendingPrivacy) {
                        true -> s.privacyStarting
                        false -> s.privacyStopping
                        null -> if (privacyScreen) s.privacyActiveBtn else s.privacyTurnOnBtn
                    },
                    color = if (privacyScreen) c.red else Color.White,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
        if (privacyAllowed) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(0.75.dp)
                    .background(Color(0x1CFFFFFF)),
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .liquidPress(enabled = true, pressedScale = 0.98f, onClick = onToggleAutoPrivacy)
                    .padding(horizontal = 10.dp, vertical = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = s.privacyAutoEnable,
                    color = RcInk.secondary,
                    fontSize = 11.5.sp,
                    modifier = Modifier.weight(1f),
                )
                Box(
                    modifier = Modifier
                        .width(34.dp)
                        .height(20.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(if (autoPrivacy) c.accent else Color(0x38FFFFFF))
                        .padding(2.dp),
                    contentAlignment = if (autoPrivacy) Alignment.CenterEnd else Alignment.CenterStart,
                ) {
                    Box(
                        modifier = Modifier
                            .size(16.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color.White),
                    )
                }
            }
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(0.75.dp)
                    .background(Color(0x1CFFFFFF)),
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .alpha(if (privacyScreen) 0.62f else 1f)
                    .liquidPress(enabled = !privacyScreen, pressedScale = 0.98f, onClick = onToggleLockOnDisconnect)
                    .padding(horizontal = 10.dp, vertical = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = s.lockOnDisconnect,
                        color = RcInk.secondary,
                        fontSize = 11.5.sp,
                    )
                    if (privacyScreen) {
                        Text(
                            text = s.lockOnDisconnectForcedDesc,
                            color = RcInk.tertiary,
                            fontSize = 10.sp,
                        )
                    }
                }
                Box(
                    modifier = Modifier
                        .width(34.dp)
                        .height(20.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(if (effectiveLock) c.accent else Color(0x38FFFFFF))
                        .padding(2.dp),
                    contentAlignment = if (effectiveLock) Alignment.CenterEnd else Alignment.CenterStart,
                ) {
                    Box(
                        modifier = Modifier
                            .size(16.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color.White),
                    )
                }
            }
        }
    }
}

@Composable
fun MonitorManagementSection(
    monitors: List<MonitorInfo>,
    currentIndex: Int,
    canCreate: Boolean,
    onSelectMonitor: (Int) -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onOpenCreateVirtualDisplay: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    Column(
        modifier = modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = s.fsDisplay,
                color = RcInk.primary,
                fontSize = 13.5.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.weight(1f),
            )
            Row(
                modifier = Modifier
                    .alpha(if (canCreate) 1f else 0.42f)
                    .clip(RoundedCornerShape(999.dp))
                    .background(Color(0x22FFFFFF))
                    .border(0.6.dp, Color(0x2BFFFFFF), RoundedCornerShape(999.dp))
                    .liquidPress(enabled = canCreate, pressedScale = 0.94f, onClick = onOpenCreateVirtualDisplay)
                    .padding(horizontal = 9.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Icon(
                    imageVector = Icons.Rounded.Add,
                    contentDescription = null,
                    tint = RcInk.primary,
                    modifier = Modifier.size(13.dp),
                )
                Text(
                    text = s.createVirtualDisplay,
                    color = RcInk.primary,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }

        if (monitors.isEmpty()) {
            Text(
                text = if (s.isEn) "No displays available" else "当前没有可用显示器",
                color = RcInk.secondary,
                fontSize = 12.sp,
            )
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                monitors.forEach { m ->
                    val active = m.index == currentIndex
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(if (active) Color(0x1FFFFFFF) else Color(0x12FFFFFF))
                            .border(
                                width = 0.75.dp,
                                color = if (active) Color(0x42FFFFFF) else Color.Transparent,
                                shape = RoundedCornerShape(10.dp),
                            )
                            .liquidPress(pressedScale = 0.97f) { onSelectMonitor(m.index) }
                            .padding(horizontal = 10.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(7.dp),
                    ) {
                        StatusDot(
                            color = if (active) c.green else RcInk.tertiary,
                            size = 6.dp,
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(5.dp),
                            ) {
                                Text(
                                    text = s.monitorTitle(m.index, m.primary, m.isVirtual, m.slot),
                                    color = RcInk.primary,
                                    fontSize = 13.sp,
                                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                val kindText = s.monitorKind(m.kind)
                                if (m.isVirtual && kindText.isNotEmpty()) {
                                    Box(
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(4.dp))
                                            .background(Color(0x24FFFFFF))
                                            .padding(horizontal = 4.dp, vertical = 1.dp),
                                    ) {
                                        Text(
                                            text = kindText,
                                            color = RcInk.secondary,
                                            fontSize = 10.sp,
                                            fontWeight = FontWeight.Medium,
                                        )
                                    }
                                }
                            }
                            Text(
                                text = "${m.width}×${m.height} · ${m.hz.coerceAtLeast(1)} Hz",
                                color = RcInk.secondary,
                                fontSize = 11.sp,
                                style = TextStyle(fontFeatureSettings = "tnum"),
                            )
                        }
                        if (m.isVirtual && m.id.isNotEmpty()) {
                            Box(
                                modifier = Modifier
                                    .size(24.dp)
                                    .clip(CircleShape)
                                    .background(Color(0x1EFFFFFF))
                                    .liquidPress(pressedScale = 0.9f) { onCloseVirtualDisplay(m.id) },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.Close,
                                    contentDescription = s.closeVirtualDisplay,
                                    tint = RcInk.secondary,
                                    modifier = Modifier.size(13.dp),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
