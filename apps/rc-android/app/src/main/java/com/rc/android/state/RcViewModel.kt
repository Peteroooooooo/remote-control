package com.rc.android.state

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioManager
import android.media.AudioTrack
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.app.NotificationCompat
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.rc.android.MainActivity
import com.rc.android.R
import com.rc.android.audio.AudioPlayer
import com.rc.android.input.ExternalMouseState
import com.rc.android.input.GamepadController
import com.rc.android.input.KbmBlankTapMode
import com.rc.android.input.KbmCameraMode
import com.rc.android.input.KbmControl
import com.rc.android.input.KbmGyroMode
import com.rc.android.input.KbmImportResult
import com.rc.android.input.KbmPillPos
import com.rc.android.input.KbmPillPositions
import com.rc.android.input.KbmProfile
import com.rc.android.input.VirtualKbmCodec
import com.rc.android.input.VirtualKbmStore
import com.rc.android.model.AppLanguage
import com.rc.android.model.AppLayer
import com.rc.android.model.AudioState
import com.rc.android.model.CursorGlyph
import com.rc.android.model.DeviceItem
import com.rc.android.model.FeedbackPrefs
import com.rc.android.model.GDRIVER_FAILED
import com.rc.android.model.GDRIVER_INSTALLED
import com.rc.android.model.GDRIVER_NOT_INSTALLED
import com.rc.android.model.GDRIVER_UNKNOWN
import com.rc.android.model.FullscreenOrientation
import com.rc.android.model.GamepadState
import com.rc.android.model.HINT_NO_DISPLAY
import com.rc.android.model.HostCursor
import com.rc.android.model.CursorVisualState
import com.rc.android.model.HubAssetsState
import androidx.compose.ui.graphics.ImageBitmap
import com.rc.android.ui.MobileUiStrings
import com.rc.android.ui.fileTargetUnavailable
import com.rc.android.ui.fileTransferError
import com.rc.android.ui.localizeNativeMessage
import com.rc.android.ui.usesChinese
import com.rc.android.ui.DockIconAsset
import com.rc.android.model.LiveStats
import com.rc.android.model.MonitorInfo
import com.rc.android.model.NetworkCheckItem
import com.rc.android.model.NetworkCheckLevel
import com.rc.android.model.NetworkCheckPhase
import com.rc.android.model.NetworkCheckReport
import com.rc.android.model.RelaySettings
import com.rc.android.model.PasteFeedback
import com.rc.android.model.PhoneDisplaySpec
import com.rc.android.model.QualityPrefs
import com.rc.android.model.RcUiState
import com.rc.android.model.RunningWindowItem
import com.rc.android.model.SessionPhase
import com.rc.android.model.StreamMeta
import com.rc.android.model.ThemeMode
import com.rc.android.model.TouchMode
import com.rc.android.ui.DockIconNormalizer
import com.rc.android.model.VDRIVER_INSTALLED
import com.rc.android.model.VdisplayPref
import com.rc.android.model.normalizePhoneDisplaySpec
import com.rc.android.nativebridge.NativeCallback
import com.rc.android.nativebridge.RcNative
import com.rc.android.nativebridge.extractJsonU64
import com.rc.android.update.AppUpdater
import com.rc.android.video.VideoDecoder
import androidx.core.content.IntentCompat
import kotlin.coroutines.coroutineContext
import kotlin.math.roundToInt
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.stateIn
import java.io.File
import java.lang.ref.WeakReference
import java.nio.file.Files
import java.nio.file.LinkOption
import java.util.UUID
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.update
import org.json.JSONArray
import com.rc.android.model.EasyTierOp
import com.rc.android.model.EasyTierRoom
import com.rc.android.nativebridge.toRoomJson
import org.json.JSONObject
import java.net.Inet4Address
import java.net.Inet6Address
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong


internal data class FileTransferSnapshot(
    val jobId: String,
    val peerId: String,
    val direction: String,
    val phase: String,
    val title: String,
    val filesDone: Int,
    val filesTotal: Int,
    val bytesDone: Long,
    val bytesTotal: Long,
    val speedBps: Double,
    val etaSecs: Long?,
    val primarySavedPath: String?,
    val savedDir: String?,
    val errorMessage: String?,
    val canRetry: Boolean,
    val canCancel: Boolean,
    val updatedAtMs: Long,
    val progressLine: String,
    val savedFilePaths: List<String>? = null,
) {
    val isActive: Boolean get() = phase == "Preparing" || phase == "Transferring" || phase == "Reconnecting"
    val isTerminal: Boolean get() = phase == "Completed" || phase == "Received" || phase == "Cancelled" || phase == "Failed"
    val isReceive: Boolean get() = direction == "Receive"
    fun canOpenRemoteDirectory(activePeerId: String?) =
        direction == "Send" && phase == "Completed" && peerId == activePeerId
    val progressFraction: Float
        get() = when {
            bytesTotal > 0L -> (bytesDone.toDouble() / bytesTotal.toDouble()).toFloat().coerceIn(0f, 1f)
            phase == "Completed" -> 1f
            else -> 0f
        }
}

internal fun FileTransferSnapshot.publishedView(publication: FileTransferSnapshot?, zh: Boolean): FileTransferSnapshot =
    publication ?: if (isReceive && phase == "Completed")
        copy(phase = "Received", progressLine = if (zh) "已接收，未确认发布到下载" else "Received; publication to Downloads not confirmed")
    else this

internal fun parseFileTransferSnapshots(json: String): List<FileTransferSnapshot> {
    val arr = JSONArray(json)
    val out = ArrayList<FileTransferSnapshot>(arr.length())
    for (i in 0 until arr.length()) {
        val obj = arr.optJSONObject(i) ?: continue
        fun optStr(key: String): String? =
            if (obj.isNull(key)) null else obj.optString(key).takeIf { it.isNotEmpty() }
        out += FileTransferSnapshot(
            jobId = obj.optString("job_id"),
            peerId = obj.optString("peer_id"),
            direction = obj.optString("direction"),
            phase = obj.optString("phase"),
            title = obj.optString("title"),
            filesDone = obj.optInt("files_done", 0),
            filesTotal = obj.optInt("files_total", 0),
            bytesDone = obj.optLong("bytes_done", 0L),
            bytesTotal = obj.optLong("bytes_total", 0L),
            speedBps = obj.optDouble("speed_bps", 0.0),
            etaSecs = if (obj.isNull("eta_secs")) null else obj.optLong("eta_secs"),
            primarySavedPath = optStr("primary_saved_path"),
            savedFilePaths = obj.optJSONArray("saved_file_paths")?.let { paths -> List(paths.length()) { paths.getString(it) } },
            savedDir = optStr("saved_dir"),
            errorMessage = optStr("error_message"),
            canRetry = obj.optBoolean("can_retry", false),
            canCancel = obj.optBoolean("can_cancel", false),
            updatedAtMs = obj.optLong("updated_at_ms", 0L),
            progressLine = obj.optString("progress_line"),
        )
    }
    return out
}

internal data class TransferNotificationState(
    val title: String,
    val text: String,
    val progress: Int,
    val max: Int,
    val indeterminate: Boolean,
)

internal fun buildTransferNotificationState(
    transfers: List<FileTransferSnapshot>,
    zh: Boolean,
): TransferNotificationState? {
    val active = transfers.filter { it.isActive }
    if (active.isEmpty()) return null
    val primary = active.first()
    val baseTitle = primary.title.ifBlank { MobileUiStrings.filesFileSending(zh) }
    val title = if (active.size > 1) "$baseTitle (+${active.size - 1})" else baseTitle
    val line = primary.progressLine.ifBlank { MobileUiStrings.filesFileNotification(zh) }
    val text = if (primary.phase == "Reconnecting") "${MobileUiStrings.filesFileReconnecting(zh)} · $line" else line
    val hasBytes = primary.bytesTotal > 0L
    val max = if (hasBytes) 1000 else 0
    val progress = if (hasBytes) ((primary.bytesDone * 1000L) / primary.bytesTotal).toInt().coerceIn(0, 1000) else 0
    return TransferNotificationState(
        title = title,
        text = text,
        progress = progress,
        max = max,
        indeterminate = !hasBytes,
    )
}

internal fun shouldEmitTransferNotification(
    previous: TransferNotificationState?,
    next: TransferNotificationState?,
    nowMs: Long,
    lastEmitMs: Long,
    minIntervalMs: Long = 1000L,
): Boolean {
    if (previous == next) return false
    if (previous == null || next == null) return true
    if (previous.title != next.title || previous.indeterminate != next.indeterminate) return true
    return nowMs - lastEmitMs >= minIntervalMs
}

internal fun mediaStoreRelativePath(relDir: String?): String {
    val clean = relDir?.replace('\\', '/')?.trim('/')
    return if (clean.isNullOrEmpty()) "Download/RemoteControl/" else "Download/RemoteControl/$clean/"
}

internal data class SavedFile(val name: String, val uri: Uri)
internal data class SharedItems(val files: List<Uri>, val text: String?)
internal data class ReceivedText(val peer: String, val job: String, val id: String, val text: String,
                                val updatedAtMs: Long = System.currentTimeMillis()) {
    val token = UUID.randomUUID().toString()
    val notificationTag get() = job + id
    val isLink = isWebLink(text)
}

@Suppress("UNUSED_PARAMETER")
internal fun shouldNotifyText(inForeground: Boolean, layer: AppLayer): Boolean =
    !inForeground

internal fun List<ReceivedText>.notificationText(token: String?, keyguardLocked: Boolean?): ReceivedText? =
    if (keyguardLocked == false) firstOrNull { it.token == token } else null

internal fun isWebLink(text: String): Boolean {
    val uri = try { java.net.URI(text) } catch (_: java.net.URISyntaxException) { return false }
    return (uri.scheme.equals("https", true) || uri.scheme.equals("http", true)) &&
        !uri.host.isNullOrEmpty() && uri.rawUserInfo == null && !uri.rawAuthority.endsWith(':') &&
        uri.port != 0 && uri.port <= 65535 && text.none { it.isWhitespace() || it.isISOControl() }
}

internal fun validTransferText(text: String): Boolean =
    text.isNotBlank() && '\u0000' !in text && text.length <= 65536 &&
        text.toByteArray().size <= 64 * 1024 && Charsets.UTF_8.newEncoder().canEncode(text)

internal fun sharedText(action: String?, hasStreams: Boolean, extra: Any?, clip: List<CharSequence>): String? {
    if (hasStreams || (action != Intent.ACTION_SEND && action != Intent.ACTION_SEND_MULTIPLE)) return null
    val lines = when {
        extra is CharSequence -> listOf(extra)
        action == Intent.ACTION_SEND_MULTIPLE && extra is List<*> -> extra.filterIsInstance<CharSequence>()
        else -> emptyList()
    }.ifEmpty { clip }
    return lines.takeIf { it.isNotEmpty() }?.joinToString("\n")
}

internal fun fileMime(name: String): String =
    if (name.endsWith(".apk", ignoreCase = true)) "application/vnd.android.package-archive"
    else android.webkit.MimeTypeMap.getSingleton()
        .getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

internal fun transferFileName(displayName: String?): String {
    val base = displayName?.substringAfterLast('/')?.substringAfterLast('\\').orEmpty()
    val name = buildString(base.length) {
        for (ch in base) append(if (ch == ':' || ch.isISOControl()) '_' else ch)
    }
    return name.takeUnless { it.isBlank() || it == "." || it == ".." } ?: "file"
}

internal fun clearTransferCache(directory: File, idle: Boolean) {
    val root = directory.toPath()
    if (!idle || !Files.isDirectory(root, LinkOption.NOFOLLOW_LINKS)) return
    Files.walk(root).use { paths ->
        paths.skip(1).sorted(Comparator.reverseOrder()).forEach { Files.deleteIfExists(it) }
    }
}

private suspend fun copyStream(src: java.io.InputStream, out: java.io.OutputStream) {
    val buffer = ByteArray(64 * 1024)
    while (true) {
        coroutineContext.ensureActive()
        val count = src.read(buffer)
        if (count < 0) break
        out.write(buffer, 0, count)
    }
}

internal fun isUiForeground(
    ownerPresent: Boolean,
    ownerInForeground: Boolean,
    selfInForeground: Boolean,
    selfCleared: Boolean,
): Boolean = if (ownerPresent) ownerInForeground else (selfInForeground && !selfCleared)

internal fun shouldPublishReceived(pendingDir: String?, list: List<FileTransferSnapshot>): Boolean =
    pendingDir != null && list.none { it.isReceive && !it.isTerminal }

internal fun savedBatchFiles(root: File, paths: List<String>): List<File> = paths.map { path ->
    val file = File(path)
    require(file.isAbsolute && file.canonicalFile == file && file.toPath().startsWith(root.toPath()) && file.isFile)
    file
}

private suspend fun publishReceivedToDownloads(ctx: Context, snap: FileTransferSnapshot): SavedFile {
    val root = File(ctx.filesDir, "RemoteControl").canonicalFile
    require(snap.savedDir?.let { File(it).canonicalFile } == root)
    val files = savedBatchFiles(root, requireNotNull(snap.savedFilePaths))
    require(files.isNotEmpty())
    val resolver = ctx.contentResolver
    var firstSaved: SavedFile? = null
    for (file in files) {
        val relParent = file.parentFile?.relativeTo(root)?.path?.takeUnless { it.isEmpty() || it == "." }
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
            put(MediaStore.MediaColumns.MIME_TYPE, fileMime(file.name))
            put(MediaStore.MediaColumns.RELATIVE_PATH, mediaStoreRelativePath(relParent))
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = requireNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values))
        try {
            file.inputStream().use { src ->
                requireNotNull(resolver.openOutputStream(uri)).use { out -> copyStream(src, out) }
            }
            check(resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null) == 1)
            if (firstSaved == null) firstSaved = SavedFile(file.name, uri)
        } catch (e: Exception) {
            runCatching { resolver.delete(uri, null, null) }
            throw e
        }
    }
    files.forEach { it.delete() }
    return requireNotNull(firstSaved)
}

private val SessionPhase.ended: Boolean
    get() = this == SessionPhase.Disconnected || this == SessionPhase.Error

internal fun RcUiState.withDecodedFrame(activeToken: Long, frameToken: Long, width: Int, height: Int): RcUiState =
    if (frameToken != activeToken || sessionPhase.ended) this
    else copy(hasFirstFrame = true, streamMeta = streamMeta.copy(width = width, height = height, hasStreamSize = true))

internal fun RcUiState.withStreamInfo(info: JSONObject): RcUiState {
    if (sessionPhase.ended) return this
    val w = info.optInt("width")
    val h = info.optInt("height")
    // Once live, only the decoded frame changes the rendered size (no stretching on monitor switches).
    val useInfoSize = !hasFirstFrame && w > 0 && h > 0
    return copy(streamMeta = StreamMeta(
        width = if (useInfoSize) w else streamMeta.width,
        height = if (useInfoSize) h else streamMeta.height,
        hasStreamSize = useInfoSize || streamMeta.hasStreamSize,
        encoder = info.optString("encoder"),
        fps = info.optInt("fps"),
        maxKbps = info.optInt("max_kbps"),
        softwareEncoder = info.optBoolean("software_encoder", false),
    ))
}

data class ImeTargetEvent(val token: Long, val seq: Long, val open: Boolean, val x: Float, val y: Float, val openedBar: Boolean)

class RcViewModel : ViewModel(), NativeCallback {
    private val _ui = MutableStateFlow(RcUiState())
    val ui: StateFlow<RcUiState> = _ui.asStateFlow()

    // Updated at 4–60 Hz, so they live outside [ui]: only the views showing them recompose.
    private val _devices = MutableStateFlow<List<DeviceItem>>(emptyList())
    val devices = _devices.asStateFlow()
    private val _hubAssets = MutableStateFlow(HubAssetsState())
    val hubAssets = _hubAssets.asStateFlow()
    private val _cursorVisual = MutableStateFlow(CursorVisualState())
    val cursorVisual = _cursorVisual.asStateFlow()
    private val _liveStats = MutableStateFlow(LiveStats())
    val liveStats: StateFlow<LiveStats> = _liveStats.asStateFlow()
    private val _hostCursor = MutableStateFlow(HostCursor())
    val hostCursor: StateFlow<HostCursor> = _hostCursor.asStateFlow()
    private val _virtualKbmProfiles = MutableStateFlow<List<KbmProfile>>(emptyList())
    val virtualKbmProfiles: StateFlow<List<KbmProfile>> = _virtualKbmProfiles.asStateFlow()
    private val _virtualKbmPillPositions = MutableStateFlow(KbmPillPositions())
    val virtualKbmPillPositions: StateFlow<KbmPillPositions> = _virtualKbmPillPositions.asStateFlow()
    private val _deletedKbmProfileName = MutableStateFlow<String?>(null)
    val deletedKbmProfileName: StateFlow<String?> = _deletedKbmProfileName.asStateFlow()
    @Volatile
    private var kbmStore: VirtualKbmStore? = null
    @Volatile
    internal var liveSurface: com.rc.android.ui.LiveInputSurface? = null
    internal val viewerInPip = androidx.compose.runtime.mutableStateOf(false)
    private val clearDeletedKbmName = Runnable { _deletedKbmProfileName.value = null }

    private val mainHandler = Handler(Looper.getMainLooper())
    private val ioExecutor = Executors.newCachedThreadPool { r ->
        Thread(r, "rc-ui-io").apply { isDaemon = true }
    }
    /** Foreground/background reach the engine in the order they happened. */
    private val lifecycleExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "rc-lifecycle").apply { isDaemon = true }
    }
    private val lifecycleDispatcher = lifecycleExecutor.asCoroutineDispatcher()
    /** Serializes audio control JNI calls so rapid volume drags and option taps stay ordered. */
    private val audioExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "rc-audio-ctrl").apply { isDaemon = true }
    }
    /** Serializes session/view control JNI calls so connect/disconnect, focus, watch-windows, and quality stay ordered. */
    private val sessionCtrlExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "rc-session-ctrl").apply { isDaemon = true }
    }
    /** Decodes icon/thumbnail PNGs: the native thread that delivers them also forwards input. */
    private val imageExecutor = Executors.newSingleThreadScheduledExecutor { r ->
        Thread(r, "rc-image-decode").apply { isDaemon = true }
    }

    // Mutable caches stay under this lock; Compose receives immutable snapshots.
    private val visualLock = Any()
    private val glyphs = LinkedHashMap<Int, CursorGlyph>(64, 0.75f, true)
    private val icons = LinkedHashMap<String, ImageBitmap>(64, 0.75f, true)
    private val docks = LinkedHashMap<String, DockIconAsset>(64, 0.75f, true)
    private val thumbs = LinkedHashMap<Long, ImageBitmap>(32, 0.75f, true)
    private val pendingThumbs = LinkedHashMap<Long, ByteArray>()
    private var thumbWorkerActive = false
    private var decodingThumb: Long? = null
    private var hubAssetsPending = false
    private val publishHubAssets = Runnable {
        synchronized(visualLock) {
            hubAssetsPending = false
            if (!cleared) _hubAssets.value = HubAssetsState(icons.toMap(), docks.toMap(), thumbs.toMap())
        }
    }

    // All callers hold visualLock; one snapshot includes every decode since the last flush.
    private fun scheduleHubAssets() {
        if (!cleared && !hubAssetsPending) {
            hubAssetsPending = true
            imageExecutor.schedule(publishHubAssets, 40L, TimeUnit.MILLISECONDS)
        }
    }

    private var cursorSelection = 0L
    private var localCursorOverride = false

    private fun <K, V> LinkedHashMap<K, V>.putLimited(key: K, value: V, limit: Int) {
        put(key, value)
        if (size > limit) keys.iterator().run { next(); remove() }
    }

    private fun beginSessionGeneration(): Long = synchronized(visualLock) {
        val token = sessionGen.incrementAndGet()
        fullscreenQualityAt = 0L
        mainHandler.removeCallbacks(fullscreenQuality)
        mainHandler.removeCallbacks(privacyTimeout)
        glyphs.clear()
        icons.clear()
        docks.clear()
        thumbs.clear()
        pendingThumbs.clear()
        thumbWorkerActive = false
        decodingThumb = null
        localCursorOverride = false
        _cursorVisual.value = CursorVisualState()
        _hubAssets.value = HubAssetsState()
        token
    }

    internal fun trackpadRevealedCursor() = synchronized(visualLock) {
        localCursorOverride = !_cursorVisual.value.cursorVisible
    }

    private fun decodeImage(block: () -> Unit) {
        synchronized(visualLock) {
            if (!cleared) imageExecutor.execute(block)
        }
    }

    private val audioPlayer = AudioPlayer {
        viewModelScope.launch(lifecycleDispatcher) { refreshAudioDeviceRate() }
    }
    private val sessionGen = AtomicLong(0L)
    // The native IME emits chord text synchronously on the submitting editor's thread.
    internal var activeKeyboard: com.rc.android.ui.KeyboardBinding? = null
        private set

    internal fun bindInput(binding: com.rc.android.ui.KeyboardBinding?) {
        activeKeyboard = binding
        if (binding == null) {
            // Retire pending analog frames and held buttons before another screen can use the controller.
            gamepadController?.disconnectAll()
        } else if (_ui.value.virtualGamepadOpen) {
            gamepadController?.setVirtualActive(true)
        }
    }

    internal fun keyboardAllowed(token: Long) =
        _ui.value.allowsKeyboard(token, sessionGen.get(), !cleared && appInForeground)

    internal fun interactiveVideo() = _ui.value.interactiveVideo &&
        !viewerInPip.value && sharedItems.value == null && textPreview.value == null

    private val imeTargetEvents = MutableSharedFlow<ImeTargetEvent>()
    val imeTargets = imeTargetEvents.asSharedFlow()

    // Called on the UI thread only. Zero is reserved for the viewer's local route reset.
    fun sendImeProbe(x: Float, y: Float): Long? {
        val st = _ui.value
        if (!appInForeground || st.layer != AppLayer.Fullscreen || st.sessionPhase != SessionPhase.Connected) return null
        imeSeq = if (imeSeq == 0xffff_ffffL) 1L else imeSeq + 1
        return imeSeq.takeIf { RcNative.imeTap(sessionGen.get(), RcNative.IME_PROBE, it, x, y) }
    }

    private fun handleImeTarget(sessionToken: Long, seq: Long, effect: JSONObject?) {
        if (sessionGen.get() != sessionToken || (seq != 0L && effect == null)) return
        val event = ImeTargetEvent(sessionToken, seq, effect?.optBoolean("open") == true,
            effect?.optDouble("x", 0.0)?.toFloat() ?: 0f, effect?.optDouble("y", 0.0)?.toFloat() ?: 0f,
            effect?.optBoolean("opened_bar") == true)
        viewModelScope.launch(Dispatchers.Main.immediate) {
            if (sessionGen.get() == sessionToken) imeTargetEvents.emit(event)
        }
    }

    private var clipboardSync: ClipboardSyncManager? = null

    private fun canSendClipboard(token: Long) =
        sessionGen.get() == token && appInForeground && _ui.value.sessionPhase == SessionPhase.Connected

    fun clipboardFocus(focused: Boolean) { clipboardSync?.focus(focused) }

    private fun handleClipboard(sessionToken: Long, format: Int, fingerprint: ULong, data: ByteArray) {
        if (sessionGen.get() != sessionToken) return
        mainHandler.post {
            if (sessionGen.get() == sessionToken) clipboardSync?.remote(sessionToken, format, fingerprint, data)
        }
    }

    @Volatile
    private var appInForeground = true
    // UI monitor selection is optimistic; do not touch it until the host confirms the target.
    @Volatile private var confirmedTouchMonitor = -1

    @Volatile
    private var initialized = false

    private var appContext: Context? = null
    private lateinit var roomStore: EasyTierRoomStore
    private var appUpdater: AppUpdater? = null

    internal val sharedItems = MutableStateFlow<SharedItems?>(null)
    internal val fileTransfers: StateFlow<List<FileTransferSnapshot>> get() = Companion.fileTransfers
    internal val lastReceivedFile = MutableStateFlow<SavedFile?>(null)
    internal val textPreview = MutableStateFlow<ReceivedText?>(null)
    private val fileUiChinese get() = ui.value.appLanguage.usesChinese()

    @Suppress("DEPRECATION")
    fun handleTransferIntent(context: Context, intent: Intent) {
        when (intent.action) {
            SessionService.VIEW_TEXT, SessionService.COPY_TEXT, SessionService.OPEN_TEXT -> {
                if (intent.component?.className != "${context.packageName}.TextAction") return
                val item = receivedTexts.value.notificationText(
                    intent.identifier, context.getSystemService(android.app.KeyguardManager::class.java)?.isKeyguardLocked,
                ) ?: return
                if (intent.action == SessionService.VIEW_TEXT) textPreview.value = item
                else useText(context, item, open = intent.action == SessionService.OPEN_TEXT)
                return
            }
            Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE -> Unit
            else -> return
        }
        sharedItems.value = null
        val share = try {
            val streams = if (intent.action == Intent.ACTION_SEND) {
                listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
            } else IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            val clip = intent.clipData?.let { data -> List(data.itemCount) { data.getItemAt(it) } }.orEmpty()
            val supplied = streams.ifEmpty { clip.mapNotNull { it.uri } }
            val files = supplied.filter {
                it.scheme == "content" && it.authority?.substringAfterLast('@') != "${context.packageName}.update"
            }.distinct()
            val hasStreams = streams.isNotEmpty() || supplied.any { it.scheme == "content" }
            val text = sharedText(intent.action, hasStreams, intent.extras?.get(Intent.EXTRA_TEXT), clip.mapNotNull {
                it.text ?: it.uri?.toString()?.takeIf(::isWebLink)
            })
            SharedItems(files, text)
        } catch (_: RuntimeException) {
            showToast(MobileUiStrings.filesFileUnreadable(fileUiChinese))
            return
        }
        when {
            share.text != null && !validTransferText(share.text) -> showToast(MobileUiStrings.filesTextInvalid(fileUiChinese))
            share.text == null && share.files.isEmpty() -> showToast(MobileUiStrings.filesFileNoItems(fileUiChinese))
            else -> sharedItems.value = share
        }
    }

    internal fun useText(context: Context, item: ReceivedText, open: Boolean) {
        if (item !in receivedTexts.value || (open && !item.isLink)) return
        try {
            if (open) {
                context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(item.text).normalizeScheme()))
            } else {
                requireNotNull(context.getSystemService(ClipboardManager::class.java)).setPrimaryClip(ClipData.newPlainText("text", item.text))
            }
        } catch (_: RuntimeException) {
            showToast(MobileUiStrings.filesTextActionFailed(fileUiChinese))
            return
        }
        receivedTexts.value -= item
        syncTextRows()
        if (textPreview.value == item) textPreview.value = null
        SessionService.cancelText(context, item.notificationTag)
    }

    internal fun dismissText(context: Context, item: ReceivedText) {
        if (item !in receivedTexts.value) return
        receivedTexts.value -= item
        syncTextRows()
        if (textPreview.value?.id == item.id) textPreview.value = null
        SessionService.cancelText(context, item.notificationTag)
    }

    private fun handleFilePending(json: String) {
        val value = try { JSONObject(json) } catch (_: Exception) { return }
        if (value.optString("type") != "text") return
        val peer = value.optString("peer").takeIf { it.isNotEmpty() } ?: return
        val text = value.optString("text").takeIf { it.isNotEmpty() } ?: return
        val ts = value.optLong("updated_at_ms", System.currentTimeMillis()).toString()
        val item = ReceivedText(peer = peer, job = ts, id = UUID.randomUUID().toString(), text = text, updatedAtMs = ts.toLong())
        mainHandler.post { queueReceivedTexts(listOf(item)) }
    }

    private fun activeUiForeground(): Boolean {
        val owner = fileOwner?.get()
        return isUiForeground(owner != null, owner?.let { it.appInForeground && !it.cleared } == true, appInForeground, cleared)
    }

    private fun queueReceivedTexts(items: List<ReceivedText>) {
        receivedTexts.value += items
        syncTextRows()
        val layer = fileUi?.ui?.value?.layer ?: ui.value.layer
        if (shouldNotifyText(activeUiForeground(), layer)) {
            items.forEach { notifyText(it.peer, it.notificationTag, it) }
        }
    }

    private fun syncTextRows() {
        RcNative.dispatch("ui_file_texts") {
            put("texts", JSONArray().apply { receivedTexts.value.forEach {
                put(JSONObject().put("id", it.id).put("updated_at_ms", it.updatedAtMs))
            } })
        }
    }

    private fun applyFileRows(rows: JSONArray) {
        val order = List(rows.length()) { i -> rows.getJSONArray(i).let { it.getString(0) to it.getString(1) } }
        fileRowOrder.value = order
    }

    private fun notifyText(peer: String, tag: String, item: ReceivedText?) {
        val name = devices.value.firstOrNull { it.id == peer }?.name ?: peer.take(8)
        appContext?.let { SessionService.notifyText(it, fileUiChinese, name, tag, item) }
    }

    internal fun cancelFileTransfer(jobId: String) {
        fileScope.launch(Dispatchers.IO) {
            RcNative.cancelFileTransfer(JSONObject().put("job_id", jobId).toString())
        }
    }

    internal fun retryFileTransfer(jobId: String) {
        fileScope.launch(Dispatchers.IO) {
            val ok = RcNative.retryFileTransfer(JSONObject().put("job_id", jobId).toString())
            if (!ok) mainHandler.post { showToast(MobileUiStrings.filesFileStartError(fileUiChinese)) }
        }
    }

    internal fun dismissFileTransfer(jobId: String) {
        if (Companion.fileTransfers.value.any { it.jobId == jobId && it.isTerminal }) RcNative.dispatch("ui_hide_job") { put("id", jobId) }
    }

    internal fun clearFinishedFileTransfers() {
        visibleFileTransfers.value.filter { it.isTerminal }.forEach { dismissFileTransfer(it.jobId) }
    }

    internal fun sendText(peer: String, text: String): Boolean {
        val dev = devices.value.firstOrNull { it.id == peer }
        if (dev == null || !dev.isOnline) {
            showToast(fileTargetUnavailable(fileUiChinese, dev?.status ?: "offline"))
            return false
        }
        fileScope.launch(Dispatchers.IO) {
            val ok = RcNative.sendFileText(JSONObject().put("peer", peer).put("text", text).toString())
            if (!ok) mainHandler.post { reportFileFailure("send-text", MobileUiStrings.filesFileStartError(fileUiChinese)) }
        }
        return true
    }

    internal fun sendFiles(peer: String, items: List<Uri>) {
        if (items.isEmpty()) return
        val dev = devices.value.firstOrNull { it.id == peer }
        if (dev == null || !dev.isOnline) {
            showToast(fileTargetUnavailable(fileUiChinese, dev?.status ?: "offline"))
            return
        }
        val ctx = appContext ?: return
        val id = UUID.randomUUID().toString().replace("-", "")
        val stage = File(ctx.cacheDir, "transfer/$id")
        stagingWorkCount++
        refreshFileWork()
        fileScope.launch {
            try {
                cacheCleanup?.join()
                val accepted = withContext(fileIo) {
                    check(stage.mkdirs()) { MobileUiStrings.filesFileCacheError(fileUiChinese) }
                    val sources = JSONArray()
                    var skipped = 0
                    for (uri in items) {
                        try {
                            val displayName = ctx.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                                ?.use { if (it.moveToFirst()) it.getString(0) else null }
                            val name = transferFileName(displayName)
                            var copy = File(stage, name)
                            var n = 1
                            while (!copy.createNewFile()) {
                                val ext = File(name).extension.let { if (it.isEmpty()) "" else ".$it" }
                                copy = File(stage, "${name.removeSuffix(ext)} (${n++})$ext")
                            }
                            requireNotNull(ctx.contentResolver.openInputStream(uri)).use { src ->
                                copy.outputStream().use { out -> copyStream(src, out) }
                            }
                            sources.put(copy.absolutePath)
                        } catch (e: Exception) {
                            if (e !is SecurityException && e !is java.io.IOException && e !is IllegalArgumentException) throw e
                            Log.w(TAG, "File staging skipped an item: ${e.javaClass.simpleName}")
                            skipped++
                        }
                    }
                    check(sources.length() > 0) { MobileUiStrings.filesFileUnreadable(fileUiChinese) }
                    if (skipped > 0) mainHandler.post { showToast(MobileUiStrings.filesFileSkipped(fileUiChinese, skipped.toString())) }
                    val request = JSONObject().put("peer", peer).put("job_id", id).put("sources", sources)
                    RcNative.sendFiles(request.toString())
                }
                check(accepted) { MobileUiStrings.filesFileStartError(fileUiChinese) }
                mainHandler.post {
                    val snap = Companion.fileTransfers.value.firstOrNull { it.jobId == id }
                    if (snap != null && snap.isTerminal && !snap.canRetry) {
                        fileScope.launch(Dispatchers.IO) { stage.deleteRecursively() }
                    } else {
                        sendStageDirs[id] = stage
                    }
                }
            } catch (e: Exception) {
                if (e !is kotlinx.coroutines.CancellationException) {
                    reportFileFailure("start (${e.javaClass.simpleName})", fileTransferError(fileUiChinese, e.message))
                }
                withContext(NonCancellable + Dispatchers.IO) { stage.deleteRecursively() }
            } finally {
                stagingWorkCount = (stagingWorkCount - 1).coerceAtLeast(0)
                refreshFileWork()
            }
        }
    }

    private fun reportFileFailure(operation: String, message: String) {
        Log.w(TAG, "File transfer failed: $operation")
        fileUi?.let {
            it.showToast(message)
            return
        }
        val ctx = appContext ?: return
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return
        if (!manager.areNotificationsEnabled()) return
        val channel = "transfer_failure"
        val title = MobileUiStrings.filesFileFailed(fileUiChinese)
        manager.createNotificationChannel(NotificationChannel(channel, title, NotificationManager.IMPORTANCE_DEFAULT))
        val open = PendingIntent.getActivity(
            ctx, 0, Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notice = NotificationCompat.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_stat_rc)
            .setContentTitle(title)
            .setVisibility(NotificationCompat.VISIBILITY_SECRET)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        try {
            manager.notify(7845, notice)
        } catch (e: SecurityException) {
            Log.w(TAG, "Cannot post transfer failure notification", e)
        }
    }

    private fun handleFileTransfersUpdated(json: String, rows: JSONArray) {
        val list = try { parseFileTransferSnapshots(json) } catch (e: Exception) {
            Log.w(TAG, "Failed to parse transfer snapshots: ${e.message}")
            return
        }
        mainHandler.post {
            applyFileRows(rows)
            for (snap in list) {
                if (snap.isActive) localPublication.remove(snap.jobId)
                if (snap.isReceive && snap.phase == "Completed" && snap.savedFilePaths != null && snap.jobId !in localPublication) {
                    if (snap.savedFilePaths.isEmpty()) {
                        // The frozen manifest names files only. Do not guess or enumerate other jobs' folders.
                        localPublication[snap.jobId] = snap.copy(phase = "Received", savedFilePaths = null, progressLine =
                            if (fileUiChinese) "文件夹已保留在应用内，未发布到下载" else "Folder kept in the app, not published to Downloads")
                        continue
                    }
                    pendingPublications[snap.jobId] = snap
                    localPublication[snap.jobId] = snap.copy(phase = "Preparing", canCancel = false,
                        progressLine = if (fileUiChinese) "正在保存到下载" else "Saving to Downloads")
                }
            }
            Companion.fileTransfers.value = list.map { it.publishedView(localPublication[it.jobId], fileUiChinese) }
            val activeIds = list.mapTo(HashSet()) { it.jobId }
            val toDelete = mutableListOf<File>()
            val stageIter = sendStageDirs.entries.iterator()
            while (stageIter.hasNext()) {
                val (id, dir) = stageIter.next()
                val snap = list.firstOrNull { it.jobId == id }
                if (snap == null || (snap.isTerminal && !snap.canRetry)) {
                    stageIter.remove()
                    toDelete += dir
                }
            }
            if (toDelete.isNotEmpty()) {
                fileScope.launch(Dispatchers.IO) { toDelete.forEach { it.deleteRecursively() } }
            }

            for (snap in list) {
                val prevPhase = lastTransferPhases[snap.jobId]
                lastTransferPhases[snap.jobId] = snap.phase
                if (prevPhase == snap.phase) continue

                if (snap.isReceive && snap.phase == "Completed") continue
                if (prevPhase != null && snap.isTerminal) {
                    when (snap.phase) {
                        "Completed" -> {
                            val fg = fileUi
                            if (fg != null) {
                                fg.showToast(MobileUiStrings.filesFileComplete(fg.fileUiChinese))
                            } else {
                                appContext?.let {
                                    SessionService.notifyTransferComplete(it, fileUiChinese, snap.title, snap.progressLine)
                                }
                            }
                        }
                        "Failed" -> reportFileFailure(
                            if (snap.isReceive) "receive" else "send",
                            fileTransferError(fileUiChinese, snap.errorMessage),
                        )
                    }
                }
            }
            lastTransferPhases.keys.retainAll(activeIds)
            val ctx = appContext
            if (ctx != null) for ((id, snap) in pendingPublications.toMap()) {
                if (!shouldPublishReceived(snap.savedDir, list)) continue
                pendingPublications.remove(id)
                fileScope.launch {
                    val outcome = try {
                        val saved = withContext(fileIo) { publishReceivedToDownloads(ctx, snap) }
                        (fileUi ?: this@RcViewModel).lastReceivedFile.value = saved
                        val fg = fileUi
                        if (fg == null) SessionService.notifyTransferComplete(ctx, fileUiChinese, snap.title, snap.progressLine)
                        else if (fg.ui.value.layer != AppLayer.Devices) fg.showToast(MobileUiStrings.filesFileComplete(fileUiChinese))
                        snap.copy(savedFilePaths = null)
                    } catch (e: kotlinx.coroutines.CancellationException) { throw e }
                    catch (e: Exception) {
                        val reason = if (fileUiChinese) "未能发布到下载目录，接收内容保留在应用中" else "Not published to Downloads; received content remains in the app"
                        reportFileFailure("receive", reason)
                        snap.copy(phase = "Failed", errorMessage = reason, progressLine = reason, canRetry = false)
                    }
                    localPublication[id] = outcome
                    Companion.fileTransfers.update { jobs -> jobs.map { if (it.jobId == id) outcome else it } }
                    updateTransferNotification()
                    refreshFileWork()
                }
            }
            updateTransferNotification()
            refreshFileWork()
        }
    }

    private fun updateTransferNotification() {
        val nextNotif = buildTransferNotificationState(Companion.fileTransfers.value, fileUiChinese)
        val nowMs = System.currentTimeMillis()
        if (shouldEmitTransferNotification(transferNotification.value, nextNotif, nowMs, lastTransferNotifAtMs)) {
            lastTransferNotifAtMs = nowMs
            transferNotification.value = nextNotif
        }
    }

    private fun refreshFileWork() {
        val activeCount = Companion.fileTransfers.value.count { it.isActive } + stagingWorkCount
        fileWork.value = activeCount
        if (cleared && activeCount == 0 && serviceDeviceName(ui.value) == null) {
            appContext?.let { SessionService.stopOrphaned(it) }
        }
    }

    /** Lives with the ViewModel so a download keeps going across activity recreation. */
    fun updater(context: Context): AppUpdater =
        appUpdater ?: AppUpdater(context).also { appUpdater = it }

    val decoder = VideoDecoder(
        sessionGen = sessionGen,
        onRequestKeyframe = { token -> RcNative.requestKeyframe(token) },
        onOutputSizeChanged = { token, width, height ->
            mainHandler.post {
                _ui.update { it.withDecodedFrame(sessionGen.get(), token, width, height) }
            }
        },
        onDecodeError = { token, msg ->
            mainHandler.post { if (sessionGen.get() == token) showToast(msg) }
        },
        onHevcInitFailed = { token ->
            sessionCtrlExecutor.execute {
                if (sessionGen.get() == token && !RcNative.fallbackToH264(token)) {
                    mainHandler.post {
                        if (sessionGen.get() == token) showToast(MobileUiStrings.sessionHevcRetryConnection(ui.value.appLanguage.usesChinese()))
                    }
                }
            }
        },
    )

    private var gamepadController: GamepadController? = null
    @Volatile
    private var autoUnlockSent: Boolean = false
    @Volatile
    private var pendingUnlockSave: Pair<String, String>? = null

    fun ensureInitialized(context: Context) {
        val appCtx = context.applicationContext
        appContext = appCtx
        if (gamepadController == null) {
            gamepadController = GamepadController(
                context = appCtx,
                onSendState = { gs -> sendGamepadState(gs) },
                onPhysicalCountChanged = { count ->
                    _ui.update { if (it.physicalGamepadCount == count) it else it.copy(physicalGamepadCount = count) }
                },
            ).also { it.start() }
        }
        if (initialized) {
            scheduleLaunchScan()
            return
        }
        initialized = true
        if (cacheCleanup == null) {
            val idle = sendStageDirs.isEmpty() && Companion.fileTransfers.value.none { it.isActive }
            cacheCleanup = fileScope.launch(Dispatchers.IO) {
                try {
                    clearTransferCache(File(appCtx.cacheDir, "transfer"), idle)
                } catch (e: Exception) {
                    Log.w(TAG, "Transfer cache cleanup failed: ${e.javaClass.simpleName}")
                }
            }
        }
        val modelName = buildDeviceName()
        val sp = appCtx.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
        roomStore = EasyTierRoomStore(sp)
        clipboardSync = ClipboardSyncManager(
            appCtx,
            viewModelScope,
            ::canSendClipboard,
            { token, payload ->
                sessionCtrlExecutor.execute {
                    if (canSendClipboard(token)) {
                        RcNative.nativeSendClipboard(token, payload.format, payload.bytes, manual = false)
                    }
                }
            },
            { token, fp ->
                sessionCtrlExecutor.execute {
                    if (sessionGen.get() == token) {
                        RcNative.clipboardApplied(token, fp)
                    }
                }
            },
        ).also { it.enabled(false) }
        val customName = sp.getString("device_name", "").orEmpty()
        val themeMode = ThemeMode.fromPref(sp.getString("theme_mode", null))
        val glassTranslucency = sp.getInt("glass_translucency", com.rc.android.model.DEFAULT_GLASS_TRANSLUCENCY).coerceIn(0, 100)
        val glassBlur = sp.getInt("glass_blur", com.rc.android.model.DEFAULT_GLASS_BLUR).coerceIn(0, 100)
        val appLanguage = AppLanguage.fromPref(sp.getString("app_language", null))
        val feedbackPrefs = loadFeedbackPrefs(appCtx)
        _ui.update {
            it.copy(
                customName = customName,
                modelName = modelName,
                themeMode = themeMode,
                glassTranslucency = glassTranslucency,
                glassBlur = glassBlur,
                appLanguage = appLanguage,
                feedbackPrefs = feedbackPrefs,
            )
        }
        val deviceName = customName.ifEmpty { modelName }
        val selfForm = if (appCtx.resources.configuration.smallestScreenWidthDp >= 600) 4 else 3
        updateMulticastLock(appCtx)
        lifecycleExecutor.execute {
            val store = VirtualKbmStore(appCtx)
            kbmStore = store
            _virtualKbmProfiles.value = store.profiles
            _virtualKbmPillPositions.value = store.pillPositions()
            val vaultMeta = UnlockVault.listMeta(appCtx)
            _ui.update {
                it.copy(
                    unlockVaultMeta = vaultMeta,
                    virtualKbmActiveProfileId = store.currentProfile.id,
                    virtualKbmRiskNoticeAcknowledged = store.riskNoticeAcknowledged,
                )
            }
            val initialKey = queryActiveNetwork(appCtx).key
            val initLang = if (_ui.value.appLanguage.usesChinese()) "zh" else "en"
            val err = RcNative.nativeInit(appCtx, appCtx.filesDir.absolutePath, deviceName, initLang, this)
            if (err.isNotEmpty()) {
                Log.e(TAG, "nativeInit failed: $err")
                _ui.update { it.copy(initError = err) }
                return@execute
            }
            if (receivedTexts.value.isNotEmpty()) syncTextRows()
            val prefs = RcNative.dispatch("get_mobile_prefs")
            if (prefs.getBoolean("migrated")) applyMobilePrefs(prefs.getJSONObject("prefs"))
            else if (!migrateMobilePrefs(appCtx)) {
                _ui.update { it.copy(initError = "Could not migrate mobile preferences") }
                return@execute
            }
            val saved = try {
                roomStore.load(::decodeRoom)
            } catch (_: Exception) {
                showToast(if (!appLanguage.usesChinese()) "Could not read EasyTier room settings." else "无法读取 EasyTier 房间设置。")
                null
            }
            val installed = EasyTierPluginInstaller.installed(appCtx.filesDir)
            val wantEnabled = saved != null && sp.getBoolean("et_enabled", false)
            val enabled = installed && wantEnabled
            val active = enabled && RcNative.setEasyTier(saved!!.toRoomJson().toString())
            if (!enabled) RcNative.setEasyTier("")
            _ui.update { it.copy(easyTier = it.easyTier.copy(installed = installed, enabled = active, room = saved)) }
            if (wantEnabled && !installed && EasyTierPluginInstaller.library(appCtx.filesDir).isFile) {
                autoUpgradeRoomPlugin(appCtx, saved!!)
            }
            RcNative.setSelfForm(selfForm)
            refreshAudioDeviceRate()
            // Only the fingerprint predates nativeInit. Never publish a pre-init snapshot.
            lastNetworkKey = initialKey
            refreshNetwork(appCtx, force = true)
        }
        scheduleLaunchScan()
        viewModelScope.launch {
            combine(
                ui.map { it.layer == AppLayer.Fullscreen && it.sessionPhase == SessionPhase.Connected }.distinctUntilChanged(),
                liveStats.map { it.pathKind == "direct" }.distinctUntilChanged(),
            ) { fullscreen, direct -> fullscreen && direct }
                .distinctUntilChanged().collect { updateMulticastLock(appCtx) }
        }
        watchNetwork(appCtx)
        watchSessionService(appCtx)
    }

    /** Set by the activity: asks for the notification permission (Android 13+) once a session starts. */
    var askNotificationPermission: (() -> Unit)? = null

    /** What 断开 in the notification does while this view model lives. */
    private val serviceDisconnect: () -> Unit = { mainHandler.post { disconnectAndReturnToDevices() } }

    /** Set once the activity is gone for good (e.g. swiped away); a session may still go on. */
    @Volatile
    private var cleared = false

    private fun watchSessionService(appCtx: Context) {
        SessionService.onDisconnect = serviceDisconnect
        viewModelScope.launch {
            combine(
                ui.map { serviceDeviceName(it) },
                fileWork,
                transferNotification,
            ) { name, count, notif ->
                Triple(name, count > 0, notif)
            }.distinctUntilChanged().collectLatest { (name, transferring, notif) ->
                if (name != null || transferring) {
                    if (appInForeground) askNotificationPermission?.invoke()
                    SessionService.start(
                        context = appCtx,
                        name = name,
                        transferring = transferring,
                        transferTitle = notif?.title,
                        transferText = notif?.text,
                        transferProgress = notif?.progress ?: 0,
                        transferMax = notif?.max ?: 0,
                        transferIndeterminate = notif?.indeterminate == true,
                    )
                } else {
                    // Keep the network a moment longer: in the background Android blocks it
                    // as soon as the service stops, and the session's close would be lost
                    // (the computer then waits for a timeout and keeps the permission).
                    delay(SessionService.STOP_DELAY_MS)
                    SessionService.stop(appCtx)
                }
            }
        }
    }

    /** The computer the foreground service is for, or null when no session is live. */
    private fun serviceDeviceName(st: RcUiState): String? {
        val live = st.sessionPhase == SessionPhase.Connecting ||
            st.sessionPhase == SessionPhase.WaitingConsent ||
            st.sessionPhase == SessionPhase.Connected ||
            st.sessionPhase == SessionPhase.Paused
        return st.activeDevice?.name?.takeIf { live }
    }

    /** The phone tells the native engine itself when the network changes (netwatch on Android can't). */
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var lastNetworkKey: String? = null
    // onResume also scans, but must run nativeOnForeground to resume a retained engine.
    private val launchScan = Runnable { appContext?.let(::triggerScan) }
    private fun scheduleLaunchScan() {
        mainHandler.removeCallbacks(launchScan)
        mainHandler.postDelayed(launchScan, 300L)
    }

    private fun updateMulticastLock(ctx: Context) {
        val st = ui.value
        if (!appInForeground || (st.layer == AppLayer.Fullscreen &&
                st.sessionPhase == SessionPhase.Connected && liveStats.value.pathKind == "direct")) {
            releaseMulticastLock()
        } else {
            acquireMulticastLock(ctx)
        }
    }

    private val networkSettled = Runnable { onNetworkSettled() }

    /** Needed while in foreground so Wi-Fi hardware delivers Windows's UDP 47821 discovery queries. */
    private fun acquireMulticastLock(context: Context) {
        try {
            val lock = multicastLock ?: run {
                val wm = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
                    ?: return
                wm.createMulticastLock("rc-lan-discovery").apply { setReferenceCounted(false) }
                    .also { multicastLock = it }
            }
            if (!lock.isHeld) lock.acquire()
        } catch (e: Throwable) {
            Log.w(TAG, "acquireMulticastLock failed: ${e.message}")
        }
    }

    private fun releaseMulticastLock() {
        try {
            multicastLock?.takeIf { it.isHeld }?.release()
        } catch (e: RuntimeException) {
            Log.w(TAG, "releaseMulticastLock failed", e)
        }
    }

    private fun watchNetwork(appCtx: Context) {
        if (networkCallback != null) return
        val cm = appCtx.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = networkMaybeChanged()
            override fun onLost(network: Network) = networkMaybeChanged()
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) =
                networkMaybeChanged()
            override fun onLinkPropertiesChanged(network: Network, props: LinkProperties) =
                networkMaybeChanged()
        }
        try {
            cm.registerDefaultNetworkCallback(cb, mainHandler)
            networkCallback = cb
        } catch (e: Throwable) {
            Log.w(TAG, "registerDefaultNetworkCallback failed: ${e.message}")
        }
    }

    /** Callbacks come in bursts during a switch; act once it has settled. */
    private fun networkMaybeChanged() {
        mainHandler.removeCallbacks(networkSettled)
        mainHandler.postDelayed(networkSettled, NETWORK_SETTLE_MS)
    }

    private fun onNetworkSettled() {
        val ctx = appContext ?: return
        lifecycleExecutor.execute { refreshNetwork(ctx) }
    }

    // Init, callbacks, foreground and manual refresh all read and publish on lifecycleExecutor.
    private fun refreshNetwork(ctx: Context, force: Boolean = false): Boolean {
        val net = queryActiveNetwork(ctx)
        _ui.update { if (it.proxyVpnActive == net.proxyVpnActive) it else it.copy(proxyVpnActive = net.proxyVpnActive) }
        val changed = net.key != lastNetworkKey
        if (!changed && !force) return false
        val (broadcasts, subnets) = collectLanBroadcastsAndSubnets(net.props)
        RcNative.setBroadcasts(broadcasts.joinToString(","))
        RcNative.setLocalSubnets(subnets.joinToString(","))
        lastNetworkKey = net.key
        if (changed) RcNative.networkChanged()
        return changed
    }

    private class ActiveNetworkQuery(
        val props: LinkProperties?,
        val key: String,
        val proxyVpnActive: Boolean = false,
    )

    private fun isDefaultRouteVpn(caps: NetworkCapabilities?, props: LinkProperties?): Boolean {
        if (caps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) != true) return false
        if (props == null) return true
        val hasZeroDefault = props.routes.any { it.isDefaultRoute }
        val slash1V4 = props.routes
            .filter { it.destination.prefixLength == 1 && it.destination.address is Inet4Address }
            .mapNotNull { it.destination.address.hostAddress }
            .toSet()
        val slash1V6 = props.routes
            .filter { it.destination.prefixLength == 1 && it.destination.address is Inet6Address }
            .mapNotNull { it.destination.address.hostAddress }
            .toSet()
        return hasZeroDefault || slash1V4.size >= 2 || slash1V6.size >= 2
    }

    private fun queryActiveNetwork(context: Context): ActiveNetworkQuery {
        return try {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                ?: return ActiveNetworkQuery(props = null, key = "")
            val active = cm.activeNetwork
                ?: return ActiveNetworkQuery(props = null, key = "none")
            val props = runCatching { cm.getLinkProperties(active) }
                .onFailure { Log.w(TAG, "getLinkProperties error: ${it.message}") }
                .getOrNull()
            val caps = runCatching { cm.getNetworkCapabilities(active) }
                .onFailure { Log.w(TAG, "getNetworkCapabilities error: ${it.message}") }
                .getOrNull()
            val isCellularOnly = caps != null &&
                caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) &&
                !caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                !caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
            val transports = listOf(
                NetworkCapabilities.TRANSPORT_WIFI,
                NetworkCapabilities.TRANSPORT_CELLULAR,
                NetworkCapabilities.TRANSPORT_ETHERNET,
                NetworkCapabilities.TRANSPORT_VPN,
            ).filter { caps?.hasTransport(it) == true }
            val addrs = props?.linkAddresses.orEmpty()
                .map { "${it.address.hostAddress}/${it.prefixLength}" }
                .sorted()
            val key = "$active|$transports|${props?.interfaceName}|$addrs"
            val lan = isActiveLan(props?.interfaceName, caps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true, isCellularOnly)
            ActiveNetworkQuery(
                props = props.takeIf { lan },
                key = key,
                proxyVpnActive = isDefaultRouteVpn(caps, props),
            )
        } catch (e: Throwable) {
            Log.w(TAG, "queryActiveNetwork error: ${e.message}")
            ActiveNetworkQuery(props = null, key = "")
        }
    }

    /** The app came back to the foreground: computers waiting out a redial backoff are tried now. */
    fun onForeground(context: Context) {
        appInForeground = true
        fileOwner = WeakReference(this)
        val appCtx = context.applicationContext
        mainHandler.removeCallbacks(launchScan)
        updateMulticastLock(appCtx)
        lifecycleExecutor.execute {
            refreshNetwork(appCtx, force = true)
            RcNative.onForeground()
            _ui.update { it.copy(nativeInputForeground = appInForeground) }
        }
    }

    /** The app left the screen: the picture pauses; after 3 minutes the engine ends the session. */
    fun onBackground() {
        appInForeground = false
        _ui.update { it.copy(nativeInputForeground = false) }
        mainHandler.removeCallbacks(launchScan)
        if (_ui.value.hostSupportsMultiTouch) sendTouchFrame(IntArray(0))
        onGamepadPause()
        releaseMulticastLock()
        audioPlayer.stopAndRelease()
        lifecycleExecutor.execute { RcNative.onBackground() }
    }

    fun triggerScan(context: Context) {
        val appCtx = context.applicationContext
        lifecycleExecutor.execute {
            if (!refreshNetwork(appCtx, force = true)) RcNative.triggerScan()
        }
    }

    fun pasteCode(raw: String, showToastResult: Boolean = false) {
        val text = raw.trim()
        if (text.isEmpty()) {
            _ui.update { it.copy(pasteFeedback = PasteFeedback(false, MobileUiStrings.devicesPasteEmptyError(fileUiChinese))) }
            return
        }
        _ui.update { it.copy(pasteBusy = true, pasteFeedback = null) }
        ioExecutor.execute {
            val json = RcNative.pasteCode(text)
            val parsed = runCatching { JSONObject(json) }.getOrNull()
            val ok = parsed?.optBoolean("ok", false) ?: false
            val rawMsg = parsed?.optString("message", "").orEmpty()
            val msg = if (rawMsg.isEmpty()) MobileUiStrings.devicesPasteParseError(fileUiChinese) else localizeNativeMessage(fileUiChinese, rawMsg)
            _ui.update {
                it.copy(
                    pasteBusy = false,
                    pasteFeedback = if (showToastResult) null else PasteFeedback(ok, msg),
                )
            }
            if (showToastResult) {
                showToast(msg)
            }
        }
    }

    fun clearPasteFeedback() {
        _ui.update { it.copy(pasteFeedback = null) }
    }

    /** Blank resets to the phone model. Takes effect on computers right away. */
    fun setDeviceName(raw: String) {
        val name = raw.replace(Regex("[\\t\\r\\n]"), " ").trim().take(MAX_NAME_LEN)
        val st = _ui.value
        val custom = if (name == st.modelName) "" else name
        if (custom == st.customName) return
        _ui.update { it.copy(customName = custom) }
        appContext?.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
            ?.edit()?.putString("device_name", custom)?.apply()
        val shown = custom.ifEmpty { st.modelName }
        ioExecutor.execute { RcNative.setDeviceName(shown) }
    }

    fun setThemeMode(mode: ThemeMode) {
        if (_ui.value.themeMode == mode) return
        _ui.update { it.copy(themeMode = mode) }
        appContext?.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
            ?.edit()?.putString("theme_mode", mode.prefValue)?.apply()
    }

    fun setGlassTranslucency(value: Int, commit: Boolean = true) {
        val clamped = value.coerceIn(0, 100)
        if (_ui.value.glassTranslucency != clamped) {
            _ui.update { it.copy(glassTranslucency = clamped) }
        }
        if (commit) {
            appContext?.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
                ?.edit()?.putInt("glass_translucency", clamped)?.apply()
        }
    }

    fun setGlassBlur(value: Int, commit: Boolean = true) {
        val clamped = value.coerceIn(0, 100)
        if (_ui.value.glassBlur != clamped) {
            _ui.update { it.copy(glassBlur = clamped) }
        }
        if (commit) {
            appContext?.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
                ?.edit()?.putInt("glass_blur", clamped)?.apply()
        }
    }

    fun setAppLanguage(lang: AppLanguage) {
        if (_ui.value.appLanguage == lang) return
        _ui.update { it.copy(appLanguage = lang) }
        appContext?.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
            ?.edit()?.putString("app_language", lang.prefValue)?.apply()
        ioExecutor.execute { syncNativeLanguage() }
    }

    // Init and settings run on a cached pool. Always apply the latest choice in order.
    @Synchronized
    private fun syncNativeLanguage() {
        val lang = _ui.value.appLanguage
        RcNative.setLanguage(if (lang.usesChinese()) "zh" else "en")
    }

    fun rememberDevice(idHex: String) {
        ioExecutor.execute { RcNative.rememberDevice(idHex) }
    }

    fun agreeRemember(idHex: String) {
        ioExecutor.execute { RcNative.agreeRemember(idHex) }
    }

    fun refuseRemember(idHex: String) {
        ioExecutor.execute { RcNative.refuseRemember(idHex) }
    }

    fun cancelRemember(idHex: String) {
        ioExecutor.execute { RcNative.cancelRemember(idHex) }
    }

    fun forgetDevice(idHex: String) {
        kbmStore?.setDeviceOpen(idHex, false)
        ioExecutor.execute { RcNative.forgetDevice(idHex) }
    }

    fun retryDevice(idHex: String) {
        ioExecutor.execute { RcNative.retryDevice(idHex) }
    }

    /** Sets a local display alias for a computer on this device; blank restores its original name. */
    fun renameDevice(idHex: String, alias: String) {
        val cleaned = alias.replace(Regex("[\\t\\r\\n]"), " ").trim().take(64)
        ioExecutor.execute { RcNative.renameDevice(idHex, cleaned) }
    }

    fun decodeRoom(code: String) = RcNative.rooms.decode(code)

    private fun autoUpgradeRoomPlugin(ctx: Context, room: EasyTierRoom) {
        _ui.update { it.copy(easyTier = it.easyTier.copy(op = EasyTierOp.Installing, error = null)) }
        viewModelScope.launch(lifecycleDispatcher) {
            try {
                withContext(Dispatchers.IO) { EasyTierPluginInstaller.install(ctx.filesDir) }
                val active = RcNative.setEasyTier(room.toRoomJson().toString())
                val installed = EasyTierPluginInstaller.installed(ctx.filesDir)
                _ui.update { it.copy(easyTier = it.easyTier.copy(installed = installed, enabled = active, op = EasyTierOp.Idle)) }
            } catch (_: Exception) {
                val installed = EasyTierPluginInstaller.installed(ctx.filesDir)
                _ui.update { it.copy(easyTier = it.easyTier.copy(installed = installed, enabled = false, op = EasyTierOp.Idle)) }
            }
        }
    }

    fun saveRoom(room: EasyTierRoom?, enable: Boolean): Boolean {
        val code = room?.toRoomJson()?.toString()
        val ctx = appContext ?: return false
        if (_ui.value.easyTier.busy) return false
        _ui.update { it.copy(easyTier = it.easyTier.copy(op = EasyTierOp.Saving, error = null)) }
        viewModelScope.launch(lifecycleDispatcher) {
            var applied = false
            var installing = false
            try {
                if (enable && !EasyTierPluginInstaller.installed(ctx.filesDir)) {
                    roomStore.save(code, false)
                    installing = true
                    _ui.update { it.copy(easyTier = it.easyTier.copy(op = EasyTierOp.Installing, room = room)) }
                    withContext(Dispatchers.IO) { EasyTierPluginInstaller.install(ctx.filesDir) }
                }
                check(RcNative.setEasyTier(if (enable) checkNotNull(code) else ""))
                applied = true
                roomStore.save(if (installing) null else code, enable)
                val installed = EasyTierPluginInstaller.installed(ctx.filesDir)
                _ui.update { it.copy(easyTier = it.easyTier.copy(
                    installed = installed, enabled = enable, op = EasyTierOp.Idle, room = room ?: it.easyTier.room,
                )) }
            } catch (e: Exception) {
                if (applied && enable) RcNative.setEasyTier("")
                val en = !_ui.value.appLanguage.usesChinese()
                val msg = if (installing) {
                    if (en) "Could not install or enable EasyTier." else "无法安装或启用 EasyTier 插件。"
                } else {
                    if (en) "Could not save the EasyTier room." else "无法保存 EasyTier 房间。"
                }
                val installed = EasyTierPluginInstaller.installed(ctx.filesDir)
                _ui.update { it.copy(easyTier = it.easyTier.copy(installed = installed,
                    enabled = it.easyTier.enabled && !applied && !installing, op = EasyTierOp.Idle, error = msg)) }
                showToast(msg)
            }
        }
        return true
    }

    fun installRoomPlugin(install: Boolean) {
        val ctx = appContext ?: return
        if (_ui.value.easyTier.busy) return
        val op = if (install) EasyTierOp.Installing else EasyTierOp.Uninstalling
        _ui.update { it.copy(easyTier = it.easyTier.copy(op = op, error = null)) }
        viewModelScope.launch(Dispatchers.IO) {
            try {
                if (install) {
                    EasyTierPluginInstaller.install(ctx.filesDir)
                    showToast(if (!_ui.value.appLanguage.usesChinese())
                        "EasyTier plugin installed" else "EasyTier 插件已安装")
                } else {
                    check(RcNative.setEasyTier(""))
                    _ui.update { it.copy(easyTier = it.easyTier.copy(enabled = false)) }
                    roomStore.clear()
                    _ui.update { it.copy(easyTier = it.easyTier.copy(room = null)) }
                    EasyTierPluginInstaller.uninstall(ctx.filesDir)
                    showToast(if (!_ui.value.appLanguage.usesChinese())
                        "EasyTier plugin uninstalled" else "EasyTier 插件已卸载")
                }
            } catch (e: Exception) {
                val msg = if (!_ui.value.appLanguage.usesChinese())
                    if (install) "EasyTier download or verification failed." else "EasyTier uninstall failed."
                else
                    if (install) "EasyTier 插件下载或校验失败，请检查网络。" else "EasyTier 插件卸载失败。"
                _ui.update { it.copy(easyTier = it.easyTier.copy(error = msg)) }
                showToast(msg)
            } finally {
                val exists = EasyTierPluginInstaller.installed(ctx.filesDir)
                _ui.update { it.copy(easyTier = it.easyTier.copy(installed = exists, op = EasyTierOp.Idle)) }
            }
        }
    }

    // Order remove/undo and watch enter/exit with the engine's background flush.
    fun setPublicRelays(enabled: Boolean) = lifecycleExecutor.execute { RcNative.setPublicRelays(enabled) }
    fun setOwnRelayEnabled(url: String, enabled: Boolean) =
        lifecycleExecutor.execute { RcNative.setOwnRelayEnabled(url, enabled) }
    fun setPrimaryRelay(url: String) = lifecycleExecutor.execute { RcNative.setPrimaryRelay(url) }
    fun removeOwnRelay(url: String) = lifecycleExecutor.execute { RcNative.removeOwnRelay(url) }
    fun undoRemoveOwnRelay(url: String) = lifecycleExecutor.execute { RcNative.undoRemoveOwnRelay(url) }
    fun probeOwnRelays(watch: Boolean?) = lifecycleExecutor.execute { RcNative.probeOwnRelays(watch) }

    fun claimOwnRelay(code: String, onResult: (Boolean) -> Unit) {
        ioExecutor.execute {
            val result = RcNative.claimOwnRelay(code.trim())
            val ok = result.getBoolean("ok")
            val message = if (ok) MobileUiStrings.settingsRelayAddedPrefix(fileUiChinese) + result.getString("host")
                else localizeNativeMessage(fileUiChinese, result.getString("error"))
            mainHandler.post {
                showToast(message)
                onResult(ok)
            }
        }
    }

    fun runNetworkCheck(context: Context, appVersion: String) {
        if (_ui.value.networkCheck is NetworkCheckPhase.Running) return
        val appCtx = context.applicationContext
        _ui.update { it.copy(networkCheck = NetworkCheckPhase.Running) }
        ioExecutor.execute {
            try {
                val envJson = collectNetworkEnvJson(appCtx, appVersion)
                val raw = RcNative.diagnoseNetwork(envJson)
                val report = parseNetworkCheckReport(raw)
                _ui.update { it.copy(networkCheck = NetworkCheckPhase.Done(report)) }
            } catch (e: Throwable) {
                Log.w(TAG, "runNetworkCheck failed", e)
                _ui.update {
                    it.copy(networkCheck = NetworkCheckPhase.Failed(e.message ?: "未知错误"))
                }
            }
        }
    }

    fun copyNetworkReport(context: Context) {
        val done = _ui.value.networkCheck as? NetworkCheckPhase.Done ?: return
        val text = done.report.plainText
        if (text.isBlank()) return
        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        cm?.setPrimaryClip(ClipData.newPlainText("network-report", text))
        showToast("已复制网络检测报告")
    }

    private fun setMobilePref(key: String, value: Any) {
        val result = RcNative.dispatch("set_mobile_pref") { put("setting", JSONObject().put(key, value)) }
        if (!result.getBoolean("ok")) showToast(result.getString("error"))
    }
    fun setEasyTierIpv6(enabled: Boolean) = setMobilePref("easytier_ipv6", enabled)
    fun setNativeMultiTouch(enabled: Boolean) = setMobilePref("native_multi_touch", enabled)
    fun setScrollSpeedPct(pct: Int) = setMobilePref("scroll_speed_pct", pct)
    fun setTrackpadSensitivityPct(pct: Int) = setMobilePref("trackpad_sensitivity_pct", pct)
    fun setClipboardSyncEnabled(enabled: Boolean) = setMobilePref("clipboard_sync_enabled", enabled)
    fun setTouchMode(mode: TouchMode) = setMobilePref("touch_mode", mode.prefValue)
    fun setFullscreenOrientation(pref: FullscreenOrientation) = setMobilePref("fullscreen_orientation", pref.prefValue)

    fun updateFeedbackPrefs(transform: (FeedbackPrefs) -> FeedbackPrefs) {
        var next = FeedbackPrefs()
        _ui.update { st ->
            next = transform(st.feedbackPrefs)
            if (next == st.feedbackPrefs) st else st.copy(feedbackPrefs = next)
        }
        appContext?.let { saveFeedbackPrefs(it, next) }
    }

    fun resetFeedbackPrefs() {
        updateFeedbackPrefs { FeedbackPrefs() }
    }

    private fun loadFeedbackPrefs(ctx: Context): FeedbackPrefs {
        val sp = ctx.getSharedPreferences(FeedbackPrefs.PREFS_NAME, Context.MODE_PRIVATE)
        return FeedbackPrefs.fromPrefReader(
            readBool = { key, default -> sp.getBoolean(key, default) },
            readString = { key -> sp.getString(key, null) },
        )
    }

    private fun saveFeedbackPrefs(ctx: Context, prefs: FeedbackPrefs) {
        ctx.getSharedPreferences(FeedbackPrefs.PREFS_NAME, Context.MODE_PRIVATE).edit()
            .putBoolean(FeedbackPrefs.KEY_TRACKPAD_RIPPLE, prefs.trackpadRipple)
            .putBoolean(FeedbackPrefs.KEY_TRACKPAD_HOLD_RING, prefs.trackpadHoldRing)
            .putString(FeedbackPrefs.KEY_TRACKPAD_HAPTIC, prefs.trackpadHaptic.prefValue)
            .putBoolean(FeedbackPrefs.KEY_DIRECT_RIPPLE, prefs.directRipple)
            .putBoolean(FeedbackPrefs.KEY_DIRECT_HOLD_RING, prefs.directHoldRing)
            .putString(FeedbackPrefs.KEY_DIRECT_HAPTIC, prefs.directHaptic.prefValue)
            .putString(FeedbackPrefs.KEY_NATIVE_TOUCH_HAPTIC, prefs.nativeTouchHaptic.prefValue)
            .putString(FeedbackPrefs.KEY_KEYBOARD_WHEEL_HAPTIC, prefs.keyboardWheelHaptic.prefValue)
            .putString(FeedbackPrefs.KEY_UI_HAPTIC, prefs.uiHaptic.prefValue)
            .putBoolean(FeedbackPrefs.KEY_SHOW_SCROLL_WHEEL, prefs.showScrollWheel)
            .putBoolean(FeedbackPrefs.KEY_SHOW_PAN_WHEEL, prefs.showPanWheel)
            .putBoolean(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME, prefs.threeFingerAutoIme)
            .putBoolean(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME, prefs.tapTextAutoIme)
            .apply()
    }

    fun connectToDevice(
        device: DeviceItem,
        screenWidthPx: Int,
        screenHeightPx: Int,
        screenHz: Int = 60,
    ) {
        val q = RcNative.dispatch("get_mobile_stream") { put("peer", device.id) }
        if (!q.getBoolean("ok")) { showToast(q.getString("error")); return }
        val stream = q.getJSONObject("stream")
        autoUnlockSent = false
        pendingUnlockSave = null
        val gen = beginSessionGeneration()
        clipboardSync?.session(null)
        decoder.resetSession(gen)
        audioPlayer.stopAndRelease()
        val phoneSpec = normalizePhoneDisplaySpec(screenWidthPx, screenHeightPx, screenHz)
        // Mobile users routinely zoom in to inspect desktop text: start at native resolution
        // up to 4K (avoiding blurry non-integer downscaling like 2560x1440 -> 2260x1272) while
        // keeping fit_w/fit_h > 0 so the host's AutoSize can still step down on slow links.
        val initFitW = 3840
        val initFitH = 2160
        val showStatsHud = _ui.value.quality.showStatsHud
        val devQuality = QualityPrefs.fromStream(stream, showStatsHud)
        decoder.setActiveLayer(AppLayer.Hub.ordinal)
        _ui.update {
            it.withoutSession().copy(
                layer = AppLayer.Hub,
                activeDevice = device, sessionToken = gen,
                sessionPhase = SessionPhase.Connecting,
                sessionMessage = "正在连接 ${device.name}…",
                phoneSpec = phoneSpec,
                quality = devQuality,
                // The host's Info says for sure; until then, what it was last time (no Windows UI flash for a Mac).
                hostMac = appContext?.let { loadHostMacHint(it, device.id) } ?: false,
            )
        }
        _liveStats.value = LiveStats()
        _hostCursor.value = HostCursor()
        sessionCtrlExecutor.execute {
            val supportsHevc = VideoDecoder.supportsHevcDecoding()
            if (sessionGen.get() != gen) return@execute
            RcNative.setHevcSupported(supportsHevc)
            val err = RcNative.connect(
                device.id,
                initFitW,
                initFitH,
                60,
                devQuality.relayOnly,
                devQuality.relayTcp,
                screenWidthPx,
                screenHeightPx,
                screenHz,
                gen,
            )
            if (err.isEmpty()) {
                // Before the handshake goes out: the Hub preview starts at its low preset.
                sendHostQualityNow()
            } else {
                _ui.update { st ->
                    if (sessionGen.get() != gen) {
                        st
                    } else {
                        st.copy(
                            sessionPhase = SessionPhase.Error,
                            sessionMessage = err,
                        )
                    }
                }
            }
        }
    }

    fun reconnectActive(screenWidthPx: Int, screenHeightPx: Int, screenHz: Int = 60) {
        val dev = _ui.value.activeDevice ?: return
        connectToDevice(devices.value.firstOrNull { it.id == dev.id } ?: dev, screenWidthPx, screenHeightPx, screenHz)
    }

    private fun uiEvent(token: Long, action: String, fields: JSONObject.() -> Unit = {}): JSONObject =
        RcNative.dispatch("ui_session") {
            put("token", token)
            put("event", JSONObject().put("action", action).apply(fields))
        }.also { reply ->
            reply.optJSONObject("commits")?.let { commits ->
                for (k in commits.keys()) commitVolume(token, k, commits.getInt(k))
            }
        }

    internal fun openPage(token: Long, name: String) { uiEvent(token, "open_page") { put("page", name) } }
    internal fun backPage(token: Long) { uiEvent(token, "back") }
    internal fun closePage(token: Long) {
        val state = _ui.value
        if (state.sessionToken != token || state.controlPage == null) return
        if (state.controlPage != "root") openPage(token, "root")
        backPage(token)
    }

    fun enterFullscreen() {
        val st = _ui.value
        if (st.layer == AppLayer.Hub && uiEvent(st.sessionToken, "fullscreen") { put("hwnd", "0") }.getBoolean("ok")) {
            val needClearFocus = st.activeWindow != null
            deferFullscreenQuality()
            decoder.setActiveLayer(AppLayer.Fullscreen.ordinal)
            sessionCtrlExecutor.execute {
                if (sessionGen.get() != st.sessionToken) return@execute
                if (needClearFocus) {
                    RcNative.focusWindow(0L)
                }
                sendWatchWindowsNow()
            }
        }
    }

    fun returnToHub() {
        val st = _ui.value
        if (st.layer == AppLayer.Fullscreen && uiEvent(st.sessionToken, "hub").getBoolean("ok")) {
            activeKeyboard?.forgetReleased()
            deferLayerQuality(200L)
            val needRestore = st.activeWindow != null
            decoder.setActiveLayer(AppLayer.Hub.ordinal)
            sessionCtrlExecutor.execute {
                if (sessionGen.get() != st.sessionToken) return@execute
                RcNative.releaseAll()
                if (needRestore) {
                    RcNative.focusWindow(0L)
                }
                sendWatchWindowsNow()
            }
        }
    }

    fun disconnectAndReturnToDevices() {
        val leaving = _ui.value.sessionToken
        val gen = beginSessionGeneration()
        clipboardSync?.session(null)
        gamepadController?.disconnectAll()
        decoder.setActiveLayer(AppLayer.Devices.ordinal)
        decoder.resetSession(gen)
        audioPlayer.stopAndRelease()
        _ui.update { it.withoutSession() }
        _liveStats.value = LiveStats()
        _hostCursor.value = HostCursor()
        sessionCtrlExecutor.execute { RcNative.dispatch("ui_disconnect") { put("token", leaving) } }
    }

    fun openCreateVirtualDisplay(forNoDisplay: Boolean = false) {
        val st = _ui.value
        if (st.hostMac && st.vdriverStatus != VDRIVER_INSTALLED) return
        _ui.update {
            it.copy(
                createDisplayOpen = true,
                createDisplayForNoDisplay = forNoDisplay,
                vdisplayError = null,
            )
        }
    }

    fun dismissCreateVirtualDisplay() {
        _ui.update { st ->
            st.copy(
                createDisplayOpen = false,
                noDisplayDismissed = if (st.createDisplayForNoDisplay) true else st.noDisplayDismissed,
            )
        }
    }

    fun createVirtualDisplay(
        followController: Boolean,
        customWidth: Int,
        customHeight: Int,
        customHz: Int,
    ) {
        val st = _ui.value
        val devId = st.activeDevice?.id ?: return
        val spec = if (followController) {
            st.phoneSpec
        } else {
            PhoneDisplaySpec(
                width = (customWidth and 1.inv()).coerceAtLeast(2),
                height = (customHeight and 1.inv()).coerceAtLeast(2),
                hz = customHz.coerceIn(60, 240),
            )
        }
        val forNoDisp = st.createDisplayForNoDisplay
        _ui.update {
            it.copy(
                createDisplayOpen = false,
                vdisplayError = null,
                noDisplayDismissed = false,
            )
        }
        ioExecutor.execute {
            RcNative.createVirtualDisplay(
                devId,
                followController,
                spec.width,
                spec.height,
                spec.hz,
                forNoDisp,
                forNoDisp,
            )
        }
    }

    fun closeVirtualDisplay(id: String) {
        if (id.isEmpty()) return
        _ui.update { it.copy(vdisplayError = null) }
        ioExecutor.execute { RcNative.closeVirtualDisplay(id) }
    }

    /** The virtual displays as the whole desktop, or next to the physical ones. */
    fun setVirtualMain(on: Boolean) {
        val st = _ui.value
        if (st.monitors.none { it.canPhysicalOff } || st.monitors.any { it.physicalOff } == on) return
        _ui.update { it.copy(vdisplayError = null) }
        val spec = st.phoneSpec
        ioExecutor.execute { RcNative.setVirtualMain(on, spec.width, spec.height, spec.hz) }
        showToast(MobileUiStrings.displayVdRoleSwitching(st.appLanguage.usesChinese()))
    }

    fun installVirtualDisplayDriver() {
        if (_ui.value.hostMac) return
        _ui.update { it.copy(vdisplayError = null) }
        ioExecutor.execute { RcNative.installVirtualDisplayDriver() }
    }

    private val privacyTimeout = Runnable {
        val st = _ui.value
        if (st.pendingPrivacy != null) {
            _ui.update { it.copy(pendingPrivacy = null, privacyNotice = MobileUiStrings.securityPrivacyTimeout(st.appLanguage.usesChinese())) }
        }
    }

    fun togglePrivacyScreen() {
        val token = sessionGen.get()
        val st = _ui.value
        if (st.sessionPhase != SessionPhase.Connected || !st.privacyAllowed || st.pendingPrivacy != null) return
        val next = !st.privacyScreen
        _ui.update { it.copy(privacyNotice = "", pendingPrivacy = next) }
        mainHandler.removeCallbacks(privacyTimeout)
        mainHandler.postDelayed(privacyTimeout, 15_000L)
        sessionCtrlExecutor.execute {
            if (sessionGen.get() == token) RcNative.setPrivacyScreen(next)
        }
    }

    fun toggleAutoPrivacy() {
        val token = sessionGen.get()
        val st = _ui.value
        if (!st.privacyAllowed) return
        val devId = st.activeDevice?.id ?: return
        val next = !st.vdisplayPref.autoPrivacy
        _ui.update { it.copy(vdisplayPref = it.vdisplayPref.copy(autoPrivacy = next)) }
        sessionCtrlExecutor.execute { RcNative.setAutoPrivacy(devId, token, next) }
    }

    fun setPrivacyOverlay(overlay: Boolean) {
        val token = sessionGen.get()
        val st = _ui.value
        if (st.hostMac || (!overlay && st.hostLinux) || !st.privacyAllowed || st.privacyScreen || st.pendingPrivacy != null || st.vdisplayPref.privacyOverlay == overlay) return
        val devId = st.activeDevice?.id ?: return
        _ui.update { it.copy(vdisplayPref = it.vdisplayPref.copy(privacyOverlay = overlay)) }
        sessionCtrlExecutor.execute { RcNative.setPrivacyOverlay(devId, token, overlay) }
    }

    fun toggleLockOnDisconnect() {
        val token = sessionGen.get()
        val st = _ui.value
        if (!st.privacyAllowed || st.privacyScreen) return
        val devId = st.activeDevice?.id ?: return
        val next = !st.vdisplayPref.lockOnDisconnect
        _ui.update { it.copy(vdisplayPref = it.vdisplayPref.copy(lockOnDisconnect = next)) }
        sessionCtrlExecutor.execute { RcNative.setLockOnDisconnect(devId, token, next) }
    }

    fun setMonitorDpi(id: String, dpi: Int) {
        _ui.update { st ->
            val next = if (dpi == 0) st.sessionMonitorDpi - id else st.sessionMonitorDpi + (id to dpi)
            st.copy(sessionMonitorDpi = next)
        }
        val generation = sessionGen.get()
        sessionCtrlExecutor.execute {
            if (sessionGen.get() == generation) RcNative.setMonitorDpi(id, dpi)
        }
    }

    fun toggleRememberMonitorDpi() {
        val token = sessionGen.get()
        val st = _ui.value
        val devId = st.activeDevice?.id ?: return
        val next = !st.vdisplayPref.rememberMonitorDpi
        _ui.update { cur ->
            val nextSession = if (next) {
                cur.sessionMonitorDpi
            } else {
                cur.vdisplayPref.monitorDpi.filterValues { it != 0 } + cur.sessionMonitorDpi
            }
            val updatedDpi = if (next) {
                cur.vdisplayPref.monitorDpi + cur.sessionMonitorDpi.filterValues { it != 0 }
            } else {
                emptyMap()
            }
            cur.copy(
                sessionMonitorDpi = nextSession,
                vdisplayPref = cur.vdisplayPref.copy(
                    rememberMonitorDpi = next,
                    monitorDpi = updatedDpi,
                )
            )
        }
        sessionCtrlExecutor.execute { RcNative.setRememberMonitorDpi(devId, token, next) }
    }

    fun selectMonitor(token: Long, id: String) {
        val st = _ui.value
        if (st.sessionToken != token) return
        if (st.hostSupportsMultiTouch) sendTouchFrame(IntArray(0))
        sessionCtrlExecutor.execute {
            if (sessionGen.get() != token) return@execute
            val target = uiEvent(token, "resolve_display") { put("id", id) }
            if (target.isNull("index")) return@execute
            if (st.monitors.getOrNull(st.currentMonitorIndex)?.id != id) {
                confirmedTouchMonitor = -1
                decoder.markStreamSwitch(token)
            }
            RcNative.selectMonitor(target.getInt("index"))
        }
    }

    fun focusWindow(window: RunningWindowItem) {
        val stNow = _ui.value
        val alreadyPreviewing = stNow.layer == AppLayer.Hub && stNow.activeWindow?.hwnd == window.hwnd
        val openFullscreen = alreadyPreviewing && stNow.sessionPhase == SessionPhase.Connected
        val action = if (openFullscreen) "fullscreen" else "focus"
        if (!uiEvent(stNow.sessionToken, action) { put("hwnd", window.hwnd.toULong().toString()) }.getBoolean("ok")) return
        if (openFullscreen) deferFullscreenQuality()
        if (window.monitor in stNow.monitors.indices && window.monitor != stNow.currentMonitorIndex) {
            if (stNow.hostSupportsMultiTouch) sendTouchFrame(IntArray(0))
            decoder.markStreamSwitch(sessionGen.get())
        }
        val inFullscreen = _ui.value.layer == AppLayer.Fullscreen
        decoder.setActiveLayer(_ui.value.layer.ordinal)
        sessionCtrlExecutor.execute {
            if (sessionGen.get() != stNow.sessionToken) return@execute
            RcNative.focusWindow(window.hwnd)
            if (inFullscreen) {
                sendWatchWindowsNow()
            }
        }
        if (!openFullscreen) syncHostQuality()
    }

    fun moveWindowToMonitor(window: RunningWindowItem, monitorIndex: Int) {
        val targetIdx = monitorIndex.coerceIn(0, 255)
        _ui.update { st ->
            st.copy(
                windows = st.windows.map { w ->
                    if (w.hwnd == window.hwnd) w.copy(monitor = targetIdx, minimized = false) else w
                },
            )
        }
        sessionCtrlExecutor.execute {
            RcNative.moveWindowToMonitor(window.hwnd, targetIdx)
        }
    }

    fun setQuality(transform: (QualityPrefs) -> QualityPrefs) {
        val st = _ui.value
        val prev = st.quality
        val next = transform(prev)
        if (next == prev) return
        if (next.showStatsHud != prev.showStatsHud) setMobilePref("show_stats_hud", next.showStatsHud)
        val id = st.activeDevice?.id
        if (id != null && next.copy(showStatsHud = prev.showStatsHud) != prev) {
            if (!saveStream(id, prev, next)) return
            _ui.update { it.copy(quality = next.copy(showStatsHud = it.quality.showStatsHud)) }
        }
        if (next.relayOnly != prev.relayOnly || next.relayTcp != prev.relayTcp) {
            sessionCtrlExecutor.execute {
                if (sessionGen.get() != st.sessionToken) return@execute
                if (next.relayOnly != prev.relayOnly) RcNative.setRelayOnly(next.relayOnly)
                if (next.relayTcp != prev.relayTcp) RcNative.setRelayTcp(next.relayTcp)
            }
        }
        if (next.resPreset != prev.resPreset ||
            next.fpsPreset != prev.fpsPreset ||
            next.mbpsPreset != prev.mbpsPreset ||
            next.yuv444 != prev.yuv444
        ) {
            syncHostQuality()
        }
    }

    private fun saveStream(id: String, prev: QualityPrefs, next: QualityPrefs): Boolean {
        val prefs = RcNative.dispatch("get_mobile_prefs").getJSONObject("prefs")
        val overrides = prefs.getJSONObject("device_streams").optJSONObject(id) ?: JSONObject()
        next.updateStreamOverrides(prev, overrides)
        val r = RcNative.dispatch("set_mobile_stream") { put("peer", id); put("overrides", overrides) }
        if (!r.getBoolean("ok")) showToast(r.getString("error"))
        return r.getBoolean("ok")
    }

    fun toggleAudioEnabled() {
        val cur = _ui.value.audio
        val currentlyActive = cur.enabled && cur.volume > 0
        val nextEnabled = !currentlyActive
        val nextVol = if (nextEnabled) {
            if (cur.volume > 0) cur.volume else cur.lastNonzeroVol.coerceIn(1, 100)
        } else {
            cur.volume
        }
        _ui.update { st ->
            st.copy(audio = st.audio.copy(enabled = nextEnabled, volume = nextVol))
        }
        if (!nextEnabled) {
            audioPlayer.stopAndRelease()
        }
        audioExecutor.execute { RcNative.toggleAudioEnabled() }
    }

    internal fun editVolume(token: Long, generation: Long, control: String, stage: String, value: Int? = null) {
        val st = _ui.value
        if (st.sessionToken != token || st.pageGeneration != generation || st.controlPage != "root") return
        val r = uiEvent(token, "edit") {
            put("control", control); put("stage", stage); value?.let { put("value", it) }
        }
        if (!r.isNull("commit")) commitVolume(token, control, r.getInt("commit"))
    }

    private fun commitVolume(token: Long, control: String, value: Int) {
        sessionCtrlExecutor.execute {
            if (sessionGen.get() != token) return@execute
            if (control == "host_volume") RcNative.setHostAudioVolume(value, true)
            else RcNative.setAudioVolume(value, true)
        }
    }

    fun toggleHostAudioMute() {
        _ui.update { st ->
            val cur = st.audio
            val curDisp = cur.displayHostVolume
            if (curDisp > 0) {
                st.copy(
                    audio = cur.copy(
                        hostVolume = 0,
                        hostLastNonzeroVol = curDisp,
                    ),
                )
            } else {
                val restore = cur.hostLastNonzeroVol.coerceIn(1, 100)
                st.copy(
                    audio = cur.copy(
                        hostVolume = restore,
                        hostLastNonzeroVol = restore,
                    ),
                )
            }
        }
        audioExecutor.execute { RcNative.toggleHostAudioMute() }
    }

    fun setAudioLossless(lossless: Boolean) {
        val cur = _ui.value.audio
        if (cur.lossless == lossless) return
        val next = cur.copy(lossless = lossless)
        _ui.update { it.copy(audio = next) }
        audioExecutor.execute { RcNative.setAudioOptions(next.lossless, next.channels) }
    }

    fun setAudioChannels(channels: Int) {
        val ch = if (channels == 1) 1 else 2
        val cur = _ui.value.audio
        if (cur.channels == ch) return
        val next = cur.copy(channels = ch)
        _ui.update { it.copy(audio = next) }
        audioExecutor.execute { RcNative.setAudioOptions(next.lossless, next.channels) }
    }

    /**
     * Keeps the host's window-thumbnail subscription aligned with the current layer:
     * Hub previews need full thumbnails, while Fullscreen turns them off. Reads the state
     * when it runs on [sessionCtrlExecutor] so rapid toggles converge cleanly.
     */
    private fun syncWatchWindows() {
        sessionCtrlExecutor.execute { sendWatchWindowsNow() }
    }

    private fun sendWatchWindowsNow() {
        val mode = if (_ui.value.layer == AppLayer.Hub) {
            RcNative.WIN_WATCH_FULL
        } else {
            RcNative.WIN_WATCH_OFF
        }
        RcNative.setWatchWindows(mode)
    }

    @Volatile private var fullscreenQualityAt = 0L
    private val fullscreenQuality = Runnable {
        val layer = _ui.value.layer
        if (!cleared && (layer == AppLayer.Fullscreen || layer == AppLayer.Hub)) syncHostQuality()
    }

    private fun deferFullscreenQuality() = deferLayerQuality(180L)

    private fun deferLayerQuality(delayMs: Long) {
        fullscreenQualityAt = SystemClock.uptimeMillis() + delayMs
        mainHandler.removeCallbacks(fullscreenQuality)
        mainHandler.postAtTime(fullscreenQuality, fullscreenQualityAt)
    }

    /**
     * Tells the host which picture to stream for the current layer: the Hub's small live
     * preview gets a fixed low preset, Fullscreen gets the user's choice. Reads the state
     * when it runs on [sessionCtrlExecutor] so quick Hub/Fullscreen toggles always end on the latest.
     */
    private fun syncHostQuality() {
        sessionCtrlExecutor.execute { sendHostQualityNow() }
    }

    private fun sendHostQualityNow() {
        val st = _ui.value
        if (SystemClock.uptimeMillis() < fullscreenQualityAt) return
        if (st.layer == AppLayer.Hub) {
            RcNative.setQuality(0, 0, HUB_PREVIEW_SHORT, HUB_PREVIEW_FPS, HUB_PREVIEW_KBPS, false, false)
            return
        }
        if (st.layer != AppLayer.Fullscreen) return
        val q = st.quality
        val (fitW, fitH, shortSide) = when (q.resPreset) {
            0 -> Triple(3840, 2160, 0) // 自动：默认原生清晰度（上限 4K），弱网时电脑自动降档
            1 -> Triple(0, 0, 0)       // 原生：锁定原始分辨率不降档
            else -> Triple(0, 0, q.resPreset.coerceIn(480, 2160))
        }
        val autoFps = q.fpsPreset == 0
        val fps = if (autoFps) 60 else q.fpsPreset.coerceIn(15, 240)
        val kbps = if (q.mbpsPreset <= 0) 0 else q.mbpsPreset * 1000
        RcNative.setQuality(fitW, fitH, shortSide, fps, kbps, q.yuv444, autoFps)
    }

    private fun migrateMobilePrefs(ctx: Context): Boolean {
        val settings = ctx.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
        val app = JSONObject()
        for (k in listOf("touch_mode", "fullscreen_orientation"))
            if (settings.contains(k)) app.put(k, settings.getString(k, null))
        for (k in listOf("native_multi_touch", "clipboard_sync_enabled"))
            if (settings.contains(k)) app.put(k, settings.getBoolean(k, false))
        val peerKey = Regex("dev_([0-9a-f]{64})_(res|fps|mbps|yuv444|relay_only)")
        val quality = JSONObject()
        val peers = mutableSetOf<String>()
        ctx.getSharedPreferences(QUALITY_PREFS, Context.MODE_PRIVATE).all.forEach { (k, v) ->
            val peer = peerKey.matchEntire(k)?.groupValues?.get(1)
            if (peer != null) peers += peer
            if (peer != null || k == "show_stats_hud") quality.put(k, v)
        }
        val tutorial = ctx.getSharedPreferences("rc_onboarding_v2", Context.MODE_PRIVATE)
        val seen = JSONObject()
        for (k in listOf("seen_hub_fling_v2", "seen_fs_touch_v2", "seen_morph_kb_v2", "seen_gamepad_v2", "force_replay"))
            if (tutorial.contains(k)) seen.put(k, tutorial.getBoolean(k, false))
        return RcNative.dispatch("migrate_mobile_prefs") {
            put("source", "android"); put("peers", JSONArray(peers.toList()))
            put("values", JSONObject().put("rc_settings", app).put("rc_quality_prefs", quality).put("rc_onboarding_v2", seen))
        }.getBoolean("ok")
    }

    private fun applyMobilePrefs(p: JSONObject) {
        val sync = p.getBoolean("clipboard_sync_enabled")
        _ui.update { it.copy(touchMode = TouchMode.fromPref(p.getString("touch_mode")),
            fullscreenOrientation = FullscreenOrientation.fromPref(p.getString("fullscreen_orientation")),
            nativeMultiTouch = p.getBoolean("native_multi_touch"),
            scrollSpeedPct = p.getInt("scroll_speed_pct"),
            trackpadSensitivityPct = p.getInt("trackpad_sensitivity_pct"),
            easyTier = it.easyTier.copy(ipv6 = p.getBoolean("easytier_ipv6")),
            clipboardSyncEnabled = sync,
            quality = it.quality.copy(showStatsHud = p.getBoolean("show_stats_hud"))) }
        mainHandler.post { clipboardSync?.enabled(_ui.value.clipboardSyncEnabled) }
    }

    /** Local input moves the cursor: draw the phone's own until the computer reports again. */
    internal fun hideHostCursor() {
        _hostCursor.update { it.copy(visible = false) }
    }

    fun sendMouseMove(normX: Float, normY: Float) {
        hideHostCursor()
        val x = (normX.coerceIn(0f, 1f) * 65535f).toInt()
        val y = (normY.coerceIn(0f, 1f) * 65535f).toInt()
        RcNative.nativeFeedMouse(sessionGen.get(), RcNative.MOUSE_MOVE, x, y, 0, 0, 0, 0L)
    }

    fun sendMouseDelta(dx: Int, dy: Int) {
        if (dx != 0 || dy != 0) {
            hideHostCursor()
            RcNative.nativeFeedMouse(sessionGen.get(), RcNative.MOUSE_DELTA, 0, 0, 0, dx, dy, 0L)
        }
    }

    val externalMouseState = ExternalMouseState()

    fun sendMouseButton(button: Int, down: Boolean) {
        val kind = if (down) RcNative.MOUSE_BUTTON_DOWN else RcNative.MOUSE_BUTTON_UP
        RcNative.nativeFeedMouse(sessionGen.get(), kind, 0, 0, button, 0, 0, 0L)
    }

    fun recordMouseSecondaryOrBackMotion(nowMs: Long) {
        externalMouseState.recordSecondaryOrBackMotion(nowMs)
    }

    fun recordMouseForwardMotion(nowMs: Long) {
        externalMouseState.recordForwardMotion(nowMs)
    }

    fun handleMouseBackKey(isDown: Boolean, isRepeat: Boolean, nowMs: Long): Boolean =
        externalMouseState.handleMouseBackKey(isDown, isRepeat, nowMs, ::sendMouseButton)

    fun handleMouseForwardKey(isDown: Boolean, isRepeat: Boolean, nowMs: Long): Boolean =
        externalMouseState.handleMouseForwardKey(isDown, isRepeat, nowMs, ::sendMouseButton)

    private fun nativeTouchAllowed(st: RcUiState) = activeKeyboard?.available == true &&
        confirmedTouchMonitor >= 0 && confirmedTouchMonitor == st.currentMonitorIndex &&
        st.nativeMultiTouch && st.touchMode == TouchMode.Direct && !st.virtualKbmOpen

    fun sendTouchFrame(words: IntArray) {
        val st = _ui.value
        if (!st.hostSupportsMultiTouch || (words.isNotEmpty() && !nativeTouchAllowed(st))) return
        RcNative.nativeFeedTouch(sessionGen.get(), words, 0L)
    }

    fun sendGamepadState(state: GamepadState) {
        val session = _ui.value
        val token = sessionGen.get()
        if (session.gamepadDriverStatus == GDRIVER_UNKNOWN) return
        if (state.activeMask != 0 && activeKeyboard?.available != true) return
        RcNative.nativeFeedGamepad(
            token,
            state.slot,
            state.activeMask,
            state.buttons,
            state.lt,
            state.rt,
            state.lx,
            state.ly,
            state.rx,
            state.ry,
        )
    }

    fun installGamepadDriver() {
        _ui.update { it.copy(gamepadDriverBannerDismissed = false) }
        ioExecutor.execute { RcNative.installGamepadDriver() }
    }

    fun dismissGamepadDriverBanner() {
        _ui.update { it.copy(gamepadDriverBannerDismissed = true) }
    }

    fun setVirtualGamepadOpen(open: Boolean) {
        if (open && _ui.value.gamepadDriverStatus == GDRIVER_UNKNOWN) {
            val zh = _ui.value.appLanguage.usesChinese()
            showToast(
                if (!zh) "Remote PC is on an older version; update it to use gamepad"
                else "对方电脑版本较旧，请先更新电脑端以支持手柄"
            )
            return
        }
        if (open && _ui.value.virtualKbmOpen) {
            persistVirtualKbmOpen(false)
        }
        _ui.update {
            it.copy(
                virtualGamepadOpen = open,
                virtualKbmOpen = if (open) false else it.virtualKbmOpen,
            )
        }
        gamepadController?.setVirtualActive(open && activeKeyboard?.available == true)
    }

    private fun requireKbmStore(): VirtualKbmStore =
        checkNotNull(kbmStore) // Loaded before nativeInit can publish the first device/session.

    private fun syncKbmStore(store: VirtualKbmStore) {
        _virtualKbmProfiles.value = store.profiles
        _ui.update { it.copy(virtualKbmActiveProfileId = store.currentProfile.id) }
    }

    fun acknowledgeVirtualKbmRiskNotice() {
        requireKbmStore().acknowledgeRiskNotice()
        _ui.update { it.copy(virtualKbmRiskNoticeAcknowledged = true) }
    }

    private fun persistVirtualKbmOpen(open: Boolean) {
        val devId = _ui.value.activeDevice?.id ?: return
        requireKbmStore().setDeviceOpen(devId, open)
    }

    fun setVirtualKbmOpen(open: Boolean) {
        if (open && _ui.value.virtualGamepadOpen) {
            gamepadController?.setVirtualActive(false)
        }
        persistVirtualKbmOpen(open)
        _ui.update {
            it.copy(
                virtualKbmOpen = open,
                virtualGamepadOpen = if (open) false else it.virtualGamepadOpen,
            )
        }
    }

    fun selectKbmProfile(id: String) {
        val store = requireKbmStore()
        store.select(id)
        syncKbmStore(store)
    }

    fun setKbmCameraMode(mode: KbmCameraMode) {
        val store = requireKbmStore()
        val cur = store.currentProfile
        store.updateSettings(cur.id, mode, cur.sensitivity, cur.opacity)
        syncKbmStore(store)
    }

    fun setVirtualKbmBlankTapMode(mode: KbmBlankTapMode) {
        val store = requireKbmStore()
        store.updateBlankTapMode(mode)
        syncKbmStore(store)
    }

    fun saveVirtualKbmPillPos(isPortrait: Boolean, pos: KbmPillPos) {
        val store = requireKbmStore()
        store.savePillPos(isPortrait, pos)
        _virtualKbmPillPositions.value = store.pillPositions()
    }

    fun setKbmSensitivity(sensitivity: Float) {
        val store = requireKbmStore()
        val cur = store.currentProfile
        store.updateSettings(cur.id, cur.cameraMode, sensitivity, cur.opacity)
        syncKbmStore(store)
    }

    fun setKbmOpacity(opacity: Float) {
        val store = requireKbmStore()
        val cur = store.currentProfile
        store.updateSettings(cur.id, cur.cameraMode, cur.sensitivity, opacity)
        syncKbmStore(store)
    }

    fun setVirtualKbmGyro(mode: KbmGyroMode, sensitivity: Float) {
        val store = requireKbmStore()
        store.updateGyro(mode, sensitivity)
        syncKbmStore(store)
    }

    fun setKbmGyroMode(mode: KbmGyroMode) {
        val store = requireKbmStore()
        setVirtualKbmGyro(mode, store.currentProfile.gyroSensitivity)
    }

    fun setKbmGyroSensitivity(sensitivity: Float) {
        val store = requireKbmStore()
        setVirtualKbmGyro(store.currentProfile.gyroMode, sensitivity)
    }

    fun saveKbmLayout(isPortrait: Boolean, controls: List<KbmControl>) {
        val store = requireKbmStore()
        val suffix = MobileUiStrings.displayVdModeCustom(_ui.value.appLanguage.usesChinese())
        store.updateLayout(store.currentProfile.id, isPortrait, controls, suffix)
        syncKbmStore(store)
    }

    fun createKbmProfile() {
        val store = requireKbmStore()
        val zh = _ui.value.appLanguage.usesChinese()
        val idx = store.profiles.count { !it.builtin } + 1
        store.create("${MobileUiStrings.kbmNewProfile(zh)} $idx")
        syncKbmStore(store)
    }

    fun renameKbmProfile(id: String, name: String) {
        val store = requireKbmStore()
        store.rename(id, name)
        syncKbmStore(store)
    }

    fun duplicateKbmProfile(id: String) {
        val store = requireKbmStore()
        val suffix = MobileUiStrings.displayVdModeCustom(_ui.value.appLanguage.usesChinese())
        store.duplicate(id, suffix)
        syncKbmStore(store)
    }

    fun deleteKbmProfile(id: String) {
        val store = requireKbmStore()
        val targetName = store.profiles.find { it.id == id }?.name ?: return
        if (store.delete(id)) {
            syncKbmStore(store)
            _deletedKbmProfileName.value = targetName
            mainHandler.removeCallbacks(clearDeletedKbmName)
            mainHandler.postDelayed(clearDeletedKbmName, 3000L)
        }
    }

    fun undoDeleteKbmProfile() {
        val store = requireKbmStore()
        mainHandler.removeCallbacks(clearDeletedKbmName)
        _deletedKbmProfileName.value = null
        if (store.undoDelete()) {
            syncKbmStore(store)
        }
    }

    fun exportKbmShareCode(profile: KbmProfile): String = VirtualKbmCodec.encodeShareCode(profile)

    fun importKbmShareCode(raw: String): KbmImportResult {
        val store = requireKbmStore()
        val result = store.importShareCode(raw)
        if (result is KbmImportResult.Success) {
            syncKbmStore(store)
        }
        return result
    }

    fun updateVirtualGamepad(
        buttons: Int,
        lt: Int,
        rt: Int,
        lx: Int,
        ly: Int,
        rx: Int,
        ry: Int,
    ) {
        if (activeKeyboard?.available != true) return
        gamepadController?.updateVirtualState(buttons, lt, rt, lx, ly, rx, ry)
    }

    fun handleGamepadKeyEvent(event: KeyEvent): Boolean {
        if (activeKeyboard?.available != true) return false
        return gamepadController?.onKeyEvent(event) == true
    }

    fun handleGamepadMotionEvent(event: MotionEvent): Boolean {
        if (activeKeyboard?.available != true) return false
        return gamepadController?.onGenericMotionEvent(event) == true
    }

    fun onGamepadPause() {
        gamepadController?.disconnectAll()
        _ui.update { if (it.virtualGamepadOpen) it.copy(virtualGamepadOpen = false) else it }
    }

    fun sendWheel(delta: Int, horizontal: Boolean = false) {
        if (horizontal) {
            RcNative.nativeFeedMouse(sessionGen.get(), RcNative.MOUSE_WHEEL_H, 0, 0, 0, delta, 0, 0L)
        } else {
            RcNative.nativeFeedMouse(sessionGen.get(), RcNative.MOUSE_WHEEL_V, 0, 0, 0, 0, delta, 0L)
        }
    }

    // Input calls only queue a message: they run right here so keys, text and
    // sticky-modifier releases reach the host in the order they were made.
    fun releaseAllInput() {
        externalMouseState.releaseAll(::sendMouseButton)
        activeKeyboard?.forgetReleased()
        RcNative.releaseAll()
    }



    private fun refreshUnlockMeta(ctx: Context) {
        val meta = UnlockVault.listMeta(ctx)
        _ui.update { it.copy(unlockVaultMeta = meta) }
    }

    fun saveUnlockCredential(
        hostId: String,
        secret: String,
        isPin: Boolean,
        auto: Boolean,
        onResult: ((Boolean) -> Unit)? = null,
    ): Boolean {
        val ctx = appContext ?: return false
        val error = MobileUiStrings.securityUnlockCredSaveFailed(_ui.value.appLanguage.usesChinese())
        val valid = secret.toByteArray(Charsets.UTF_8).let { bytes ->
            UnlockVault.validInput(hostId, bytes.size).also { bytes.fill(0) }
        }
        if (!valid) {
            showToast(error)
            return false
        }
        lifecycleExecutor.execute {
            val saved = UnlockVault.save(ctx, hostId, secret, isPin, auto)
            if (saved) {
                refreshUnlockMeta(ctx)
                showToast(MobileUiStrings.securityUnlockCredSaved(_ui.value.appLanguage.usesChinese()))
            } else {
                showToast(error)
            }
            onResult?.let { cb -> mainHandler.post { cb(saved) } }
        }
        return true
    }

    fun setUnlockAuto(hostId: String, auto: Boolean) {
        val ctx = appContext ?: return
        lifecycleExecutor.execute {
            if (UnlockVault.setAuto(ctx, hostId, auto)) refreshUnlockMeta(ctx)
        }
    }

    fun clearUnlockCredential(hostId: String) {
        val ctx = appContext ?: return
        lifecycleExecutor.execute {
            if (UnlockVault.remove(ctx, hostId)) {
                refreshUnlockMeta(ctx)
                showToast(MobileUiStrings.securityUnlockCredCleared(_ui.value.appLanguage.usesChinese()))
            }
        }
    }

    fun requestManualUnlock() {
        requestStoredUnlock(sessionGen.get(), auto = false)
    }

    private fun requestStoredUnlock(token: Long, auto: Boolean) {
        val ctx = appContext ?: return
        val devId = _ui.value.activeDevice?.id ?: return
        fun stillEligible(): Boolean {
            val st = _ui.value
            return !cleared && sessionGen.get() == token && st.activeDevice?.id == devId &&
                st.remoteLocked && st.remoteCanUnlock
        }
        viewModelScope.launch(lifecycleDispatcher) {
            if (!stillEligible() || (auto && autoUnlockSent)) return@launch
            val entry = UnlockVault.decrypt(ctx, devId)
            if (entry == null) {
                if (!auto && stillEligible()) {
                    showToast(MobileUiStrings.securityUnlockCredMissing(_ui.value.appLanguage.usesChinese()))
                }
                return@launch
            }
            val (secret, meta) = entry
            if (!stillEligible() || (auto && !meta.auto)) return@launch
            sessionCtrlExecutor.execute {
                if (!stillEligible()) return@execute
                val saved = _ui.value.unlockVaultMeta[devId] ?: return@execute
                if (auto && (autoUnlockSent || !saved.auto)) return@execute
                if (auto) autoUnlockSent = true
                _ui.update { it.copy(unlockBusy = true, unlockError = null) }
                RcNative.sendUnlock(secret, meta.isPin, auto)
            }
        }
    }

    fun submitUnlockPassword(secret: String, saveToVault: Boolean) {
        if (secret.isEmpty()) return
        val devId = _ui.value.activeDevice?.id ?: return
        pendingUnlockSave = if (saveToVault) devId to secret else null
        _ui.update { it.copy(unlockBusy = true, unlockError = null) }
        sessionCtrlExecutor.execute {
            RcNative.sendUnlock(secret, false, false)
        }
    }

    fun sendKey(scan: Int, down: Boolean) {
        RcNative.nativeFeedKey(sessionGen.get(), scan, down)
    }



    fun attachSurface(layer: AppLayer, surface: Surface) {
        decoder.attachSurface(layer.ordinal, surface)
    }

    fun detachSurface(layer: AppLayer, surface: Surface) {
        decoder.detachSurface(layer.ordinal, surface)
    }

    fun showToast(message: String) {
        _ui.update { it.copy(toastMessage = message) }
        mainHandler.removeCallbacks(clearToastRunnable)
        mainHandler.postDelayed(clearToastRunnable, 2400L)
    }

    private val clearToastRunnable = Runnable {
        _ui.update { it.copy(toastMessage = null) }
    }

    // ---- NativeCallback (invoked from Rust Tokio/worker threads) ----

    override fun onStatePatch(domainId: Int, json: String) {
        if (domainId == RcNative.DOMAIN_DEVICES) {
            handleDevicesUpdated(json)
            return
        }
        val o = runCatching { JSONObject(json) }.getOrNull() ?: return
        val token = o.optLong("token", 0L)
        when (domainId) {
            15 -> if (o.getString("op") == "mobile_prefs" && o.getBoolean("migrated")) applyMobilePrefs(o.getJSONObject("prefs"))
            RcNative.DOMAIN_SESSION -> when (o.optString("op")) {
                "" -> handleSessionState(token, o.optString("state"), o.optString("message"))
                "route_changed" -> handleRouteChanged(token, o.optBoolean("relay_only"))
                "host_mac" -> handleHostMac(token, o.optBoolean("mac"))
                "host_linux" -> handleHostLinux(token, o.optBoolean("linux"))
            }
            RcNative.DOMAIN_STREAM_INFO -> handleStreamInfo(token, o)
            RcNative.DOMAIN_MONITORS -> handleMonitors(
                token,
                o.optString("monitors_json"),
                o.getJSONObject("view").optJSONObject("session")?.optJSONObject("display")?.getInt("index"),
            )
            RcNative.DOMAIN_WINDOWS -> handleWindows(token, o.optString("windows_json"))
            RcNative.DOMAIN_STATS -> handleStats(
                token,
                o.optInt("fps"),
                o.optInt("kbps"),
                o.optInt("rtt_ms"),
                o.optString("path_kind"),
            )
            RcNative.DOMAIN_HINT -> handleHint(token, o.optInt("code"), o.optString("message"))
            RcNative.DOMAIN_NOTICE -> handleNotice(token, o.optString("message"))
            RcNative.DOMAIN_CURSOR -> when (o.optString("op")) {
                "use" -> handleCursorUse(token, o.optInt("id"))
                "hidden" -> handleCursorHidden(token)
                "meta" -> handleCursorMeta(token, o.optInt("kind"))
            }
            RcNative.DOMAIN_AUDIO -> handleAudioState(token, o.optString("audio_json"))
            RcNative.DOMAIN_VDISPLAY -> when (o.optString("op")) {
                "driver_status" -> handleVdriverStatus(token, o.optInt("status"), o.optString("error"))
                "error" -> handleVdisplayError(token, o.optString("message"))
                "pref" -> handleVdisplayPref(token, o.optString("pref_json"))
            }
            RcNative.DOMAIN_SECURITY -> when (o.optString("op")) {
                "privacy" -> handlePrivacyScreenState(
                    token,
                    o.optBoolean("on"),
                    o.optString("error"),
                    o.optBoolean("allowed"),
                    o.optBoolean("physical"),
                )
                "lock_state" -> handleLockState(token, o.getBoolean("locked"), o.optBoolean("can_unlock"))
                "unlock_result" -> handleUnlockResult(token, o.optBoolean("ok"), o.optInt("reason"))
            }
            RcNative.DOMAIN_FILES -> when (o.optString("op")) {
                "pending" -> handleFilePending(o.optString("data"))
                "transfers" -> handleFileTransfersUpdated(o.getString("data"), o.getJSONArray("rows"))
                "file_view" -> mainHandler.post { applyFileRows(o.getJSONArray("rows")) }
            }
            RcNative.DOMAIN_INPUT -> when (o.optString("op")) {
                "retire_preedit", "confirmed_tap", "click_feedback", "pinch_ended", "toggle_keyboard" ->
                    if (android.os.Looper.myLooper() == mainHandler.looper) {
                        if (liveSurface?.patch(token, o) == true && o.optString("op") == "confirmed_tap" && !o.isNull("seq"))
                            imeSeq = o.getLong("seq")
                    }
                "ime_chord_text" -> if (android.os.Looper.myLooper() == mainHandler.looper && keyboardAllowed(token)) {
                    activeKeyboard?.acceptChord(token, o.getLong("generation"), o.getString("text"))
                }
                "relative_mouse" -> handleRelativeMouse(token, o.optBoolean("active"))
                "touch_capability" -> handleTouchCapability(token, o.optBoolean("supported"))
                "ime_target" -> handleImeTarget(token, o.getLong("seq"), o.optJSONObject("auto_ime"))
                "gamepad_rumble" -> handleGamepadRumble(
                    token,
                    o.optInt("slot"),
                    o.optInt("large_motor"),
                    o.optInt("small_motor"),
                )
                "gamepad_driver" -> handleGamepadDriverStatus(token, o.optInt("status"), o.optString("error"))
            }
        }
        o.optJSONObject("view")?.let { view ->
            val session = view.optJSONObject("session") ?: return@let
            val generation = session.getLong("token")
            val hwnd = session.getString("hwnd").toULong().toLong()
            val page = if (session.isNull("page")) null else session.getString("page")
            _ui.update { st ->
                if (st.sessionToken != generation || sessionGen.get() != generation) st else st.copy(
                    layer = if (view.getString("layer") == "fullscreen") AppLayer.Fullscreen else AppLayer.Hub,
                    controlPage = page, pageGeneration = if (st.controlPage == page) st.pageGeneration else st.pageGeneration + 1,
                    activeWindow = st.windows.firstOrNull { hwnd != 0L && it.hwnd == hwnd },
                )
            }
        }
    }

    override fun onBinary(sessionToken: Long, kind: Int, metaJson: String, data: ByteArray) {
        val meta = runCatching { JSONObject(metaJson) }.getOrNull() ?: return
        when (kind) {
            RcNative.BIN_APP_ICON -> handleAppIcon(sessionToken, meta.optString("app_key"), data)
            RcNative.BIN_WINDOW_THUMB -> handleWindowThumb(sessionToken, extractJsonU64(metaJson, "hwnd")?.toLong() ?: return, data)
            RcNative.BIN_CURSOR_SHAPE -> handleCursorShape(
                sessionToken = sessionToken,
                id = meta.optInt("id"),
                width = meta.optInt("width"),
                height = meta.optInt("height"),
                dispWidth = meta.optInt("disp_w"),
                dispHeight = meta.optInt("disp_h"),
                hotX = meta.optInt("hot_x"),
                hotY = meta.optInt("hot_y"),
                rgba = data,
            )
            RcNative.BIN_CLIPBOARD -> handleClipboard(
                sessionToken = sessionToken,
                format = meta.optInt("format"),
                fingerprint = extractJsonU64(metaJson, "fingerprint") ?: return,
                data = data,
            )
        }
    }

    override fun onCursorPos(sessionToken: Long, xNorm: Float, yNorm: Float, visible: Boolean) {
        if (sessionGen.get() != sessionToken) return
        val x = (xNorm.coerceIn(0f, 1f) * 65535f).roundToInt()
        val y = (yNorm.coerceIn(0f, 1f) * 65535f).roundToInt()
        // Position precedes CursorUse/Shape on recovery. Store it immediately; visibility is a draw decision.
        _hostCursor.value = HostCursor(visible, x, y)
    }

    private fun handleDevicesUpdated(devicesJson: String) {
        val parsed = runCatching { JSONObject(devicesJson) }.getOrNull() ?: return
        val localId = parsed.optString("device_id", "")
        val relays = RelaySettings.fromSnapshot(parsed)
        val arr = parsed.optJSONArray("devices") ?: JSONArray()
        val list = ArrayList<DeviceItem>(arr.length())
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            list.add(
                DeviceItem(
                    id = o.optString("id"),
                    shortId = o.optString("short_id"),
                    name = o.optString("name"),
                    form = o.optString("form", ""),
                    status = o.optString("status"),
                    rttMs = o.optInt("rtt_ms"),
                    path = o.optString("path"),
                    onLan = o.optBoolean("on_lan"),
                    remembered = o.optBoolean("remembered"),
                    hasSelfHostedRelay = o.optBoolean("has_self_hosted_relay", false),
                    ask = o.optString("ask", "none"),
                    error = o.optString("error"),
                ),
            )
        }
        _devices.value = list
        _ui.update { st ->
            // Lobby RTT/status churn belongs to devices; session UI only follows these attributes.
            val updatedActive = st.activeDevice?.let { cur ->
                val fresh = list.find { it.id == cur.id }
                if (fresh != null && (fresh.name != cur.name || fresh.hasSelfHostedRelay != cur.hasSelfHostedRelay)) fresh else cur
            }
            st.copy(
                localDeviceId = localId,
                relays = relays,
                activeDevice = updatedActive,
            )
        }
    }

    private fun maybeAutoOpenNoDisplay(st: RcUiState): RcUiState {
        val shouldOpen = st.sessionPhase == SessionPhase.Connected &&
            st.hintCode == HINT_NO_DISPLAY &&
            st.vdriverStatus == VDRIVER_INSTALLED &&
            !st.vdisplayPref.hasAuto &&
            !st.noDisplayDismissed &&
            !st.createDisplayOpen
        return if (shouldOpen) {
            st.copy(createDisplayOpen = true, createDisplayForNoDisplay = true)
        } else {
            st
        }
    }

    private fun handleSessionState(sessionToken: Long, state: String, message: String) {
        if (sessionGen.get() != sessionToken) return
        val phase = when (state) {
            "connecting" -> SessionPhase.Connecting
            "waiting_consent" -> SessionPhase.WaitingConsent
            "connected" -> SessionPhase.Connected
            "paused" -> SessionPhase.Paused
            "disconnected" -> SessionPhase.Disconnected
            "error" -> SessionPhase.Error
            else -> SessionPhase.Idle
        }
        // Fullscreen shows nothing about a lost session: the hub says why and offers to reconnect.
        val leave = phase.ended && _ui.value.layer == AppLayer.Fullscreen
        val resetGamepad = phase != SessionPhase.Connected && phase != SessionPhase.Paused
        if (resetGamepad) confirmedTouchMonitor = -1
        if (phase == SessionPhase.Paused && _ui.value.hostSupportsMultiTouch) sendTouchFrame(IntArray(0))
        _ui.update { st ->
            if (sessionGen.get() != sessionToken) return@update st
            maybeAutoOpenNoDisplay(
                st.copy(
                    sessionPhase = phase,
                    streamMeta = if (phase.ended) StreamMeta() else st.streamMeta,
                    hasFirstFrame = !phase.ended && st.hasFirstFrame,
                    keyboardEpoch = if (st.sessionPhase == SessionPhase.Connected && phase != st.sessionPhase) st.keyboardEpoch + 1 else st.keyboardEpoch,
                    hostSupportsMultiTouch = if (phase == SessionPhase.Connected || phase == SessionPhase.Paused) st.hostSupportsMultiTouch else false,
                    pendingPrivacy = if (phase == SessionPhase.Connected) st.pendingPrivacy else null,
                    sessionMessage = message,
                    layer = if (leave) AppLayer.Hub else st.layer,
                    activeWindow = if (leave) null else st.activeWindow,
                    virtualGamepadOpen = if (resetGamepad) false else st.virtualGamepadOpen,
                    virtualKbmOpen = resolveSessionVirtualKbmOpen(
                        prevPhase = st.sessionPhase,
                        nextPhase = phase,
                        prevOpen = st.virtualKbmOpen,
                        gamepadOpen = if (resetGamepad) false else st.virtualGamepadOpen,
                        rememberedOpen = st.activeDevice?.id?.let { requireKbmStore().isDeviceOpen(it) } == true,
                    ),
                    gamepadDriverStatus = if (resetGamepad) GDRIVER_UNKNOWN else st.gamepadDriverStatus,
                    gamepadDriverError = if (resetGamepad) "" else st.gamepadDriverError,
                    remoteRelativeMouse = if (phase == SessionPhase.Connected) st.remoteRelativeMouse else false,
                ),
            )
        }
        mainHandler.post {
            if (sessionGen.get() == sessionToken) {
                clipboardSync?.session(sessionToken.takeIf {
                    phase == SessionPhase.Connected || phase == SessionPhase.Paused
                })
                if (phase == SessionPhase.Connected) clipboardSync?.resume()
            }
        }
        if (leave && !cleared) {
            fullscreenQualityAt = 0L
            mainHandler.removeCallbacks(fullscreenQuality)
            runCatching { decoder.setActiveLayer(AppLayer.Hub.ordinal) }
        }
        if (phase != SessionPhase.Connected && phase != SessionPhase.Paused) {
            _liveStats.value = LiveStats()
        }
        if (cleared) {
            // Nothing shows this session any more: once it ends, only its service is left.
            if (serviceDeviceName(_ui.value) == null) {
                appContext?.let { SessionService.stopOrphaned(it) }
            }
            return
        }
        if (phase == SessionPhase.Connected) {
            syncHostQuality()
            syncWatchWindows()
        } else {
            audioPlayer.stopAndRelease()
        }
    }

    private fun handleStreamInfo(sessionToken: Long, info: JSONObject) {
        if (sessionGen.get() != sessionToken) return
        decoder.onStreamInfo(sessionToken)
        _ui.update { st -> if (sessionGen.get() == sessionToken) st.withStreamInfo(info) else st }
    }

    private fun handleMonitors(sessionToken: Long, monitorsJson: String, currentIndex: Int?) {
        if (sessionGen.get() != sessionToken) return
        val arr = runCatching { JSONArray(monitorsJson) }.getOrNull() ?: return
        val list = ArrayList<MonitorInfo>(arr.length())
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            list.add(
                MonitorInfo(
                    index = o.optInt("index", i),
                    name = o.optString("name"),
                    id = o.optString("id"),
                    x = o.optInt("x"),
                    y = o.optInt("y"),
                    width = o.optInt("width"),
                    height = o.optInt("height"),
                    primary = o.optBoolean("primary"),
                    rotation = o.optInt("rotation"),
                    hz = o.optInt("hz", 60),
                    isVirtual = o.optBoolean("is_virtual", false),
                    kind = o.optInt("kind", 0),
                    slot = o.optInt("slot", 0),
                    dpiPercent = o.optInt("dpi_percent"),
                    dpiSteps = o.optJSONArray("dpi_steps")?.let { steps ->
                        List(steps.length()) { steps.getInt(it) }
                    }.orEmpty(),
                    physicalOff = o.optBoolean("physical_off", false),
                    canPhysicalOff = o.optBoolean("can_physical_off", false),
                ),
            )
        }
        val clamped = list.indexOfFirst { it.index == currentIndex }
        confirmedTouchMonitor = clamped
        val prevState = _ui.value
        val prevId = prevState.monitors.getOrNull(prevState.currentMonitorIndex)?.id
        val nextId = list.getOrNull(clamped)?.id
        if (prevState.hasFirstFrame && prevId != null && nextId != null && prevId != nextId) {
            decoder.markStreamSwitch(sessionToken)
        }
        _ui.update {
            if (sessionGen.get() != sessionToken) return@update it
            it.copy(
                monitors = list,
                currentMonitorIndex = clamped.coerceAtLeast(0),
            )
        }
    }

    private fun handleWindows(sessionToken: Long, windowsJson: String) {
        if (sessionGen.get() != sessionToken) return
        // Read hwnd as a decimal token; org.json converts an unsigned 64-bit number to Double.
        val list = android.util.JsonReader(windowsJson.reader()).use { r ->
            val windows = ArrayList<RunningWindowItem>()
            r.beginArray()
            while (r.hasNext()) {
                var hwnd = 0uL; var key = ""; var name = ""; var title = ""
                var monitor = 0; var minimized = false
                var x = 0f; var y = 0f; var w = 0f; var h = 0f
                fun fraction() = r.nextDouble().toFloat().coerceIn(0f, 1f)
                r.beginObject()
                while (r.hasNext()) when (r.nextName()) {
                    "hwnd" -> hwnd = r.nextString().toULong()
                    "app_key" -> key = r.nextString()
                    "app_name" -> name = r.nextString()
                    "title" -> title = r.nextString()
                    "monitor" -> monitor = r.nextInt()
                    "minimized" -> minimized = r.nextBoolean()
                    "rx" -> x = fraction(); "ry" -> y = fraction(); "rw" -> w = fraction(); "rh" -> h = fraction()
                    else -> r.skipValue()
                }
                r.endObject()
                windows += RunningWindowItem(hwnd.toLong(), hwnd.toString(), key, name, title, monitor, minimized, x, y, w, h)
            }
            r.endArray()
            windows
        }
        val liveHwnds = list.mapTo(HashSet(list.size)) { it.hwnd }
        synchronized(visualLock) {
            if (sessionGen.get() != sessionToken) return
            pendingThumbs.keys.retainAll(liveHwnds)
            if (decodingThumb !in liveHwnds) decodingThumb = null
            if (thumbs.keys.retainAll(liveHwnds)) {
                scheduleHubAssets()
            }
        }
        _ui.update { st ->
            if (sessionGen.get() != sessionToken) return@update st
            st.copy(windows = list)
        }
    }

    private fun handleAppIcon(sessionToken: Long, appKey: String, pngBytes: ByteArray) {
        if (pngBytes.isEmpty() || sessionGen.get() != sessionToken) return
        decodeImage {
            if (sessionGen.get() != sessionToken || _ui.value.activeDevice == null) return@decodeImage
            val decoded = runCatching {
                val rawBmp = BitmapFactory.decodeByteArray(pngBytes, 0, pngBytes.size) ?: return@runCatching null
                rawBmp.asImageBitmap() to DockIconNormalizer.normalize(rawBmp)
            }.getOrNull() ?: return@decodeImage
            synchronized(visualLock) {
                if (sessionGen.get() != sessionToken || _ui.value.activeDevice == null) return@decodeImage
                icons.putLimited(appKey, decoded.first, 128)
                docks.putLimited(appKey, decoded.second, 128)
                scheduleHubAssets()
            }
        }
    }

    private fun handleWindowThumb(sessionToken: Long, hwnd: Long, pngBytes: ByteArray) {
        if (pngBytes.isEmpty()) return
        synchronized(visualLock) {
            if (sessionGen.get() != sessionToken || _ui.value.activeDevice == null || cleared) return
            pendingThumbs.putLimited(hwnd, pngBytes, 64)
            if (!thumbWorkerActive) {
                thumbWorkerActive = true
                imageExecutor.execute { decodeThumb(sessionToken) }
            }
        }
    }

    private fun decodeThumb(token: Long) {
        val (hwnd, bytes) = synchronized(visualLock) {
            if (token != sessionGen.get() || cleared) return
            val entry = pendingThumbs.entries.firstOrNull()
            if (entry == null) {
                thumbWorkerActive = false
                return
            }
            decodingThumb = entry.key
            (entry.key to entry.value).also { pendingThumbs.remove(entry.key) }
        }
        try {
            val bmp = runCatching {
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            }.getOrNull()
            if (bmp != null) {
                synchronized(visualLock) {
                    if (token == sessionGen.get() && !cleared && decodingThumb == hwnd) {
                        thumbs.putLimited(hwnd, bmp, 64)
                        scheduleHubAssets()
                    }
                }
            }
        } finally {
            synchronized(visualLock) {
                if (token == sessionGen.get() && !cleared) {
                    decodingThumb = null
                    thumbWorkerActive = pendingThumbs.isNotEmpty()
                    if (thumbWorkerActive) imageExecutor.execute { decodeThumb(token) }
                }
            }
        }
    }

    private fun handleStats(sessionToken: Long, fps: Int, kbps: Int, rttMs: Int, pathKind: String) {
        if (sessionGen.get() != sessionToken) return
        _liveStats.value = LiveStats(fps = fps, kbps = kbps, rttMs = rttMs, pathKind = pathKind)
    }

    private fun handleHint(sessionToken: Long, code: Int, message: String) {
        if (sessionGen.get() != sessionToken) return
        _ui.update { st ->
            val cleared = code != HINT_NO_DISPLAY
            val next = st.copy(
                hintCode = code,
                hintMessage = message,
                noDisplayDismissed = if (cleared) false else st.noDisplayDismissed,
                createDisplayOpen = if (cleared && st.createDisplayForNoDisplay) false else st.createDisplayOpen,
                createDisplayForNoDisplay = if (cleared) false else st.createDisplayForNoDisplay,
            )
            maybeAutoOpenNoDisplay(next)
        }
    }

    private fun handleNotice(sessionToken: Long, message: String) {
        if (sessionToken != 0L && sessionGen.get() != sessionToken) return
        if (message.isNotEmpty()) {
            mainHandler.post { showToast(message) }
        }
    }

    private fun CursorVisualState.withArrow(): CursorVisualState =
        if (cursorMetaKind == 3 && cursorVisible) {
            val g = cursorGlyphs[currentCursorId]
            if (g != null && g != arrowGlyph) copy(arrowGlyph = g) else this
        } else this

    private fun handleCursorShape(
        sessionToken: Long,
        id: Int,
        width: Int,
        height: Int,
        dispWidth: Int,
        dispHeight: Int,
        hotX: Int,
        hotY: Int,
        rgba: ByteArray,
    ) {
        if (sessionGen.get() != sessionToken) return
        if (width <= 0 || height <= 0 || width.toLong() * height > rgba.size / 4) return
        val selection = synchronized(visualLock) {
            if (sessionGen.get() != sessionToken || cleared) return
            ++cursorSelection
        }
        decodeImage {
            if (sessionGen.get() != sessionToken) return@decodeImage
            val bmp = runCatching {
                Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).apply {
                    copyPixelsFromBuffer(ByteBuffer.wrap(rgba))
                }
            }.getOrNull() ?: return@decodeImage
            val glyph = CursorGlyph(
                bmp.asImageBitmap(), width, height,
                if (dispWidth > 0) dispWidth else width, if (dispHeight > 0) dispHeight else height,
                hotX.coerceIn(0, width - 1), hotY.coerceIn(0, height - 1),
            )
            synchronized(visualLock) {
                if (sessionGen.get() != sessionToken || cleared) return@decodeImage
                glyphs.putLimited(id, glyph, 64)
                val st = _cursorVisual.value
                // A subsequent Use/Hidden takes precedence over the asynchronous decode.
                _cursorVisual.value = (if (selection == cursorSelection) {
                    localCursorOverride = false
                    st.copy(cursorGlyphs = glyphs.toMap(), currentCursorId = id, cursorVisible = true)
                } else st.copy(cursorGlyphs = glyphs.toMap())).withArrow()
            }
        }
    }

    private fun handleCursorUse(sessionToken: Long, id: Int) {
        synchronized(visualLock) {
            if (sessionGen.get() != sessionToken) return
            cursorSelection++
            localCursorOverride = false
            glyphs[id] // refresh LRU order on reuse
            val st = _cursorVisual.value
            val next = if (st.currentCursorId != id || !st.cursorVisible) {
                st.copy(currentCursorId = id, cursorVisible = true)
            } else st
            val updated = next.withArrow()
            if (updated !== st) _cursorVisual.value = updated
        }
    }

    private fun handleCursorHidden(sessionToken: Long) {
        synchronized(visualLock) {
            if (sessionGen.get() != sessionToken) return
            cursorSelection++
            val pos = _hostCursor.value
            if (pos.visible) _hostCursor.value = pos.copy(visible = false)
            val st = _cursorVisual.value
            if (st.cursorVisible || st.cursorMetaKind != 0 || localCursorOverride) {
                localCursorOverride = false
                _cursorVisual.value = st.copy(cursorVisible = false, cursorHiddenSeq = st.cursorHiddenSeq + 1, cursorMetaKind = 0)
            }
        }
    }

    private fun handleCursorMeta(sessionToken: Long, kind: Int) {
        synchronized(visualLock) {
            if (sessionGen.get() != sessionToken) return
            val st = _cursorVisual.value
            val next = if (st.cursorMetaKind != kind) st.copy(cursorMetaKind = kind) else st
            val updated = next.withArrow()
            if (updated !== st) _cursorVisual.value = updated
        }
    }

    private fun handleTouchCapability(sessionToken: Long, supported: Boolean) {
        if (sessionGen.get() != sessionToken) return
        if (!supported) confirmedTouchMonitor = -1
        _ui.update { if (sessionGen.get() == sessionToken) it.copy(hostSupportsMultiTouch = supported) else it }
    }

    private fun handleHostMac(sessionToken: Long, mac: Boolean) {
        if (sessionGen.get() != sessionToken) return
        _ui.update { if (sessionGen.get() == sessionToken && it.hostMac != mac) it.copy(hostMac = mac) else it }
        val devId = _ui.value.activeDevice?.id
        val ctx = appContext
        if (sessionGen.get() == sessionToken && !devId.isNullOrEmpty() && ctx != null) saveHostMacHint(ctx, devId, mac)
    }

    private fun handleHostLinux(sessionToken: Long, linux: Boolean) {
        if (sessionGen.get() != sessionToken) return
        _ui.update { if (sessionGen.get() == sessionToken && it.hostLinux != linux) it.copy(hostLinux = linux) else it }
    }

    /** Whether this device was a Mac host last time (`host_mac_<id>`; only Macs are stored). */
    private fun loadHostMacHint(ctx: Context, deviceId: String): Boolean =
        ctx.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE).getBoolean(HOST_MAC_PREFIX + deviceId, false)

    private fun saveHostMacHint(ctx: Context, deviceId: String, mac: Boolean) {
        val sp = ctx.getSharedPreferences(SETTINGS_PREFS, Context.MODE_PRIVATE)
        val key = HOST_MAC_PREFIX + deviceId
        if (sp.getBoolean(key, false) == mac) return
        if (mac) sp.edit().putBoolean(key, true).apply() else sp.edit().remove(key).apply()
    }

    private fun handleRelativeMouse(sessionToken: Long, active: Boolean) {
        if (sessionGen.get() == sessionToken && active) {
            _hostCursor.value = _hostCursor.value.copy(visible = false)
        }
        _ui.update { st ->
            if (sessionGen.get() != sessionToken || st.remoteRelativeMouse == active) st
            else st.copy(remoteRelativeMouse = active)
        }
    }

    private fun handleVdriverStatus(sessionToken: Long, status: Int, error: String) {
        if (sessionGen.get() != sessionToken) return
        _ui.update { st ->
            maybeAutoOpenNoDisplay(
                st.copy(
                    vdriverStatus = status,
                    vdriverError = error,
                ),
            )
        }
    }

    private fun handleVdisplayError(sessionToken: Long, message: String) {
        if (sessionGen.get() != sessionToken) return
        if (message.isNotEmpty()) {
            _ui.update { it.copy(vdisplayError = message) }
            mainHandler.post { showToast(message) }
        }
    }

    private fun handleGamepadRumble(sessionToken: Long, slot: Int, largeMotor: Int, smallMotor: Int) {
        if (sessionGen.get() != sessionToken) return
        gamepadController?.onRumble(slot, largeMotor, smallMotor)
    }

    private fun handleGamepadDriverStatus(sessionToken: Long, status: Int, error: String) {
        if (sessionGen.get() != sessionToken) return
        val prevStatus = _ui.value.gamepadDriverStatus
        val zh = _ui.value.appLanguage.usesChinese()
        _ui.update {
            it.copy(
                gamepadDriverStatus = status,
                gamepadDriverError = error,
                gamepadDriverBannerDismissed = if (status == GDRIVER_NOT_INSTALLED || status == GDRIVER_FAILED) {
                    false
                } else {
                    it.gamepadDriverBannerDismissed
                },
            )
        }
        when (status) {
            GDRIVER_INSTALLED -> {
                if (prevStatus != GDRIVER_UNKNOWN && prevStatus != GDRIVER_INSTALLED) {
                    mainHandler.post { showToast(MobileUiStrings.gamepadGamepadDriverInstalled(zh)) }
                }
            }
            GDRIVER_FAILED -> mainHandler.post {
                val msg = if (error.isNotBlank()) "${MobileUiStrings.gamepadGamepadDriverFailed(zh)}：$error" else MobileUiStrings.gamepadGamepadDriverFailed(zh)
                showToast(msg)
            }
        }
    }

    private fun handlePrivacyScreenState(sessionToken: Long, on: Boolean, error: String, allowed: Boolean, physical: Boolean) {
        if (sessionGen.get() != sessionToken) return
        mainHandler.post {
            if (sessionGen.get() != sessionToken) return@post
            mainHandler.removeCallbacks(privacyTimeout)
            _ui.update { it.copy(privacyScreen = on, privacyPhysical = on && physical, privacyAllowed = allowed, pendingPrivacy = null, privacyNotice = error) }
        }
        if (allowed) {
            val devId = _ui.value.activeDevice?.id ?: return
            sessionCtrlExecutor.execute {
                val lockOn = _ui.value.vdisplayPref.lockOnDisconnect
                if (sessionGen.get() == sessionToken) {
                    RcNative.sendLockOnDisconnect(devId, sessionToken, lockOn)
                }
            }
        }
    }

    private fun handleLockState(sessionToken: Long, locked: Boolean, canUnlock: Boolean) {
        if (sessionGen.get() != sessionToken) return
        _ui.update {
            if (sessionGen.get() != sessionToken) it
            else it.copy(
                remoteLocked = locked,
                remoteCanUnlock = canUnlock,
                unlockBusy = if (!locked) false else it.unlockBusy,
                unlockError = if (!locked) null else it.unlockError,
            )
        }
        if (!locked) {
            autoUnlockSent = false
            pendingUnlockSave = null
            return
        }
        if (canUnlock && !autoUnlockSent) requestStoredUnlock(sessionToken, auto = true)
    }

    private fun handleUnlockResult(sessionToken: Long, ok: Boolean, reason: Int) {
        if (sessionGen.get() != sessionToken) return
        val pending = pendingUnlockSave
        pendingUnlockSave = null
        if (ok && pending != null) {
            val ctx = appContext
            if (ctx != null) {
                val (devId, secret) = pending
                viewModelScope.launch(lifecycleDispatcher) {
                    val existing = _ui.value.unlockVaultMeta[devId]
                    if (UnlockVault.save(ctx, devId, secret, isPin = false, auto = existing?.auto ?: false)) {
                        refreshUnlockMeta(ctx)
                    }
                }
            }
        }
        val msg = if (ok) {
            null
        } else {
            val en = !_ui.value.appLanguage.usesChinese()
            when (reason) {
                2 -> if (en) "Host does not support remote unlock" else "被控端未启用远程解锁"
                3 -> MobileUiStrings.securityUnlockErrorRateLimited(!en)
                4 -> if (en) "Lock screen did not respond in time" else "等待锁屏响应超时"
                5, 6 -> if (en) "Incorrect PIN or password" else "密码或 PIN 不正确，请重试"
                else -> MobileUiStrings.securityUnlockErrorFailed(!en)
            }
        }
        _ui.update {
            if (sessionGen.get() != sessionToken) it
            else it.copy(unlockBusy = false, unlockError = msg)
        }
        if (msg != null) {
            mainHandler.post { if (sessionGen.get() == sessionToken) showToast(msg) }
        }
    }

    private fun handleVdisplayPref(sessionToken: Long, prefJson: String) {
        if (sessionGen.get() != sessionToken) return
        val o = runCatching { JSONObject(prefJson) }.getOrNull() ?: return
        val pref = VdisplayPref(
            lastDisplayId = o.optString("last_display_id"),
            hasAuto = o.optBoolean("has_auto", false),
            autoMode = o.optBoolean("auto_mode", true),
            customW = o.optInt("custom_w", 1920),
            customH = o.optInt("custom_h", 1080),
            customHz = o.optInt("custom_hz", 60),
            autoPrivacy = o.optBoolean("auto_privacy", false),
            privacyOverlay = o.optBoolean("privacy_overlay", true),
            lockOnDisconnect = o.optBoolean("lock_on_disconnect", false),
            rememberMonitorDpi = o.optBoolean("remember_monitor_dpi", false),
            monitorDpi = o.optJSONObject("monitor_dpi")?.let { values ->
                values.keys().asSequence().associateWith { values.getInt(it) }
            }.orEmpty(),
        )
        _ui.update { st ->
            if (sessionGen.get() == sessionToken) maybeAutoOpenNoDisplay(st.copy(vdisplayPref = pref)) else st
        }
    }

    private fun handleRouteChanged(sessionToken: Long, relayOnly: Boolean) {
        if (sessionGen.get() != sessionToken) return
        mainHandler.post {
            if (sessionGen.get() != sessionToken) return@post
            val st = _ui.value
            val prev = st.quality
            if (prev.relayOnly != relayOnly) {
                val next = prev.copy(relayOnly = relayOnly)
                _ui.update { it.copy(quality = next) }
                val devId = st.activeDevice?.id
                if (!devId.isNullOrEmpty()) {
                    saveStream(devId, prev, next)
                }
            }
        }
    }

    override fun onVideoFrame(
        sessionToken: Long,
        codec: Int,
        key: Boolean,
        width: Int,
        height: Int,
        hostUs: Long,
        epoch: Int,
        frame: Int,
        data: ByteBuffer,
    ) {
        // The shown size follows the decoder (onOutputSizeChanged), not the
        // packet, so a new monitor's aspect never stretches the old picture.
        decoder.submitFrame(sessionToken, codec, key, width, height, data, hostUs)
    }

    private fun handleAudioState(sessionToken: Long, audioJson: String) {
        if (sessionGen.get() != sessionToken) return
        val o = runCatching { JSONObject(audioJson) }.getOrNull() ?: return
        val enabled = o.optBoolean("enabled", true)
        val volume = o.optInt("volume", 100).coerceIn(0, 100)
        val lastNonzeroVol = o.optInt("lastNonzeroVol", 100).coerceIn(1, 100)
        val channels = if (o.optInt("channels", 2) == 1) 1 else 2
        val lossless = o.optBoolean("lossless", false)
        val activeRateHz = o.optInt("activeRateHz", 48_000).coerceAtLeast(0)
        val hostVolume = o.optInt("hostVolume", 100).coerceIn(0, 100)
        val hostLastNonzeroVol = o.optInt("hostLastNonzeroVol", 100).coerceIn(1, 100)
        val next = AudioState(
            enabled = enabled,
            volume = volume,
            lastNonzeroVol = lastNonzeroVol,
            channels = channels,
            lossless = lossless,
            activeRateHz = activeRateHz,
            hostVolume = hostVolume,
            hostLastNonzeroVol = hostLastNonzeroVol,
        )
        _ui.update { it.copy(audio = next) }
        if (!enabled || volume <= 0) {
            audioPlayer.stopAndRelease()
        }
    }

    private fun refreshAudioDeviceRate() {
        val nativeRate = runCatching {
            AudioTrack.getNativeOutputSampleRate(AudioManager.STREAM_MUSIC)
        }.getOrDefault(48_000).takeIf { it > 0 } ?: 48_000
        RcNative.setAudioDeviceRate(nativeRate)
    }

    override fun onAudioPcm(sessionToken: Long, sampleRate: Int, channels: Int, pcm16: ByteBuffer) {
        val gen = audioPlayer.currentGeneration()
        if (sessionGen.get() != sessionToken) return
        val st = _ui.value
        audioPlayer.writePcm(sampleRate, channels, pcm16, gen,
            audible = appInForeground && st.sessionPhase == SessionPhase.Connected &&
                st.audio.enabled && st.audio.volume > 0)
    }

    override fun onCleared() {
        super.onCleared()
        clipboardSync?.close()
        clipboardSync = null
        // The activity is gone for good, but a session in the background goes on until the
        // engine ends it (3 minutes) or 断开 in the notification does: both then stop the
        // service without this view model. With no session left the service stops now
        // (its watcher ended with viewModelScope).
        cleared = true
        mainHandler.removeCallbacks(fullscreenQuality)
        if (SessionService.onDisconnect === serviceDisconnect) SessionService.onDisconnect = null
        if (serviceDeviceName(_ui.value) == null) {
            appContext?.let { SessionService.stopOrphaned(it) }
        }
        mainHandler.removeCallbacks(networkSettled)
        networkCallback?.let { cb ->
            val cm = appContext?.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            runCatching { cm?.unregisterNetworkCallback(cb) }
        }
        networkCallback = null
        mainHandler.removeCallbacks(privacyTimeout)
        mainHandler.removeCallbacks(launchScan)
        releaseMulticastLock()
        gamepadController?.disconnectAll()
        gamepadController?.stop()
        gamepadController = null
        audioPlayer.stopAndRelease()
        decoder.destroy()
        ioExecutor.shutdown()
        lifecycleExecutor.shutdown()
        audioExecutor.shutdown()
        sessionCtrlExecutor.shutdown()
        synchronized(visualLock) { imageExecutor.shutdown() }
    }

    private fun buildDeviceName(): String {
        val brand = Build.BRAND.orEmpty().trim()
        val model = Build.MODEL.orEmpty().trim()
        return when {
            model.startsWith(brand, ignoreCase = true) && model.isNotEmpty() -> model
            brand.isNotEmpty() && model.isNotEmpty() -> "$brand $model"
            model.isNotEmpty() -> model
            else -> "Android 手机"
        }
    }

    private fun collectNetworkEnvJson(context: Context, appVersion: String): String {
        var transport = "none"
        var hasVpn = false
        var vpnDefaultRoute: Boolean? = null
        var hasInternet = false
        val localV4 = LinkedHashSet<String>()
        val localV6 = LinkedHashSet<String>()

        fun transportOf(caps: NetworkCapabilities): String = when {
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
            caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
            else -> "other"
        }

        fun collectAddrs(props: LinkProperties?) {
            props?.linkAddresses?.forEach { la ->
                val addr = la.address
                when (addr) {
                    is Inet4Address -> {
                        if (!addr.isLoopbackAddress && !addr.isLinkLocalAddress) {
                            addr.hostAddress?.let { localV4.add(it) }
                        }
                    }
                    is Inet6Address -> {
                        if (!addr.isLoopbackAddress &&
                            !addr.isLinkLocalAddress &&
                            !addr.isSiteLocalAddress &&
                            !addr.isMulticastAddress
                        ) {
                            val b0 = addr.address.firstOrNull()?.toInt()?.and(0xFF) ?: 0
                            val isUla = (b0 and 0xFE) == 0xFC
                            if (!isUla) {
                                addr.hostAddress?.substringBefore('%')?.let { localV6.add(it) }
                            }
                        }
                    }
                }
            }
        }

        try {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            val active = cm?.activeNetwork
            val activeCaps = if (active != null) cm.getNetworkCapabilities(active) else null
            if (active != null && activeCaps != null) {
                hasInternet = activeCaps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                hasVpn = activeCaps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
                transport = transportOf(activeCaps)
                val activeProps = cm.getLinkProperties(active)
                if (hasVpn && activeProps != null) {
                    val hasZeroDefault = activeProps.routes.any { it.isDefaultRoute }
                    val slash1V4 = activeProps.routes
                        .filter { it.destination.prefixLength == 1 && it.destination.address is Inet4Address }
                        .mapNotNull { it.destination.address.hostAddress }
                        .toSet()
                    val slash1V6 = activeProps.routes
                        .filter { it.destination.prefixLength == 1 && it.destination.address is Inet6Address }
                        .mapNotNull { it.destination.address.hostAddress }
                        .toSet()
                    val hasHalfSpaceDefault =
                        (slash1V4.size >= 2) || (slash1V6.size >= 2)
                    vpnDefaultRoute = hasZeroDefault || hasHalfSpaceDefault
                }
                collectAddrs(activeProps)
                // Only inspect underlying networks when the active default network for this app
                // is itself a VPN tunnel (so we can report the physical transport & local IPs).
                // When activeNetwork is not a VPN (including split-tunnel bypass), do not mark
                // hasVpn=true or pull addresses from unrelated/connecting networks.
                if (hasVpn) {
                    @Suppress("DEPRECATION")
                    val all = runCatching { cm.allNetworks }.getOrNull().orEmpty()
                    for (net in all) {
                        val caps = cm.getNetworkCapabilities(net) ?: continue
                        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) continue
                        if (!caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)) continue
                        val props = cm.getLinkProperties(net)
                        if (props?.linkAddresses.isNullOrEmpty()) continue
                        if (transport == "none" || transport == "other") {
                            val t = transportOf(caps)
                            if (t != "other") transport = t
                        }
                        collectAddrs(props)
                    }
                }
            } else {
                // No active default network right now (offline or mid-switch while e.g. 5G is
                // still CONNECTING). Keep hasInternet=false; only peek at allNetworks to tell
                // the doctor which transport is currently connecting.
                @Suppress("DEPRECATION")
                val all = runCatching { cm?.allNetworks }.getOrNull().orEmpty()
                for (net in all) {
                    val caps = cm?.getNetworkCapabilities(net) ?: continue
                    if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) continue
                    if (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)) {
                        val t = transportOf(caps)
                        if (t != "other") {
                            transport = t
                            break
                        }
                    }
                }
            }
        } catch (e: Throwable) {
            Log.w(TAG, "collectNetworkEnvJson error: ${e.message}")
        }

        return JSONObject().apply {
            put("transport", transport)
            put("has_vpn", hasVpn)
            if (vpnDefaultRoute != null) put("vpn_default_route", vpnDefaultRoute)
            put("has_internet", hasInternet)
            put("local_v4", JSONArray(localV4.toList()))
            put("local_v6", JSONArray(localV6.toList()))
            put("device_model", buildDeviceName())
            put("android_version", Build.VERSION.RELEASE ?: Build.VERSION.SDK_INT.toString())
            put("app_version", appVersion)
            put("lang", if (fileUiChinese) "zh" else "en")
        }.toString()
    }

    private fun parseNetworkCheckReport(raw: String): NetworkCheckReport {
        val obj = JSONObject(raw)
        fun parseLevel(s: String): NetworkCheckLevel = when (s) {
            "ok" -> NetworkCheckLevel.Ok
            "info" -> NetworkCheckLevel.Info
            "warn" -> NetworkCheckLevel.Warn
            else -> NetworkCheckLevel.Error
        }
        val arr = obj.optJSONArray("checks") ?: JSONArray()
        val checks = ArrayList<NetworkCheckItem>(arr.length())
        for (i in 0 until arr.length()) {
            val item = arr.optJSONObject(i) ?: continue
            checks.add(
                NetworkCheckItem(
                    id = item.optString("id"),
                    level = parseLevel(item.optString("level")),
                    title = item.optString("title"),
                    value = item.optString("value"),
                    detail = item.optString("detail"),
                ),
            )
        }
        return NetworkCheckReport(
            ok = obj.optBoolean("ok", false),
            level = parseLevel(obj.optString("level")),
            summary = obj.optString("summary", "检测完成"),
            elapsedMs = obj.optLong("elapsed_ms", 0L),
            checks = checks,
            plainText = obj.optString("plain_text", ""),
        )
    }

    // Only cache the default LAN. Rust reads live getifaddrs for hotspot, tethering and
    // Wi-Fi under a VPN; those interfaces can disappear without a default-network callback.
    private fun collectLanBroadcastsAndSubnets(props: LinkProperties?): Pair<List<String>, List<String>> {
        val broadcasts = LinkedHashSet<String>()
        val subnets = LinkedHashSet<String>()

        fun addIpv4(addr: Inet4Address, prefix: Int) {
            if (addr.isLoopbackAddress || addr.isLinkLocalAddress) return
            val host = addr.hostAddress ?: return
            if (prefix in 1..31) {
                val ipInt = addr.address.fold(0) { acc, b -> (acc shl 8) or (b.toInt() and 0xFF) }
                val mask = (-1) shl (32 - prefix)
                val bcast = ipInt or mask.inv()
                broadcasts.add(
                    "${(bcast ushr 24) and 0xFF}.${(bcast ushr 16) and 0xFF}.${(bcast ushr 8) and 0xFF}.${bcast and 0xFF}",
                )
            }
            subnets.add("$host/$prefix")
        }

        props?.linkAddresses?.forEach { la ->
            val addr = la.address
            if (addr is Inet4Address) addIpv4(addr, la.prefixLength)
        }

        return broadcasts.toList() to subnets.toList()
    }

    companion object {
        private var imeSeq = 0L // Main thread; survives ViewModel replacement in this process.
        // The Rust queue and its staging files survive activity teardown within this process.
        @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
        private val fileIo = Dispatchers.IO.limitedParallelism(2)
        private val fileScope = kotlinx.coroutines.CoroutineScope(Dispatchers.Main.immediate + kotlinx.coroutines.SupervisorJob())
        private val sendStageDirs = mutableMapOf<String, File>()
        private val pendingPublications = mutableMapOf<String, FileTransferSnapshot>()
        private val localPublication = mutableMapOf<String, FileTransferSnapshot>()
        private val lastTransferPhases = mutableMapOf<String, String>()
        private var stagingWorkCount = 0
        private var lastTransferNotifAtMs = 0L
        private var cacheCleanup: kotlinx.coroutines.Job? = null
        private var fileOwner: WeakReference<RcViewModel>? = null
        private val fileUi get() = fileOwner?.get()?.takeIf { it.appInForeground && !it.cleared }
        internal val fileTransfers = MutableStateFlow<List<FileTransferSnapshot>>(emptyList())
        private val fileRowOrder = MutableStateFlow<List<Pair<String, String>>>(emptyList())
        private fun <T> orderedFiles(kind: String, items: StateFlow<List<T>>, id: (T) -> String) =
            combine(fileRowOrder, items) { rows, values ->
                val byId = values.associateBy(id)
                rows.mapNotNull { (type, key) -> if (type == kind) byId[key] else null }
            }.stateIn(fileScope, SharingStarted.Eagerly, emptyList())
        internal val visibleFileTransfers = orderedFiles("job", fileTransfers) { it.jobId }
        internal val transferNotification = MutableStateFlow<TransferNotificationState?>(null)
        internal val receivedTexts = MutableStateFlow<List<ReceivedText>>(emptyList())
        internal val visibleFileTexts = orderedFiles("text", receivedTexts) { it.id }
        internal val fileWork = MutableStateFlow(0)

        private const val TAG = "RcViewModel"
        internal const val SETTINGS_PREFS = "rc_settings"
        private const val HOST_MAC_PREFIX = "host_mac_"
        private const val QUALITY_PREFS = "rc_quality_prefs"
        const val MAX_NAME_LEN = 32
        private const val NETWORK_SETTLE_MS = 1000L

        // Hub live preview: about the size the TV frame shows it at, kept cheap on the
        // phone's WiFi and battery. Fullscreen switches back to the user's choice.
        private const val HUB_PREVIEW_SHORT = 720
        private const val HUB_PREVIEW_FPS = 15
        private const val HUB_PREVIEW_KBPS = 1500
    }
}

private val NON_LAN_IFACE_PREFIXES = arrayOf(
    "rmnet", "r_rmnet", "ccmni", "pdp", "wwan", "seth_lte", "clat", "v4-",
    "tun", "tap", "ppp", "wg", "tailscale", "dummy", "epdg", "ims",
)

internal fun isActiveLan(name: String?, vpn: Boolean, cellularOnly: Boolean): Boolean =
    !vpn && !cellularOnly && name != null && isLanInterfaceName(name)

/** Whether an OS interface name can carry local LAN / hotspot / USB-tether traffic. */
internal fun isLanInterfaceName(name: String): Boolean {
    val low = name.lowercase()
    if (low.isEmpty() || low == "lo") return false
    return NON_LAN_IFACE_PREFIXES.none { low.startsWith(it) }
}

internal fun deviceQualityPrefix(deviceId: String): String = "dev_${deviceId.trim()}_"

internal fun resolveSessionVirtualKbmOpen(
    prevPhase: SessionPhase,
    nextPhase: SessionPhase,
    prevOpen: Boolean,
    gamepadOpen: Boolean,
    rememberedOpen: Boolean,
): Boolean = when {
    nextPhase != SessionPhase.Connected && nextPhase != SessionPhase.Paused -> false
    nextPhase == SessionPhase.Connected &&
        prevPhase != SessionPhase.Connected &&
        prevPhase != SessionPhase.Paused &&
        !gamepadOpen &&
        rememberedOpen -> true
    else -> prevOpen
}
