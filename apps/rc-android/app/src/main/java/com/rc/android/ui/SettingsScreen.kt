package com.rc.android.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.rc.android.model.AppLanguage
import com.rc.android.model.DeviceItem
import com.rc.android.model.EasyTierOp
import com.rc.android.model.EasyTierRoom
import com.rc.android.model.EasyTierState
import com.rc.android.model.NetworkCheckItem
import com.rc.android.model.NetworkCheckLevel
import com.rc.android.model.NetworkCheckPhase
import com.rc.android.model.OwnRelay
import com.rc.android.model.RelaySettings
import com.rc.android.model.RelayState
import com.rc.android.model.ThemeMode
import com.rc.android.model.EasyTierPublicPeer
import com.rc.android.nativebridge.RcNative
import com.rc.android.nativebridge.RoomInputError
import com.rc.android.state.UnlockVaultMeta
import androidx.compose.foundation.text.selection.SelectionContainer
import com.rc.android.update.UpdateChannel
import com.rc.android.update.UpdatePhase
import com.rc.android.update.isPrereleaseVersion
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

private const val EASYTIER_PLUGIN_REPO_URL = "https://github.com/Peteroooooooo/rc-easytier-plugin"

private fun settingsTextStyle(
    fontSize: TextUnit,
    fontWeight: FontWeight = FontWeight.Normal,
    lineHeight: TextUnit = TextUnit.Unspecified,
    letterSpacing: TextUnit = TextUnit.Unspecified,
    fontFamily: FontFamily? = null,
    textAlign: TextAlign = TextAlign.Unspecified,
) = TextStyle(
    fontSize = fontSize,
    fontWeight = fontWeight,
    lineHeight = lineHeight,
    letterSpacing = letterSpacing,
    fontFamily = fontFamily,
    textAlign = textAlign,
    platformStyle = PlatformTextStyle(includeFontPadding = false),
)

@Composable
fun SettingsScreen(
    localDeviceId: String,
    customName: String,
    modelName: String,
    maxNameLen: Int,
    onSetName: (String) -> Unit,
    themeMode: ThemeMode,
    onSetThemeMode: (ThemeMode) -> Unit,
    appLanguage: AppLanguage,
    onSetAppLanguage: (AppLanguage) -> Unit,
    easyTier: EasyTierState,
    onRoomSave: (EasyTierRoom?, Boolean) -> Boolean,
    onRoomIpv6: (Boolean) -> Unit,
    onRoomCode: (String) -> Unit,
    onRoomInstall: (Boolean) -> Unit,
    onRoomScan: () -> Unit,
    devicesFlow: StateFlow<List<DeviceItem>>,
    unlockVaultMeta: Map<String, UnlockVaultMeta>,
    onSaveUnlockCredential: (hostId: String, secret: String, isPin: Boolean, auto: Boolean, onResult: (Boolean) -> Unit) -> Boolean,
    onSetUnlockAuto: (hostId: String, auto: Boolean) -> Unit,
    onClearUnlockCredential: (hostId: String) -> Unit,
    relays: RelaySettings,
    onSetPublicRelays: (Boolean) -> Unit,
    onSetOwnRelayEnabled: (String, Boolean) -> Unit,
    onSetPrimaryRelay: (String) -> Unit,
    onRemoveOwnRelay: (String) -> Unit,
    onUndoRemoveOwnRelay: (String) -> Unit,
    onClaimOwnRelay: (String, (Boolean) -> Unit) -> Unit,
    onProbeOwnRelays: (Boolean?) -> Unit,
    onRelayScan: ((String) -> Unit) -> Unit,
    networkCheck: NetworkCheckPhase,
    onRunNetworkCheck: () -> Unit,
    onCopyNetworkReport: () -> Unit,
    version: String,
    update: UpdatePhase,
    updateChannel: UpdateChannel,
    onCheckUpdate: (UpdateChannel) -> Unit,
    onUpdateNow: () -> Unit,
    onCancelUpdate: () -> Unit,
    onRetryUpdate: () -> Unit,
    onInstall: () -> Unit,
    onOpenReleaseNotes: () -> Unit = {},
    onBack: () -> Unit,
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    val listState = rememberLazyListState()
    val topBarStuck by remember {
        derivedStateOf {
            listState.firstVisibleItemIndex > 0 || listState.firstVisibleItemScrollOffset > 6
        }
    }
    var editingDeviceName by remember { mutableStateOf(false) }
    var relayCode by remember { mutableStateOf<String?>(null) }
    var claimingRelay by remember { mutableStateOf(false) }
    fun submitRelay(code: String) {
        relayCode = code
        claimingRelay = true
        onClaimOwnRelay(code) { ok ->
            claimingRelay = false
            if (ok) relayCode = null
        }
    }
    DisposableEffect(Unit) {
        onProbeOwnRelays(true)
        onDispose { onProbeOwnRelays(false) }
    }
    val easyTierDraft = remember { EasyTierDraftState(RcNative.rooms.publicPeers()) }
    LaunchedEffect(easyTier.installed, easyTier.room) { easyTierDraft.syncFromRoom(easyTier.room) }
    val screenWidthDp = LocalConfiguration.current.screenWidthDp.dp
    val isWide = screenWidthDp >= 600.dp
    val isCompact = screenWidthDp < 360.dp
    val maxContentW = if (isWide) 960.dp else 640.dp
    val hPad = if (isWide) 24.dp else 16.dp

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(c.bg),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .navigationBarsPadding()
                .imePadding(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            SettingsTopBar(
                title = MobileUiStrings.commonSettings(zh),
                stuck = topBarStuck,
                onBack = onBack,
            )

            LazyColumn(
                state = listState,
                modifier = Modifier
                    .fillMaxSize()
                    .widthIn(max = maxContentW),
                contentPadding = PaddingValues(start = hPad, end = hPad, top = 8.dp, bottom = 42.dp),
                verticalArrangement = Arrangement.spacedBy(18.dp),
            ) {
                item(key = "device") {
                    SettingsSection(MobileUiStrings.settingsSecThisDevice(zh)) {
                        DeviceNameRow(
                            displayName = customName.ifBlank { modelName },
                            onClick = { editingDeviceName = true },
                        )
                        if (localDeviceId.isNotBlank()) {
                            HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                            DeviceIdRow(localDeviceId)
                        }
                    }
                }

                item(key = "appearance") {
                    SettingsSection(MobileUiStrings.settingsSecAppearance(zh)) {
                        SegmentedSettingRow(
                            title = MobileUiStrings.settingsThemeTitle(zh),
                            options = listOf(
                                ThemeMode.System to MobileUiStrings.settingsThemeSystem(zh),
                                ThemeMode.Light to MobileUiStrings.settingsThemeLight(zh),
                                ThemeMode.Dark to MobileUiStrings.settingsThemeDark(zh),
                            ),
                            selected = themeMode,
                            compact = isCompact,
                            onSelect = onSetThemeMode,
                        )
                        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                        SegmentedSettingRow(
                            title = MobileUiStrings.settingsLangTitle(zh),
                            options = listOf(
                                AppLanguage.System to MobileUiStrings.settingsLangSystem(zh),
                                AppLanguage.Zh to MobileUiStrings.settingsLangZh(zh),
                                AppLanguage.En to MobileUiStrings.settingsLangEn(zh),
                            ),
                            selected = appLanguage,
                            compact = isCompact,
                            onSelect = onSetAppLanguage,
                        )
                    }
                }

                item(key = "public-relays") {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        LiquidGlassGroup(cornerRadius = 22.dp) {
                            val title = MobileUiStrings.settingsPublicRelaysTitle(zh)
                            SettingsRow(title, MobileUiStrings.settingsPublicRelaysDesc(zh), subtitleMaxLines = Int.MAX_VALUE) {
                                RcSwitch(relays.publicRelays, onSetPublicRelays, Modifier.semantics {
                                    contentDescription = title
                                    toggleableState = ToggleableState(relays.publicRelays)
                                }, darkOverlay = false)
                            }
                        }
                        if (!relays.publicRelays && relays.ownRelayCount == 0) {
                            RelayFootnote(MobileUiStrings.settingsRelayAllDisabledNotice(zh), c.warnText)
                        }
                    }
                }

                item(key = "relays") {
                    SettingsSection(
                        title = MobileUiStrings.settingsSecPrivateRelays(zh),
                        action = if (relays.ownRelayCount > 0 || relays.relayProbeRunning) {
                            {
                                if (relays.relayProbeRunning) {
                                    CircularProgressIndicator(
                                        modifier = Modifier.size(16.dp),
                                        strokeWidth = 2.dp,
                                        color = c.accent,
                                    )
                                }
                                LiquidRowPillButton(
                                    if (relays.relayProbeRunning) MobileUiStrings.settingsRelayProbing(zh)
                                    else MobileUiStrings.settingsRelayReprobe(zh),
                                    onClick = { onProbeOwnRelays(null) },
                                    enabled = relays.ownRelayCount > 0 && !relays.relayProbeRunning,
                                )
                            }
                        } else {
                            null
                        },
                    ) {
                        relays.ownRelays.forEach { relay ->
                            if (relay.pendingRemove) {
                                SettingsRow(MobileUiStrings.settingsRelayRemovedPrefix(zh) + shortRelayHost(relay.host)) {
                                    LiquidRowPillButton(MobileUiStrings.settingsRelayUndo(zh), { onUndoRemoveOwnRelay(relay.url) })
                                }
                            } else {
                                OwnRelayRow(relay, onSetOwnRelayEnabled,
                                    onSetPrimaryRelay, onRemoveOwnRelay)
                            }
                            HairlineDivider(modifier = Modifier.padding(start = 14.dp))
                        }
                        SettingsRow(
                            title = MobileUiStrings.settingsRelayAddRow(zh),
                            subtitle = if (relays.ownRelays.isEmpty()) MobileUiStrings.settingsRelayEmptyHint(zh) else null,
                            subtitleMaxLines = Int.MAX_VALUE,
                            onClick = { relayCode = "" },
                        ) {
                            Icon(
                                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                                contentDescription = null,
                                tint = c.label3,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    }
                }

                item(key = "network") {
                    SettingsSection(MobileUiStrings.settingsSecNetwork(zh)) {
                        NetworkCheckGroup(
                            phase = networkCheck,
                            onRun = onRunNetworkCheck,
                            onCopy = onCopyNetworkReport,
                        )
                    }
                }

                item(key = "plugins") {
                    SettingsSection(if (!zh) "Plugins" else "插件") {
                        EasyTierPluginItem(
                            state = easyTier,
                            draft = easyTierDraft,
                            onSave = onRoomSave,
                            onIpv6 = onRoomIpv6,
                            onCode = onRoomCode,
                            onInstall = onRoomInstall,
                            onScan = onRoomScan,
                        )
                        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                        AutoUnlockPluginItem(
                            devicesFlow = devicesFlow,
                            vaultMeta = unlockVaultMeta,
                            onSave = onSaveUnlockCredential,
                            onSetAuto = onSetUnlockAuto,
                            onClear = onClearUnlockCredential,
                        )
                    }
                }

                item(key = "about") {
                    SettingsSection(MobileUiStrings.settingsSecAbout(zh)) {
                        AboutRow(
                            version = version,
                            phase = update,
                            channel = updateChannel,
                            onCheck = onCheckUpdate,
                            onUpdateNow = onUpdateNow,
                            onCancel = onCancelUpdate,
                            onRetry = onRetryUpdate,
                            onInstall = onInstall,
                            onOpenReleaseNotes = onOpenReleaseNotes,
                        )
                    }
                }
            }
        }
    }

    if (editingDeviceName) {
        DeviceNameEditDialog(
            initialName = customName,
            modelName = modelName,
            maxLen = maxNameLen,
            onSave = { cleaned ->
                val effective = if (cleaned == modelName) "" else cleaned
                if (effective != customName) {
                    onSetName(cleaned)
                }
                editingDeviceName = false
            },
            onDismiss = { editingDeviceName = false },
        )
    }

    relayCode?.let { code ->
        AddRelayDialog(
            code = code,
            busy = claimingRelay,
            onChange = { relayCode = it },
            onScan = { onRelayScan(::submitRelay) },
            onAdd = { submitRelay(code) },
            onDismiss = { relayCode = null },
        )
    }
}

@Composable
private fun SettingsTopBar(
    title: String,
    stuck: Boolean,
    onBack: () -> Unit,
) {
    val c = RcThemeColors.current
    val topBarBg by animateColorAsState(
        targetValue = if (stuck) c.navStuck else Color.Transparent,
        animationSpec = tween(220),
        label = "settingsTopBarBg",
    )
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(topBarBg)
            .statusBarsPadding(),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(56.dp)
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(44.dp)
                    .offset(x = (-4).dp)
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = onBack,
                    ),
                contentAlignment = Alignment.Center,
            ) {
                NavBackButton(onClick = onBack)
            }
            Text(
                text = title,
                color = c.label,
                style = settingsTextStyle(
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.2).sp,
                ),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (stuck) {
            HairlineDivider()
        }
    }
}

@Composable
private fun SettingsSection(
    title: String,
    action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = RcThemeColors.current
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(title, color = c.label2, style = settingsTextStyle(12.5.sp, FontWeight.Medium, letterSpacing = 0.1.sp),
                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            action?.invoke()
        }
        LiquidGlassGroup(cornerRadius = 22.dp, content = content)
    }
}

@Composable
private fun SettingsRow(
    title: String,
    subtitle: String? = null,
    subtitleColor: Color = RcThemeColors.current.label2,
    subtitleMaxLines: Int = 2,
    onClick: (() -> Unit)? = null,
    trailing: @Composable RowScope.() -> Unit = {},
) {
    val c = RcThemeColors.current
    val minHeight = if (subtitle == null) 52.dp else 64.dp
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = minHeight)
            .then(
                if (onClick != null) {
                    Modifier.liquidPress(pressedScale = 0.985f, onClick = onClick)
                } else {
                    Modifier
                },
            )
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = title,
                color = c.label,
                style = settingsTextStyle(
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Medium,
                ),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Text(
                    text = subtitle,
                    color = subtitleColor,
                    style = settingsTextStyle(
                        fontSize = 12.5.sp,
                        fontWeight = FontWeight.Normal,
                        lineHeight = 17.sp,
                    ),
                    maxLines = subtitleMaxLines,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Row(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
            content = trailing,
        )
    }
}

@Composable
private fun PluginExpandableRow(
    title: String,
    subtitle: String,
    subtitleColor: Color = RcThemeColors.current.label2,
    expanded: Boolean,
    expandable: Boolean = true,
    onToggleExpand: () -> Unit,
    trailingControl: (@Composable RowScope.() -> Unit)? = null,
    expandedContent: @Composable ColumnScope.() -> Unit = {},
) {
    val c = RcThemeColors.current
    val chevronRotation by animateFloatAsState(
        targetValue = if (expanded) 180f else 0f,
        animationSpec = tween(200),
        label = "pluginChevron",
    )

    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 64.dp)
                .then(
                    if (expandable) {
                        Modifier.liquidPress(pressedScale = 0.985f, onClick = onToggleExpand)
                    } else {
                        Modifier
                    },
                )
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = title,
                    color = c.label,
                    style = settingsTextStyle(
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = subtitle,
                    color = subtitleColor,
                    style = settingsTextStyle(
                        fontSize = 12.5.sp,
                        fontWeight = FontWeight.Normal,
                        lineHeight = 17.sp,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                trailingControl?.invoke(this)
                if (expandable) {
                    Icon(
                        imageVector = Icons.Rounded.ExpandMore,
                        contentDescription = null,
                        tint = c.label2,
                        modifier = Modifier
                            .size(20.dp)
                            .graphicsLayer { rotationZ = chevronRotation },
                    )
                }
            }
        }

        AnimatedVisibility(
            visible = expandable && expanded,
            enter = expandVertically(tween(220)) + fadeIn(tween(160)),
            exit = shrinkVertically(tween(180)) + fadeOut(tween(120)),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(c.bgGroupedMuted),
            ) {
                HairlineDivider()
                expandedContent()
            }
        }
    }
}

@Composable
private fun DeviceNameRow(
    displayName: String,
    onClick: () -> Unit,
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    SettingsRow(
        title = MobileUiStrings.settingsDeviceNameLabel(zh),
        onClick = onClick,
    ) {
        Text(
            text = displayName,
            color = c.label2,
            style = settingsTextStyle(fontSize = 14.5.sp),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.widthIn(max = 180.dp),
        )
        Icon(
            imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
            contentDescription = null,
            tint = c.label3,
            modifier = Modifier.size(18.dp),
        )
    }
}

@Composable
private fun DeviceNameEditDialog(
    initialName: String,
    modelName: String,
    maxLen: Int,
    onSave: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    var draft by remember(initialName) { mutableStateOf(initialName) }
    var focused by remember { mutableStateOf(false) }
    val requester = remember { FocusRequester() }

    LaunchedEffect(Unit) {
        runCatching { requester.requestFocus() }
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        val shape = RoundedCornerShape(24.dp)
        val cardBg = c.popBg.copy(alpha = 1f)
        val cardBorder = if (c.isDark) c.popBorder else c.separator
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .imePadding()
                .padding(horizontal = 24.dp),
            contentAlignment = Alignment.Center,
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 420.dp)
                    .fillMaxWidth()
                    .shadow(elevation = 16.dp, shape = shape)
                    .clip(shape)
                    .background(cardBg)
                    .border(1.dp, cardBorder, shape)
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Text(
                    text = MobileUiStrings.settingsDeviceNameLabel(zh),
                    color = c.label,
                    style = settingsTextStyle(
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = (-0.2).sp,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )

                val fieldShape = RoundedCornerShape(14.dp)
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(46.dp)
                        .clip(fieldShape)
                        .background(c.bgField)
                        .then(
                            if (focused) {
                                Modifier.border(1.25.dp, c.accent, fieldShape)
                            } else {
                                Modifier
                            },
                        )
                        .padding(horizontal = 14.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    if (draft.isEmpty()) {
                        Text(
                            text = modelName,
                            color = c.label3,
                            style = settingsTextStyle(fontSize = 15.sp),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    BasicTextField(
                        value = draft,
                        onValueChange = { v -> draft = v.replace("\n", "").take(maxLen) },
                        singleLine = true,
                        textStyle = settingsTextStyle(fontSize = 15.sp).copy(color = c.label),
                        cursorBrush = SolidColor(c.accent),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { onSave(draft.trim()) }),
                        modifier = Modifier
                            .fillMaxWidth()
                            .focusRequester(requester)
                            .onFocusChanged { focused = it.isFocused },
                    )
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    LiquidSheetButton(
                        text = MobileUiStrings.commonCancel(zh),
                        onClick = onDismiss,
                        primary = false,
                        modifier = Modifier.weight(1f),
                    )
                    LiquidSheetButton(
                        text = MobileUiStrings.commonSave(zh),
                        onClick = { onSave(draft.trim()) },
                        primary = true,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun DeviceIdRow(localDeviceId: String) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    val ctx = LocalContext.current
    var copiedTick by remember { mutableIntStateOf(0) }
    var showCopied by remember { mutableStateOf(false) }

    LaunchedEffect(copiedTick) {
        if (copiedTick == 0) return@LaunchedEffect
        showCopied = true
        delay(1_500L)
        showCopied = false
    }

    val shortId = remember(localDeviceId) {
        if (localDeviceId.length > 16) {
            "${localDeviceId.take(8)}…${localDeviceId.takeLast(8)}"
        } else {
            localDeviceId
        }
    }

    SettingsRow(
        title = MobileUiStrings.settingsDeviceIdLabel(zh),
        onClick = {
            val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            cm?.setPrimaryClip(ClipData.newPlainText("device_id", localDeviceId))
            copiedTick++
        },
    ) {
        AnimatedContent(
            targetState = showCopied,
            transitionSpec = { fadeIn(tween(150)) togetherWith fadeOut(tween(180)) },
            label = "deviceIdCopied",
        ) { copied ->
            if (copied) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Check,
                        contentDescription = null,
                        tint = c.greenText,
                        modifier = Modifier.size(15.dp),
                    )
                    Text(
                        text = MobileUiStrings.commonCopied(zh),
                        color = c.greenText,
                        style = settingsTextStyle(
                            fontSize = 13.5.sp,
                            fontWeight = FontWeight.SemiBold,
                        ),
                        maxLines = 1,
                    )
                }
            } else {
                Text(
                    text = shortId,
                    color = c.label2,
                    style = settingsTextStyle(
                        fontSize = 14.sp,
                        fontFamily = FontFamily.Monospace,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun <T> SegmentedSettingRow(
    title: String,
    options: List<Pair<T, String>>,
    selected: T,
    compact: Boolean,
    onSelect: (T) -> Unit,
) {
    val c = RcThemeColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(
            text = title,
            color = c.label,
            style = settingsTextStyle(
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
            ),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        SettingsSegmentedControl(
            options = options,
            selected = selected,
            onSelect = onSelect,
            modifier = Modifier.width(if (compact) 188.dp else 204.dp),
        )
    }
}

@Composable
private fun <T> SettingsSegmentedControl(
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = RcThemeColors.current
    val pillShape = CircleShape
    val count = options.size.coerceAtLeast(1)
    val selectedIndex = options.indexOfFirst { it.first == selected }.coerceAtLeast(0)

    BoxWithConstraints(
        modifier = modifier
            .height(36.dp)
            .clip(pillShape)
            .background(c.segTrack)
            .padding(3.dp),
    ) {
        val segWidth = maxWidth / count
        val thumbOffset by animateDpAsState(
            targetValue = segWidth * selectedIndex,
            animationSpec = spring(dampingRatio = 0.72f, stiffness = 460f),
            label = "segThumbOffset",
        )

        Box(
            modifier = Modifier
                .offset(x = thumbOffset)
                .width(segWidth)
                .height(30.dp)
                .then(
                    if (!c.isDark) {
                        Modifier.shadow(
                            elevation = 3.dp,
                            shape = pillShape,
                            ambientColor = c.segThumbShadow,
                            spotColor = c.segThumbShadow,
                        )
                    } else {
                        Modifier
                    },
                )
                .clip(pillShape)
                .background(c.segThumb)
                .border(width = 0.5.dp, color = c.segThumbBorder, shape = pillShape),
        )

        Row(
            modifier = Modifier.fillMaxSize(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            options.forEachIndexed { index, (value, label) ->
                val isSelected = index == selectedIndex
                val textColor by animateColorAsState(
                    targetValue = if (isSelected) c.label else c.label2,
                    animationSpec = tween(180),
                    label = "segTextCol",
                )
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .height(30.dp)
                        .clip(pillShape)
                        .liquidPress(
                            pressedScale = 0.94f,
                            haptic = !isSelected,
                        ) {
                            if (!isSelected) onSelect(value)
                        }
                        .padding(horizontal = 4.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = label,
                        color = textColor,
                        style = settingsTextStyle(
                            fontSize = 12.sp,
                            lineHeight = 14.sp,
                            fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                        ),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        softWrap = false,
                    )
                }
            }
        }
    }
}

@Composable
private fun RelayFootnote(text: String, color: Color) {
    Text(
        text = text,
        color = color,
        style = settingsTextStyle(12.sp, lineHeight = 17.sp),
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp),
    )
}

internal fun shortRelayHost(host: String): String {
    val h = host.trim().trim('[', ']')
    return if (h.any { it in 'a'..'z' || it in 'A'..'Z' } && !h.contains(':')) {
        h.substringBefore('.')
    } else {
        h
    }
}

internal fun OwnRelay.statusText(zh: Boolean): String {
    val label = when (state) {
        RelayState.HOME -> MobileUiStrings.settingsRelayStateHome(zh)
        RelayState.ON -> MobileUiStrings.settingsRelayStateOn(zh)
        RelayState.PDOWN -> via?.let { MobileUiStrings.settingsRelayStatePdownVia(zh) + shortRelayHost(it) }
            ?: MobileUiStrings.settingsRelayStatePdown(zh)
        RelayState.DOWN -> MobileUiStrings.settingsRelayStateDown(zh)
        RelayState.FAIL -> MobileUiStrings.settingsRelayStateFail(zh)
        RelayState.WAIT -> MobileUiStrings.settingsRelayStateWait(zh)
        RelayState.OFF -> return MobileUiStrings.settingsRelayStateOff(zh)
    }
    return label + when {
        rttMs != null -> " · ${rttMs.coerceAtLeast(1)} ms"
        state == RelayState.WAIT -> MobileUiStrings.settingsRelayTestingSuffix(zh)
        state == RelayState.DOWN || state == RelayState.PDOWN -> MobileUiStrings.settingsRelayTimeoutSuffix(zh)
        else -> ""
    }
}

@Composable
private fun OwnRelayRow(
    relay: OwnRelay,
    onToggle: (String, Boolean) -> Unit,
    onPrimary: (String) -> Unit,
    onRemove: (String) -> Unit,
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    val name = shortRelayHost(relay.host)
    val dot = when (relay.state) {
        RelayState.HOME, RelayState.ON -> c.green
        RelayState.PDOWN, RelayState.DOWN, RelayState.FAIL -> c.warn
        RelayState.WAIT, RelayState.OFF -> c.label3
    }
    val statusColor = when (relay.state) {
        RelayState.PDOWN, RelayState.DOWN, RelayState.FAIL -> c.warnText
        else -> c.label2
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        StatusDot(color = dot, size = 7.dp)
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(1.dp),
        ) {
            Text(
                text = name,
                color = if (relay.enabled) c.label else c.label3,
                style = settingsTextStyle(13.5.sp, FontWeight.Medium),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = relay.statusText(zh),
                color = statusColor,
                style = settingsTextStyle(11.5.sp, lineHeight = 14.sp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (relay.enabled) {
            val primaryLabel = if (relay.primary) {
                if (zh) "首选" else "Primary"
            } else {
                if (zh) "设首选" else "Pin"
            }
            val chipShape = RoundedCornerShape(999.dp)
            Box(
                modifier = Modifier
                    .clip(chipShape)
                    .background(if (relay.primary) c.accent.copy(alpha = 0.16f) else c.bgField)
                    .border(
                        width = 0.75.dp,
                        color = if (relay.primary) c.accent.copy(alpha = 0.45f) else c.popBorder,
                        shape = chipShape,
                    )
                    .clickable { onPrimary(if (relay.primary) "" else relay.url) }
                    .semantics {
                        contentDescription = if (relay.primary) {
                            MobileUiStrings.settingsRelayClearPrimary(zh)
                        } else {
                            MobileUiStrings.settingsRelaySetPrimary(zh)
                        }
                    }
                    .padding(horizontal = 8.dp, vertical = 4.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = primaryLabel,
                    color = if (relay.primary) c.accent else c.label2,
                    style = settingsTextStyle(11.5.sp, FontWeight.Medium),
                    maxLines = 1,
                    softWrap = false,
                )
            }
        }
        RcSwitch(
            checked = relay.enabled,
            onCheckedChange = { onToggle(relay.url, it) },
            modifier = Modifier.semantics {
                contentDescription = relay.host
                toggleableState = ToggleableState(relay.enabled)
            },
            darkOverlay = false,
        )
        Box(
            modifier = Modifier
                .size(26.dp)
                .clip(CircleShape)
                .clickable { onRemove(relay.url) }
                .semantics { contentDescription = MobileUiStrings.settingsRelayRemove(zh) },
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.Rounded.Close,
                contentDescription = null,
                tint = c.label3,
                modifier = Modifier.size(15.dp),
            )
        }
    }
}

@Composable
private fun AddRelayDialog(
    code: String,
    busy: Boolean,
    onChange: (String) -> Unit,
    onScan: () -> Unit,
    onAdd: () -> Unit,
    onDismiss: () -> Unit,
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    val clipboard = LocalClipboardManager.current
    var focused by remember { mutableStateOf(false) }

    Dialog(
        onDismissRequest = { if (!busy) onDismiss() },
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        val shape = RoundedCornerShape(24.dp)
        val cardBg = c.popBg.copy(alpha = 1f)
        val cardBorder = if (c.isDark) c.popBorder else c.separator
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .imePadding()
                .padding(horizontal = 24.dp),
            contentAlignment = Alignment.Center,
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 420.dp)
                    .fillMaxWidth()
                    .shadow(elevation = 16.dp, shape = shape)
                    .clip(shape)
                    .background(cardBg)
                    .border(1.dp, cardBorder, shape)
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        text = MobileUiStrings.settingsRelayAddRow(zh),
                        color = c.label,
                        style = settingsTextStyle(
                            fontSize = 17.sp,
                            fontWeight = FontWeight.SemiBold,
                            letterSpacing = (-0.2).sp,
                        ),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = MobileUiStrings.settingsRelayEmptyHint(zh),
                        color = c.label2,
                        style = settingsTextStyle(fontSize = 13.sp, lineHeight = 18.sp),
                    )
                }

                val fieldShape = RoundedCornerShape(14.dp)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(48.dp)
                        .clip(fieldShape)
                        .background(c.bgField)
                        .then(
                            if (focused) {
                                Modifier.border(1.25.dp, c.accent, fieldShape)
                            } else {
                                Modifier
                            },
                        )
                        .padding(horizontal = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Box(
                        modifier = Modifier.weight(1f),
                        contentAlignment = Alignment.CenterStart,
                    ) {
                        if (code.isEmpty()) {
                            Text(
                                text = MobileUiStrings.settingsRelayCodeHint(zh),
                                color = c.label3,
                                style = settingsTextStyle(fontSize = 14.sp),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        BasicTextField(
                            value = code,
                            onValueChange = { v -> onChange(v.replace("\n", "")) },
                            enabled = !busy,
                            singleLine = true,
                            textStyle = settingsTextStyle(14.sp, fontFamily = FontFamily.Monospace).copy(color = c.label),
                            cursorBrush = SolidColor(c.accent),
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                            keyboardActions = KeyboardActions(
                                onDone = {
                                    if (!busy && code.isNotBlank()) onAdd()
                                },
                            ),
                            modifier = Modifier
                                .fillMaxWidth()
                                .onFocusChanged { focused = it.isFocused },
                        )
                    }
                    if (code.isNotEmpty() && !busy) {
                        Box(
                            modifier = Modifier
                                .size(24.dp)
                                .clip(CircleShape)
                                .liquidPress(pressedScale = 0.88f) { onChange("") },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Close,
                                contentDescription = null,
                                tint = c.label3,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                    }
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    val toolShape = RoundedCornerShape(12.dp)
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .height(40.dp)
                            .clip(toolShape)
                            .background(c.bgField)
                            .liquidPress(enabled = !busy, pressedScale = 0.96f) {
                                clipboard.getText()?.let { onChange(it.text.trim()) }
                            },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = MobileUiStrings.settingsRelayPasteBtn(zh),
                            color = c.label,
                            style = settingsTextStyle(fontSize = 14.sp, fontWeight = FontWeight.Medium),
                            maxLines = 1,
                        )
                    }
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .height(40.dp)
                            .clip(toolShape)
                            .background(c.bgField)
                            .liquidPress(enabled = !busy, pressedScale = 0.96f, onClick = onScan),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = MobileUiStrings.settingsRelayScanBtn(zh),
                            color = c.label,
                            style = settingsTextStyle(fontSize = 14.sp, fontWeight = FontWeight.Medium),
                            maxLines = 1,
                        )
                    }
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    LiquidSheetButton(
                        text = MobileUiStrings.commonCancel(zh),
                        onClick = onDismiss,
                        primary = false,
                        enabled = !busy,
                        modifier = Modifier.weight(1f),
                    )
                    LiquidSheetButton(
                        text = MobileUiStrings.settingsRelayAddBtn(zh),
                        onClick = onAdd,
                        primary = true,
                        enabled = code.isNotBlank(),
                        busy = busy,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun NetworkCheckGroup(
    phase: NetworkCheckPhase,
    onRun: () -> Unit,
    onCopy: () -> Unit,
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    var collapsed by remember { mutableStateOf(false) }

    LaunchedEffect(phase) {
        if (phase is NetworkCheckPhase.Running) {
            collapsed = false
        }
    }

    val hasItems = phase is NetworkCheckPhase.Done && phase.report.checks.isNotEmpty()
    val subtitle: String? = when (phase) {
        NetworkCheckPhase.Idle -> null
        NetworkCheckPhase.Running -> MobileUiStrings.settingsNetCheckRunning(zh)
        is NetworkCheckPhase.Done -> {
            val sec = "%.1f".format(phase.report.elapsedMs / 1000.0)
            "${phase.report.summary} · ${sec}s"
        }
        is NetworkCheckPhase.Failed -> "${MobileUiStrings.settingsNetCheckFailedPrefix(zh)}${phase.message}"
    }
    val subtitleColor = when (phase) {
        is NetworkCheckPhase.Failed -> c.redText
        is NetworkCheckPhase.Done -> levelColor(phase.report.level, c, neutral = c.label2)
        else -> c.label2
    }
    val chevronRotation by animateFloatAsState(
        targetValue = if (hasItems && !collapsed) 180f else 0f,
        animationSpec = tween(200),
        label = "netCheckChevron",
    )

    SettingsRow(
        title = MobileUiStrings.settingsNetCheckTitle(zh),
        subtitle = subtitle,
        subtitleColor = subtitleColor,
        subtitleMaxLines = 1,
        onClick = if (hasItems) ({ collapsed = !collapsed }) else null,
    ) {
        when (phase) {
            NetworkCheckPhase.Idle -> LiquidRowPillButton(
                text = MobileUiStrings.settingsNetCheckStart(zh),
                onClick = onRun,
            )
            NetworkCheckPhase.Running -> LiquidRowPillButton(
                text = MobileUiStrings.settingsNetCheckBusy(zh),
                enabled = false,
                onClick = {},
            )
            is NetworkCheckPhase.Done -> {
                LiquidRowPillButton(
                    text = MobileUiStrings.settingsNetCheckRetest(zh),
                    onClick = onRun,
                )
                if (hasItems) {
                    Icon(
                        imageVector = Icons.Rounded.ExpandMore,
                        contentDescription = null,
                        tint = c.label2,
                        modifier = Modifier
                            .size(20.dp)
                            .graphicsLayer { rotationZ = chevronRotation },
                    )
                }
            }
            is NetworkCheckPhase.Failed -> LiquidRowPillButton(
                text = MobileUiStrings.commonRetry(zh),
                onClick = onRun,
            )
        }
    }

    AnimatedVisibility(
        visible = hasItems && !collapsed,
        enter = expandVertically(tween(200)) + fadeIn(tween(160)),
        exit = shrinkVertically(tween(180)) + fadeOut(tween(120)),
    ) {
        val checks = (phase as? NetworkCheckPhase.Done)?.report?.checks.orEmpty()
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(c.bgGroupedMuted),
        ) {
            HairlineDivider()
            checks.forEachIndexed { idx, item ->
                if (idx > 0) {
                    HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                }
                NetworkCheckItemRow(item)
            }
            HairlineDivider(modifier = Modifier.padding(start = 16.dp))
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                LiquidRowPillButton(
                    text = MobileUiStrings.settingsNetCheckCopyReport(zh),
                    onClick = onCopy,
                )
            }
        }
    }
}

@Composable
private fun NetworkCheckItemRow(item: NetworkCheckItem) {
    val c = RcThemeColors.current
    val levelTint = levelColor(item.level, c, neutral = c.label2)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 11.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StatusDot(color = levelTint, size = 7.dp)
            Spacer(Modifier.width(9.dp))
            Text(
                text = item.title,
                color = c.label,
                style = settingsTextStyle(
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                ),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Spacer(Modifier.width(8.dp))
            Text(
                text = item.value,
                color = levelTint,
                style = settingsTextStyle(
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                ),
                maxLines = 1,
            )
        }
        if (item.detail.isNotEmpty()) {
            Text(
                text = item.detail,
                color = c.label2,
                style = settingsTextStyle(
                    fontSize = 12.sp,
                    lineHeight = 17.sp,
                ),
                modifier = Modifier.padding(start = 16.dp, top = 3.dp),
            )
        }
    }
}

private fun levelColor(level: NetworkCheckLevel, c: RcColorPalette, neutral: Color): Color =
    when (level) {
        NetworkCheckLevel.Ok -> c.greenText
        NetworkCheckLevel.Info -> neutral
        NetworkCheckLevel.Warn -> c.warnText
        NetworkCheckLevel.Error -> c.redText
    }

internal fun easyTierPeerTokens(raw: String): List<String> =
    raw.split(Regex("[\\s,，;；]+")).filter(String::isNotEmpty)

internal class EasyTierDraftState(val presets: List<EasyTierPublicPeer>) {
    private val presetUrls = presets.map { it.url }.toSet()
    var expanded by mutableStateOf(false)
    var name by mutableStateOf("")
    var secret by mutableStateOf("")
    var secureMode by mutableStateOf(false)
    var selectedPublic by mutableStateOf(presetUrls)
    var customPeers by mutableStateOf("")
    var relayPeer by mutableStateOf("")
    var formError by mutableStateOf<String?>(null)
    var customPeerError by mutableStateOf<String?>(null)

    fun syncFromRoom(room: EasyTierRoom?) {
        name = room?.name.orEmpty()
        secret = room?.password.orEmpty()
        secureMode = room?.secureMode ?: false
        relayPeer = room?.relayPeer?.line.orEmpty()
        val lines = room?.peers?.map { it.line }
        selectedPublic = if (lines == null) presetUrls else presetUrls.intersect(lines.toSet())
        customPeers = lines.orEmpty().filterNot { it in presetUrls }.joinToString("\n")
        formError = null
        customPeerError = null
    }

    fun peerLines() = selectedPublic.toList() + easyTierPeerTokens(customPeers)
}

@Composable
private fun EasyTierPluginItem(
    state: EasyTierState,
    draft: EasyTierDraftState,
    onSave: (EasyTierRoom?, Boolean) -> Boolean,
    onIpv6: (Boolean) -> Unit,
    onCode: (String) -> Unit,
    onInstall: (Boolean) -> Unit,
    onScan: () -> Unit,
) {
    val c = RcThemeColors.current
    val en = !LocalUiChinese.current
    val ctx = LocalContext.current
    val focus = LocalFocusManager.current

    val clipboard = LocalClipboardManager.current
    var shareCode by remember { mutableStateOf<String?>(null) }
    var advancedSheetOpen by remember { mutableStateOf(false) }
    var showPassword by remember(state.installed) { mutableStateOf(false) }
    var wasInstalling by remember { mutableStateOf(false) }
    var wasSaving by remember { mutableStateOf(false) }

    var savedTick by remember { mutableIntStateOf(0) }
    var showSaved by remember { mutableStateOf(false) }

    LaunchedEffect(savedTick) {
        if (savedTick == 0) return@LaunchedEffect
        showSaved = true
        delay(1_500L)
        showSaved = false
    }

    LaunchedEffect(state.op, state.installed, state.error) {
        when (state.op) {
            EasyTierOp.Installing -> wasInstalling = true
            EasyTierOp.Saving -> wasSaving = true
            EasyTierOp.Idle -> {
                if (wasInstalling && state.installed) {
                    wasInstalling = false
                    draft.expanded = true
                }
                if (wasSaving) {
                    wasSaving = false
                    if (state.error == null) {
                        draft.formError = null
                        draft.customPeerError = null
                        savedTick++
                    } else {
                        draft.formError = state.error
                    }
                }
            }
            EasyTierOp.Uninstalling -> {}
        }
        if (!state.installed) {
            wasInstalling = false
            wasSaving = false
            draft.expanded = false
            advancedSheetOpen = false
        }
    }

    fun inputMessage(error: RoomInputError) = when (error.field) {
        "name", "secret" -> if (en) "Enter a room name and password." else "请填写房间名和密码。"
        "peers" -> if (en) "Select or enter at least one peer." else "请至少选择或填写一个节点。"
        "unsupported_relay" -> if (en) "This version cannot save a media relay. Clear the field to use direct connections only."
            else "当前版本不能保存备用中继。清空此项即可仅用直连。"
        "relay_peer" -> if (en) "Enter one self-hosted relay, not a public discovery node." else "请填写一个自建中继地址，不能使用公共发现节点。"
        "peers.public_key", "relay_peer.public_key" -> if (en) "Invalid or conflicting peer public key." else "节点公钥无效或同一地址的公钥冲突。"
        "secure_mode" -> if (en) "Enable Secure mode before pinning peer public keys." else "固定节点公钥前请先开启安全模式。"
        "code" -> if (en) "The share code exceeds 512 characters. You can still save the full room locally."
            else "分享码超过 512 个字符，完整房间仍可保存在本机。"
        else -> if (en) "Invalid peer address." else "节点地址无效。"
    }

    fun withDraft(action: (EasyTierRoom) -> Unit) {
        try {
            val peers = RcNative.rooms.parsePeers(draft.peerLines())
            draft.formError = null
            draft.customPeerError = null
            val relay = draft.relayPeer.trim().takeIf { it.isNotEmpty() }?.let {
                RcNative.rooms.parsePeers(listOf(it)).single()
            }
            action(RcNative.rooms.normalize(EasyTierRoom(draft.name, draft.secret, peers, draft.secureMode, relay)))
        } catch (e: RoomInputError) {
            draft.expanded = true
            draft.formError = inputMessage(e)
            if (e.field.startsWith("peers")) draft.customPeerError = draft.formError
        }
    }

    fun saveDraft() = withDraft { room ->
        if (!onSave(room, true)) {
            draft.expanded = true
            draft.formError = if (en) "Could not save the room." else "无法保存房间。"
        }
    }

    val isInstalling = state.op == EasyTierOp.Installing
    val isUninstalling = state.op == EasyTierOp.Uninstalling
    val isSaving = state.op == EasyTierOp.Saving
    val isInstalledReady = state.installed && !isUninstalling

    val subtitle = when {
        isInstalling -> if (en) "Installing…" else "安装中…"
        isUninstalling -> if (en) "Removing…" else "卸载中…"
        !state.installed && state.error != null -> state.error
        !state.installed -> if (en) "Mesh discovery" else "跨网发现"
        state.enabled && !state.room?.name.isNullOrBlank() -> state.room?.name.orEmpty()
        state.enabled -> MobileUiStrings.sessionFsStateOn(!en)
        else -> if (en) "Off" else "未启用"
    }
    val subtitleColor = when {
        !state.installed && state.error != null -> c.redText
        state.installed && state.enabled && !isUninstalling -> c.greenText
        else -> c.label2
    }

    PluginExpandableRow(
        title = "EasyTier",
        subtitle = subtitle,
        subtitleColor = subtitleColor,
        expanded = draft.expanded && isInstalledReady,
        expandable = isInstalledReady,
        onToggleExpand = { draft.expanded = !draft.expanded },
        trailingControl = {
            when {
                isInstalling -> LiquidRowPillButton(
                    text = if (en) "Installing…" else "安装中…",
                    enabled = false,
                    onClick = {},
                )
                isUninstalling -> LiquidRowPillButton(
                    text = if (en) "Removing…" else "卸载中…",
                    enabled = false,
                    onClick = {},
                )
                !state.installed -> LiquidRowPillButton(
                    text = if (state.error != null) (MobileUiStrings.commonRetry(!en)) else (MobileUiStrings.settingsUpdInstallBtn(!en)),
                    style = PillButtonStyle.Primary,
                    onClick = { onInstall(true) },
                )
                else -> RcSwitch(
                    checked = state.enabled,
                    darkOverlay = false,
                    onCheckedChange = { enable ->
                        if (state.busy) return@RcSwitch
                        if (enable) saveDraft()
                        else if (!onSave(null, false)) {
                            draft.expanded = true
                            draft.formError = if (en) "Could not turn off EasyTier." else "无法停用 EasyTier。"
                        }
                    },
                )
            }
        },
    ) {
        PluginInputRow(
            label = if (en) "Room name" else "房间名",
            value = draft.name,
            placeholder = if (en) "Enter room name" else "输入房间名",
            onValueChange = { draft.name = it; draft.formError = null },
            enabled = !state.busy,
        )
        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
        PluginInputRow(
            label = MobileUiStrings.easytierRoomPassword(!en),
            value = draft.secret,
            placeholder = if (en) "Enter password" else "输入房间密码",
            onValueChange = { draft.secret = it; draft.formError = null },
            enabled = !state.busy,
            isPassword = !showPassword,
            passwordVisible = showPassword,
            onTogglePassword = { showPassword = !showPassword },
        )
        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
        SettingsRow(
            title = if (en) "Secure mode" else "安全模式",
            subtitle = if (en) "Noise XX handshake; must match across the room" else "启用 Noise XX 握手，同房间各端须一致",
        ) {
            RcSwitch(draft.secureMode, { if (!state.busy) draft.secureMode = it }, darkOverlay = false)
        }
        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
        SettingsRow(
            title = if (en) "Allow direct IPv6" else "允许 IPv6 直连",
            subtitle = if (en) "Applies to this device only" else "关闭时仅走 IPv4，仅对本机生效",
        ) {
            RcSwitch(state.ipv6, { if (!state.busy) onIpv6(it) }, darkOverlay = false)
        }
        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
        PluginInputRow(
            label = if (en) "Self-hosted relay" else "自建备用中继",
            value = draft.relayPeer,
            placeholder = if (en) "Leave blank for direct only" else "留空则仅直连",
            onValueChange = { draft.relayPeer = it; draft.formError = null },
            enabled = !state.busy,
        )
        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
        SettingsRow(title = if (en) "Room code" else "房间码") {
            LiquidRowPillButton(text = if (en) "Paste" else "粘贴", enabled = !state.busy,
                onClick = { onCode(clipboard.getText()?.text.orEmpty().trim()) })
            LiquidRowPillButton(text = if (en) "Show code" else "显示分享码", enabled = !state.busy,
                onClick = { withDraft { shareCode = RcNative.rooms.encode(it) } })
        }

        if (draft.formError != null) {
            Text(
                text = draft.formError!!,
                color = c.redText,
                style = settingsTextStyle(
                    fontSize = 12.sp,
                    lineHeight = 16.sp,
                ),
                modifier = Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
            )
        }

        HairlineDivider(modifier = Modifier.padding(start = 16.dp))

        val totalPeers = draft.peerLines().distinct().size

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .liquidPress(pressedScale = 0.985f) {
                    if (!state.busy) {
                        focus.clearFocus()
                        advancedSheetOpen = true
                    }
                }
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = if (en) "Advanced Nodes" else "高级节点",
                color = c.label,
                style = settingsTextStyle(
                    fontSize = 14.5.sp,
                    fontWeight = FontWeight.Medium,
                ),
                modifier = Modifier.weight(1f),
            )
            Text(
                text = if (en) "$totalPeers selected" else "已选 $totalPeers 个",
                color = c.label2,
                style = settingsTextStyle(fontSize = 13.sp),
                maxLines = 1,
            )
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = c.label3,
                modifier = Modifier.size(18.dp),
            )
        }

        HairlineDivider(modifier = Modifier.padding(start = 16.dp))

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                LiquidRowPillButton(
                    text = if (en) "Scan QR" else "扫码同步",
                    enabled = !state.busy,
                    onClick = onScan,
                )
                LiquidRowPillButton(
                    text = if (en) "Uninstall" else "卸载",
                    style = PillButtonStyle.Danger,
                    enabled = !state.busy,
                    onClick = {
                        focus.clearFocus()
                        onInstall(false)
                    },
                )
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AnimatedVisibility(
                    visible = showSaved,
                    enter = fadeIn(tween(120)),
                    exit = fadeOut(tween(300)),
                ) {
                    Text(
                        text = if (en) "Saved" else "已保存",
                        color = c.greenText,
                        style = settingsTextStyle(
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                        ),
                    )
                }
                LiquidRowPillButton(
                    text = if (isSaving) (if (en) "Saving…" else "保存中…") else (if (en) "Save & Apply" else "保存并应用"),
                    style = PillButtonStyle.Primary,
                    enabled = !state.busy,
                    onClick = {
                        focus.clearFocus()
                        saveDraft()
                    },
                )
            }
        }
    }

    shareCode?.let { code ->
        var copied by remember(code) { mutableStateOf(false) }
        val shape = RoundedCornerShape(24.dp)
        val cardBg = c.popBg.copy(alpha = 1f)
        val cardBorder = if (c.isDark) c.popBorder else c.separator
        Dialog(
            onDismissRequest = { shareCode = null },
            properties = DialogProperties(usePlatformDefaultWidth = false),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 24.dp),
                contentAlignment = Alignment.Center,
            ) {
                Column(
                    modifier = Modifier
                        .widthIn(max = 420.dp)
                        .fillMaxWidth()
                        .shadow(elevation = 16.dp, shape = shape)
                        .clip(shape)
                        .background(cardBg)
                        .border(1.dp, cardBorder, shape)
                        .padding(20.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Text(
                        text = if (en) "Room share code" else "房间分享码",
                        color = c.label,
                        style = settingsTextStyle(fontSize = 17.sp, fontWeight = FontWeight.SemiBold),
                    )
                    Text(
                        text = if (en) "Contains the room password. Share only with people you trust." else "含房间密码，请仅向受信任的人分享。",
                        color = c.label2,
                        style = settingsTextStyle(fontSize = 12.5.sp, lineHeight = 18.sp),
                    )
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(14.dp))
                            .background(c.bgField)
                            .padding(12.dp),
                    ) {
                        SelectionContainer {
                            Text(
                                text = code,
                                color = c.label,
                                style = settingsTextStyle(
                                    fontSize = 12.5.sp,
                                    lineHeight = 18.sp,
                                    fontFamily = FontFamily.Monospace,
                                ),
                            )
                        }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        LiquidRowPillButton(
                            text = if (copied) MobileUiStrings.commonCopied(!en) else (if (en) "Copy" else "复制"),
                            onClick = {
                                val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                                cm?.setPrimaryClip(ClipData.newPlainText("easytier_room_code", code))
                                copied = true
                            },
                        )
                        LiquidRowPillButton(
                            text = MobileUiStrings.commonClose(!en),
                            style = PillButtonStyle.Primary,
                            onClick = { shareCode = null },
                        )
                    }
                }
            }
        }
    }

    if (advancedSheetOpen) {
        EasyTierAdvancedNodesSheet(
            en = en,
            presets = draft.presets,
            selectedPublic = draft.selectedPublic,
            customPeers = draft.customPeers,
            customPeerError = draft.customPeerError,
            onTogglePublic = { url ->
                draft.selectedPublic = if (url in draft.selectedPublic) draft.selectedPublic - url else draft.selectedPublic + url
                draft.formError = null
            },
            onCustomPeersChange = {
                draft.customPeers = it
                draft.formError = null
                draft.customPeerError = null
            },
            onReset = {
                draft.selectedPublic = draft.presets.map { it.url }.toSet()
                draft.customPeers = ""
                draft.formError = null
                draft.customPeerError = null
            },
            onOpenRepo = {
                runCatching {
                    ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(EASYTIER_PLUGIN_REPO_URL)))
                }
            },
            onDone = {
                try {
                    RcNative.rooms.parsePeers(draft.peerLines())
                    draft.customPeerError = null
                    true
                } catch (e: RoomInputError) {
                    draft.customPeerError = inputMessage(e)
                    false
                }
            },
            onDismiss = { advancedSheetOpen = false },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun EasyTierAdvancedNodesSheet(
    en: Boolean,
    presets: List<EasyTierPublicPeer>,
    selectedPublic: Set<String>,
    customPeers: String,
    customPeerError: String?,
    onTogglePublic: (String) -> Unit,
    onCustomPeersChange: (String) -> Unit,
    onReset: () -> Unit,
    onOpenRepo: () -> Unit,
    onDone: () -> Boolean,
    onDismiss: () -> Unit,
) {
    val c = RcThemeColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val dismissAnimated: () -> Unit = {
        scope.launch { sheetState.hide() }.invokeOnCompletion {
            if (!sheetState.isVisible) onDismiss()
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = c.sheetBg.copy(alpha = 1f),
        scrimColor = c.sheetBackdrop,
        shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
        dragHandle = {
            Box(
                modifier = Modifier
                    .padding(top = 10.dp, bottom = 4.dp)
                    .width(36.dp)
                    .height(4.5.dp)
                    .clip(CircleShape)
                    .background(c.label3.copy(alpha = 0.55f)),
            )
        },
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(top = 6.dp, bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = if (en) "Advanced Nodes" else "高级节点",
                    color = c.label,
                    style = settingsTextStyle(
                        fontSize = 18.sp,
                        fontWeight = FontWeight.Bold,
                        letterSpacing = (-0.2).sp,
                    ),
                )
                Row(
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = MobileUiStrings.feedbackFbResetDefault(!en),
                        color = c.accent,
                        style = settingsTextStyle(
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                        ),
                        modifier = Modifier.liquidPress(pressedScale = 0.94f, onClick = onReset),
                    )
                    Box(
                        modifier = Modifier
                            .size(30.dp)
                            .clip(CircleShape)
                            .background(c.bgField)
                            .liquidPress(pressedScale = 0.9f, onClick = dismissAnimated),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Close,
                            contentDescription = MobileUiStrings.commonClose(!en),
                            tint = c.label2,
                            modifier = Modifier.size(15.dp),
                        )
                    }
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = if (en) "Public peers" else "公共节点（多选）",
                    color = c.label2,
                    style = settingsTextStyle(fontSize = 12.5.sp, fontWeight = FontWeight.Medium),
                )
                FlowRow(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    presets.forEach { preset ->
                        val on = preset.url in selectedPublic
                        val bg = if (on) c.accent.copy(alpha = 0.16f) else c.bgField
                        val stroke = if (on) c.accent.copy(alpha = 0.55f) else c.chipBorder
                        val fg = if (on) c.accent else c.label2
                        Box(
                            modifier = Modifier
                                .clip(CircleShape)
                                .background(bg)
                                .border(0.75.dp, stroke, CircleShape)
                                .liquidPress(pressedScale = 0.95f) { onTogglePublic(preset.url) }
                                .padding(horizontal = 12.dp, vertical = 7.dp),
                        ) {
                            Text(
                                text = if (en) preset.labelEn else preset.labelZh,
                                color = fg,
                                style = settingsTextStyle(
                                    fontSize = 12.5.sp,
                                    fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                                ),
                                maxLines = 1,
                            )
                        }
                    }
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = if (en) {
                        "Custom peers: separate addresses with spaces, commas, semicolons or new lines. Append #pubkey=<base64> to pin a key."
                    } else {
                        "自定义节点：空格、逗号、分号或换行分隔。可在地址末尾加 #pubkey=<base64> 指定公钥。"
                    },
                    color = c.label2,
                    style = settingsTextStyle(fontSize = 12.5.sp, fontWeight = FontWeight.Medium),
                )
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(14.dp))
                        .background(c.bgField)
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                ) {
                    if (customPeers.isEmpty()) {
                        Text(
                            text = "tcp://node.example:11010\nwss://node.example:11011/ws",
                            color = c.label3,
                            style = settingsTextStyle(
                                fontSize = 12.5.sp,
                                lineHeight = 18.sp,
                                fontFamily = FontFamily.Monospace,
                            ),
                        )
                    }
                    BasicTextField(
                        value = customPeers,
                        onValueChange = onCustomPeersChange,
                        textStyle = settingsTextStyle(
                            fontSize = 12.5.sp,
                            lineHeight = 18.sp,
                            fontFamily = FontFamily.Monospace,
                        ).copy(color = c.label),
                        cursorBrush = SolidColor(c.accent),
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 64.dp),
                    )
                }
                if (customPeerError != null) {
                    Text(
                        text = customPeerError,
                        color = c.redText,
                        style = settingsTextStyle(
                            fontSize = 12.sp,
                            lineHeight = 16.sp,
                        ),
                    )
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = if (en) {
                        "Bypass loopback traffic in your proxy. Restart app after reinstall."
                    } else {
                        "请让回环流量绕过代理。重装插件后需重启应用生效。"
                    },
                    color = c.label3,
                    style = settingsTextStyle(fontSize = 11.5.sp, lineHeight = 16.sp),
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(12.dp))
                Text(
                    text = "GitHub ↗",
                    color = c.accent,
                    style = settingsTextStyle(
                        fontSize = 12.5.sp,
                        fontWeight = FontWeight.Medium,
                    ),
                    modifier = Modifier.liquidPress(pressedScale = 0.94f, onClick = onOpenRepo),
                )
            }

            LiquidSheetButton(
                text = MobileUiStrings.kbmDone(!en),
                onClick = { if (onDone()) dismissAnimated() },
                primary = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

@Composable
private fun AutoUnlockPluginItem(
    devicesFlow: StateFlow<List<DeviceItem>>,
    vaultMeta: Map<String, UnlockVaultMeta>,
    onSave: (hostId: String, secret: String, isPin: Boolean, auto: Boolean, onResult: (Boolean) -> Unit) -> Boolean,
    onSetAuto: (hostId: String, auto: Boolean) -> Unit,
    onClear: (hostId: String) -> Unit,
) {
    val c = RcThemeColors.current
    val en = !LocalUiChinese.current
    var expanded by remember { mutableStateOf(false) }

    val savedCount = vaultMeta.size
    val subtitle = if (savedCount > 0) {
        if (en) "$savedCount saved" else "已配置 $savedCount 台"
    } else {
        if (en) "Not configured" else "未配置"
    }

    PluginExpandableRow(
        title = MobileUiStrings.securityAutoUnlock(!en),
        subtitle = subtitle,
        subtitleColor = if (savedCount > 0) c.greenText else c.label2,
        expanded = expanded,
        expandable = true,
        onToggleExpand = { expanded = !expanded },
    ) {
        AutoUnlockExpandedContent(
            devicesFlow = devicesFlow,
            vaultMeta = vaultMeta,
            en = en,
            onSave = onSave,
            onSetAuto = onSetAuto,
            onClear = onClear,
        )
    }
}

@Composable
private fun PluginInputRow(
    label: String,
    value: String,
    placeholder: String,
    onValueChange: (String) -> Unit,
    enabled: Boolean = true,
    isPassword: Boolean = false,
    passwordVisible: Boolean = false,
    onTogglePassword: (() -> Unit)? = null,
) {
    val c = RcThemeColors.current
    val focus = LocalFocusManager.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 50.dp)
            .padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = label,
            color = c.label,
            style = settingsTextStyle(
                fontSize = 14.5.sp,
                fontWeight = FontWeight.Medium,
            ),
            modifier = Modifier.widthIn(min = 76.dp),
        )
        Spacer(Modifier.width(10.dp))
        Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            if (value.isEmpty()) {
                Text(
                    text = placeholder,
                    color = c.label3,
                    style = settingsTextStyle(
                        fontSize = 14.5.sp,
                        textAlign = TextAlign.End,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            BasicTextField(
                value = value,
                onValueChange = { onValueChange(it.replace("\n", "")) },
                enabled = enabled,
                singleLine = true,
                textStyle = settingsTextStyle(
                    fontSize = 14.5.sp,
                    textAlign = TextAlign.End,
                ).copy(color = c.label),
                cursorBrush = SolidColor(c.accent),
                visualTransformation = if (isPassword) PasswordVisualTransformation() else VisualTransformation.None,
                keyboardOptions = KeyboardOptions(
                    keyboardType = if (isPassword) KeyboardType.Password else KeyboardType.Text,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (onTogglePassword != null) {
            Spacer(Modifier.width(6.dp))
            Box(
                modifier = Modifier
                    .size(34.dp)
                    .clip(CircleShape)
                    .liquidPress(pressedScale = 0.9f, onClick = onTogglePassword),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = if (passwordVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                    contentDescription = null,
                    tint = c.label2,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun AboutRow(
    version: String,
    phase: UpdatePhase,
    channel: UpdateChannel,
    onCheck: (UpdateChannel) -> Unit,
    onUpdateNow: () -> Unit,
    onCancel: () -> Unit,
    onRetry: () -> Unit,
    onInstall: () -> Unit,
    onOpenReleaseNotes: () -> Unit = {},
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    val subtitle = when (phase) {
        UpdatePhase.Idle -> "v$version"
        UpdatePhase.Checking -> MobileUiStrings.settingsUpdChecking(zh)
        is UpdatePhase.UpToDate -> {
            val curPre = isPrereleaseVersion(version)
            when (phase.channel) {
                UpdateChannel.STABLE -> if (curPre) {
                    MobileUiStrings.settingsUpdUpToDateOnPrerelease(zh)
                } else {
                    MobileUiStrings.settingsUpdUpToDateStable(zh)
                }
                UpdateChannel.PRERELEASE -> if (curPre) {
                    MobileUiStrings.settingsUpdUpToDatePrerelease(zh)
                } else {
                    MobileUiStrings.settingsUpdUpToDate(zh)
                }
            }
        }
        is UpdatePhase.Available -> {
            val prefix = if (phase.m.isPrerelease) {
                MobileUiStrings.settingsUpdFoundPrereleasePrefix(zh)
            } else {
                MobileUiStrings.settingsUpdFoundStablePrefix(zh)
            }
            val note = phase.m.notes.lineSequence().firstOrNull()?.trim().orEmpty()
            if (note.isEmpty()) "$prefix${phase.m.version}" else "$prefix${phase.m.version} · $note"
        }
        is UpdatePhase.Downloading -> {
            val mb = { b: Long -> "%.1f".format(b / 1e6) }
            if (phase.total > 0) {
                val pct = (phase.done * 100 / phase.total).coerceIn(0, 100)
                if (!zh) {
                    "${MobileUiStrings.settingsUpdDownloadingPrefix(zh)}${phase.m.version} · $pct% (${mb(phase.done)} / ${mb(phase.total)} MB)"
                } else {
                    "${MobileUiStrings.settingsUpdDownloadingPrefix(zh)}${phase.m.version} · $pct%（${mb(phase.done)} / ${mb(phase.total)} MB）"
                }
            } else {
                if (!zh) {
                    "${MobileUiStrings.settingsUpdDownloadingPrefix(zh)}${phase.m.version} (${mb(phase.done)} MB)…"
                } else {
                    "${MobileUiStrings.settingsUpdDownloadingPrefix(zh)}${phase.m.version}（${mb(phase.done)} MB）…"
                }
            }
        }
        is UpdatePhase.Ready -> "v${phase.m.version}${MobileUiStrings.settingsUpdReadySuffix(zh)}"
        is UpdatePhase.Failed -> "${MobileUiStrings.settingsUpdFailedPrefix(zh)}${phase.message}"
    }

    SettingsRow(
        title = "Remote Control",
        subtitle = subtitle,
        subtitleColor = if (phase is UpdatePhase.Failed) c.redText else c.label2,
        onClick = onOpenReleaseNotes,
    ) {
        when (phase) {
            UpdatePhase.Idle -> UpdateCheckSplitButton(
                text = MobileUiStrings.settingsUpdCheckBtn(zh),
                channel = channel,
                onPrimaryClick = { onCheck(channel) },
                onSelectChannel = onCheck,
            )
            UpdatePhase.Checking -> LiquidRowPillButton(
                text = MobileUiStrings.settingsUpdCheckingBtn(zh),
                enabled = false,
                onClick = {},
            )
            is UpdatePhase.UpToDate -> UpdateCheckSplitButton(
                text = MobileUiStrings.settingsUpdRecheckBtn(zh),
                channel = channel,
                onPrimaryClick = { onCheck(channel) },
                onSelectChannel = onCheck,
            )
            is UpdatePhase.Available -> LiquidRowPillButton(
                text = MobileUiStrings.settingsUpdNowBtn(zh),
                style = PillButtonStyle.Primary,
                onClick = onUpdateNow,
            )
            is UpdatePhase.Downloading -> if (phase.cancelling) {
                LiquidRowPillButton(
                    text = if (!zh) "Cancelling…" else "取消中…",
                    enabled = false,
                    onClick = {},
                )
            } else {
                LiquidRowPillButton(
                    text = MobileUiStrings.commonCancel(zh),
                    onClick = onCancel,
                )
            }
            is UpdatePhase.Ready -> LiquidRowPillButton(
                text = MobileUiStrings.settingsUpdInstallBtn(zh),
                style = PillButtonStyle.Primary,
                onClick = onInstall,
            )
            is UpdatePhase.Failed -> UpdateCheckSplitButton(
                text = MobileUiStrings.commonRetry(zh),
                channel = channel,
                onPrimaryClick = onRetry,
                onSelectChannel = onCheck,
            )
        }
    }
}

@Composable
private fun UpdateCheckSplitButton(
    text: String,
    channel: UpdateChannel,
    onPrimaryClick: () -> Unit,
    onSelectChannel: (UpdateChannel) -> Unit,
) {
    val c = RcThemeColors.current
    val zh = LocalUiChinese.current
    var expanded by remember { mutableStateOf(false) }

    Box {
        LiquidRowSplitPillButton(
            text = text,
            onClick = onPrimaryClick,
            onDropdownClick = { expanded = true },
        )
        DropdownMenu(
            expanded = expanded,
            onDismissRequest = { expanded = false },
            offset = DpOffset(x = 0.dp, y = 4.dp),
            containerColor = Color.Transparent,
            shadowElevation = 0.dp,
            tonalElevation = 0.dp,
        ) {
            val popShape = RoundedCornerShape(18.dp)
            val popFill = if (c.isDark) {
                Brush.verticalGradient(listOf(Color(0xF5252730), Color(0xF01B1C23)))
            } else {
                Brush.verticalGradient(listOf(Color(0xFCFFFFFF), Color(0xF7F7F8FC)))
            }
            val popRim = Brush.linearGradient(
                0.0f to c.rimHi,
                0.35f to c.rimMid,
                0.65f to Color.Transparent,
                1.0f to c.rimLo,
            )
            Box(
                modifier = Modifier
                    .widthIn(min = 228.dp, max = 268.dp)
                    .shadow(
                        elevation = 16.dp,
                        shape = popShape,
                        ambientColor = if (c.isDark) Color(0x99000000) else Color(0x2E19243E),
                        spotColor = if (c.isDark) Color(0x99000000) else Color(0x2E19243E),
                    )
                    .clip(popShape)
                    .background(popFill)
                    .border(width = 0.9.dp, brush = popRim, shape = popShape),
            ) {
                Column(modifier = Modifier.padding(6.dp)) {
                    UpdateChannelMenuItem(
                        title = MobileUiStrings.settingsUpdChannelPrerelease(zh),
                        description = MobileUiStrings.settingsUpdChannelPrereleaseDesc(zh),
                        selected = channel == UpdateChannel.PRERELEASE,
                        onClick = {
                            expanded = false
                            onSelectChannel(UpdateChannel.PRERELEASE)
                        },
                    )
                    UpdateChannelMenuItem(
                        title = MobileUiStrings.settingsUpdChannelStable(zh),
                        description = MobileUiStrings.settingsUpdChannelStableDesc(zh),
                        selected = channel == UpdateChannel.STABLE,
                        onClick = {
                            expanded = false
                            onSelectChannel(UpdateChannel.STABLE)
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun UpdateChannelMenuItem(
    title: String,
    description: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val c = RcThemeColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .liquidPress(pressedScale = 0.97f, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            modifier = Modifier
                .padding(top = 2.dp)
                .size(16.dp),
            contentAlignment = Alignment.Center,
        ) {
            if (selected) {
                Icon(
                    imageVector = Icons.Rounded.Check,
                    contentDescription = null,
                    tint = c.accent,
                    modifier = Modifier.size(15.dp),
                )
            }
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = title,
                color = c.label,
                style = settingsTextStyle(
                    fontSize = 13.5.sp,
                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                ),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = description,
                color = c.label2,
                style = settingsTextStyle(
                    fontSize = 11.5.sp,
                    lineHeight = 15.sp,
                ),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
