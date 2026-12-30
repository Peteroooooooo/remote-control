package com.rc.android.nativebridge

import android.util.Log
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.json.JSONObject

interface NativeCallback {
    fun onStatePatch(domainId: Int, json: String)
    fun onBinary(sessionToken: Long, kind: Int, metaJson: String, data: ByteArray)
    fun onCursorPos(sessionToken: Long, xNorm: Float, yNorm: Float, visible: Boolean)
    /** Borrowed native memory: read only, never retain after returning. */
    fun onVideoFrame(
        sessionToken: Long,
        codec: Int,
        key: Boolean,
        width: Int,
        height: Int,
        hostUs: Long,
        epoch: Int,
        frame: Int,
        data: ByteBuffer,
    )
    /** Borrowed native memory: read only, never retain after returning. */
    fun onAudioPcm(sessionToken: Long, sampleRate: Int, channels: Int, pcm16: ByteBuffer)
}

/** Android's JSONObject turns unsigned values above Long.MAX_VALUE into lossy doubles. */
internal fun extractJsonU64(json: String, key: String): ULong? {
    val pattern = "\"$key\"\\s*:\\s*(\\d+)"
    return Regex(pattern).find(json)?.groupValues?.get(1)?.toULongOrNull()
}

object RcNative {
    init {
        System.loadLibrary("rc_android")
    }

    const val RC_OK = 0

    const val DOMAIN_DEVICES = 1
    const val DOMAIN_SESSION = 2
    const val DOMAIN_STREAM_INFO = 3
    const val DOMAIN_MONITORS = 4
    const val DOMAIN_WINDOWS = 5
    const val DOMAIN_STATS = 6
    const val DOMAIN_HINT = 7
    const val DOMAIN_NOTICE = 8
    const val DOMAIN_CURSOR = 9
    const val DOMAIN_AUDIO = 10
    const val DOMAIN_VDISPLAY = 11
    const val DOMAIN_SECURITY = 12
    const val DOMAIN_FILES = 13
    const val DOMAIN_INPUT = 14

    const val BIN_APP_ICON = 1
    const val BIN_WINDOW_THUMB = 2
    const val BIN_CURSOR_SHAPE = 3
    const val BIN_CLIPBOARD = 4

    const val MOUSE_MOVE = 0
    const val MOUSE_BUTTON_DOWN = 1
    const val MOUSE_BUTTON_UP = 2
    const val MOUSE_WHEEL_V = 3
    const val MOUSE_WHEEL_H = 4
    const val MOUSE_DELTA = 5

    const val IME_PROBE = 1
    const val IME_FINALIZE = 5
    const val IME_SEND_DRAFT = 8
    const val IME_SEND_DRAFT_ENTER = 9

    const val MEDIA_KEYFRAME_REQUEST = 0
    const val MEDIA_FALLBACK_H264 = 1
    const val MEDIA_HEVC_SUPPORT = 2
    const val MEDIA_AUDIO_OPEN = 8
    const val MEDIA_AUDIO_CONSUMED = 9
    const val MEDIA_AUDIO_CLOSE = 10
    const val MEDIA_AUDIO_DISCARDED = 11

    const val WIN_WATCH_OFF = 0
    const val WIN_WATCH_FULL = 2

    // ---- JNI entry points ----

    /** [appContext]: the application context; iroh reads the system DNS servers through it. */
    external fun nativeInit(
        appContext: android.content.Context,
        filesDir: String,
        deviceName: String,
        lang: String,
        callback: NativeCallback,
    ): String

    external fun dispatchJson(reqJson: String): String

    external fun nativeFeedTouch(token: Long, words: IntArray, nowMs: Long): Int
    external fun nativeFeedStylus(
        token: Long,
        phase: Int,
        x: Int,
        y: Int,
        pressure: Int,
        tiltX: Int,
        tiltY: Int,
        flags: Int,
        nowMs: Long,
    ): Int
    external fun nativeFeedMouse(
        token: Long,
        kind: Int,
        x: Int,
        y: Int,
        buttons: Int,
        dx: Int,
        dy: Int,
        nowMs: Long,
    ): Int
    external fun nativeFeedKey(token: Long, scan: Int, down: Boolean): Int
    external fun nativeFeedText(token: Long, text: String): Int
    external fun nativeFeedGyro(token: Long, gx: Float, gy: Float, gz: Float, dt: Float, rotation: Int): Int
    external fun dockIconLayout(argb: IntArray, width: Int, height: Int, canvas: Int, rects: FloatArray): Boolean

    fun setMouseGyro(token: Long, enabled: Boolean, sensitivity: Float) = commandOk("set_gyro") {
        put("token", token.toRpcU64())
        put("mode", if (enabled) "mouse" else "off")
        put("sensitivity", sensitivity.toDouble())
    }
    external fun nativeFeedGamepad(
        token: Long,
        slot: Int,
        activeMask: Int,
        buttons: Int,
        lt: Int,
        rt: Int,
        lx: Int,
        ly: Int,
        rx: Int,
        ry: Int,
    ): Int
    /** On success: scale/panX/panY in outFloats; haptics/vsync/deadlineMs in outLongs. */
    external fun nativeTickFrame(token: Long, nowMs: Long, outFloats: FloatArray, outLongs: LongArray): Int
    external fun nativeImeEvent(token: Long, kind: Int, payload: ByteArray): Int
    external fun nativeSendClipboard(token: Long, mimeKind: Int, data: ByteArray, manual: Boolean): Int
    external fun nativeReportMedia(token: Long, kind: Int, ptsOrRate: Long, w: Int, h: Int): Int

    // ---- Low-frequency RPC commands (routed via dispatchJson) ----

    fun setBroadcasts(csv: String) = command("set_broadcasts") { put("csv", csv) }
    fun setLocalSubnets(csv: String) = command("set_local_subnets") { put("csv", csv) }
    fun setDeviceName(name: String) = command("set_device_name") { put("name", name) }
    fun setLanguage(lang: String) = command("set_language") { put("lang", lang) }
    fun sendFiles(payload: String): Boolean = commandOk("send_files") { put("payload", payload) }
    fun sendFileText(payload: String): Boolean = commandOk("send_file_text") { put("payload", payload) }
    fun cancelFileTransfer(payload: String): Boolean = commandOk("cancel_file_transfer") { put("payload", payload) }
    fun retryFileTransfer(payload: String): Boolean = commandOk("retry_file_transfer") { put("payload", payload) }
    fun openFileTransferDir() = command("open_file_transfer_dir")
    /** Hardware form factor: 3 = phone, 4 = tablet. */
    fun setSelfForm(form: Int) = command("set_self_form") { put("form", form.coerceIn(0, 255)) }
    fun renameDevice(idHex: String, alias: String) = deviceCommand("rename_device", idHex) { put("alias", alias) }
    fun triggerScan() = command("trigger_scan")
    fun networkChanged() = command("network_changed")
    internal val rooms = EasyTierRooms(::dispatchJson)
    fun setEasyTier(code: String): Boolean = commandOk("set_easytier") { put("code", code) }
    fun setPublicRelays(enabled: Boolean) = command("set_public_relays") { put("enabled", enabled) }
    fun setOwnRelayEnabled(url: String, enabled: Boolean) = command("set_own_relay_enabled") {
        put("url", url)
        put("enabled", enabled)
    }
    fun setPrimaryRelay(url: String) = command("set_primary_relay") { put("url", url) }
    fun removeOwnRelay(url: String) = command("remove_own_relay") { put("url", url) }
    fun undoRemoveOwnRelay(url: String) = command("undo_remove_own_relay") { put("url", url) }
    fun claimOwnRelay(code: String) = dispatch("claim_own_relay") { put("code", code) }
    fun probeOwnRelays(watch: Boolean?) = command("probe_own_relays") { if (watch != null) put("watch", watch) }
    fun onForeground() = command("on_foreground")
    fun onBackground() = command("on_background")
    fun pasteCode(text: String): String =
        dispatchJson(JSONObject().put("op", "paste_code").put("text", text).toString())
    fun connect(
        idHex: String,
        fitW: Int,
        fitH: Int,
        fps: Int,
        relayOnly: Boolean,
        relayTcp: Boolean,
        screenW: Int,
        screenH: Int,
        screenHz: Int,
        sessionToken: Long,
    ): String {
        val reply = dispatch("connect") {
            put("id", idHex)
            put("fit_w", fitW.coerceIn(0, 65535))
            put("fit_h", fitH.coerceIn(0, 65535))
            put("fps", fps.coerceIn(0, 120))
            put("relay_only", relayOnly)
            put("relay_tcp", relayTcp)
            put("screen_w", screenW.coerceIn(0, 65535))
            put("screen_h", screenH.coerceIn(0, 65535))
            put("screen_hz", screenHz.coerceIn(0, 65535))
            put("watch_windows", WIN_WATCH_FULL)
            put("token", sessionToken.toRpcU64())
        }
        return if (reply.optBoolean("ok", false)) "" else reply.optString("error", "connect failed")
    }
    fun setRelayOnly(relayOnly: Boolean) = command("set_relay_only") { put("relay_only", relayOnly) }
    fun setRelayTcp(relayTcp: Boolean) = command("set_relay_tcp") { put("relay_tcp", relayTcp) }
    fun disconnect() = command("disconnect")
    fun selectMonitor(index: Int) = command("select_monitor") { put("index", index.coerceIn(0, 255)) }
    fun setMonitorDpi(monitorId: String, dpiPercent: Int) = command("set_monitor_dpi") {
        put("id", monitorId)
        put("dpi", dpiPercent.coerceIn(0, 65535))
    }
    fun setRememberMonitorDpi(idHex: String, sessionToken: Long, enabled: Boolean) =
        deviceCommand("set_remember_monitor_dpi", idHex) {
            put("token", sessionToken.toRpcU64())
            put("enabled", enabled)
        }
    fun focusWindow(hwnd: Long) = command("focus_window") { put("hwnd", hwnd.toRpcU64()) }
    fun moveWindowToMonitor(hwnd: Long, monitor: Int) = command("move_window_to_monitor") {
        put("hwnd", hwnd.toRpcU64())
        put("monitor", monitor.coerceIn(0, 255))
    }
    fun createVirtualDisplay(
        idHex: String,
        followController: Boolean,
        width: Int,
        height: Int,
        hz: Int,
        markHasAuto: Boolean,
        isAutoKind: Boolean,
    ) = deviceCommand("create_virtual_display", idHex) {
        put("follow_controller", followController)
        put("width", width.coerceIn(0, 65535))
        put("height", height.coerceIn(0, 65535))
        put("hz", hz.coerceIn(0, 65535))
        put("mark_has_auto", markHasAuto)
        put("is_auto_kind", isAutoKind)
    }
    fun closeVirtualDisplay(id: String) = command("close_virtual_display") { put("id", id) }
    fun setVirtualMain(on: Boolean, width: Int, height: Int, hz: Int) = command("set_virtual_main") {
        put("on", on)
        put("width", width.coerceIn(0, 65535))
        put("height", height.coerceIn(0, 65535))
        put("hz", hz.coerceIn(0, 65535))
    }
    fun installVirtualDisplayDriver() = command("install_virtual_display_driver")
    fun installGamepadDriver() = command("install_gamepad_driver")
    fun setPrivacyScreen(on: Boolean) = command("set_privacy_screen") { put("on", on) }
    fun setAutoPrivacy(idHex: String, sessionToken: Long, on: Boolean) =
        deviceCommand("set_auto_privacy", idHex) {
            put("token", sessionToken.toRpcU64())
            put("on", on)
        }
    fun setPrivacyOverlay(idHex: String, sessionToken: Long, overlay: Boolean) =
        deviceCommand("set_privacy_overlay", idHex) {
            put("token", sessionToken.toRpcU64())
            put("overlay", overlay)
        }
    fun setLockOnDisconnect(idHex: String, sessionToken: Long, on: Boolean) =
        deviceCommand("set_lock_on_disconnect", idHex) {
            put("token", sessionToken.toRpcU64())
            put("on", on)
        }
    fun sendLockOnDisconnect(idHex: String, sessionToken: Long, on: Boolean) =
        deviceCommand("send_lock_on_disconnect", idHex) {
            put("token", sessionToken.toRpcU64())
            put("on", on)
        }
    fun setWatchWindows(mode: Int) = command("set_watch_windows") { put("mode", mode.coerceIn(0, 2)) }
    fun setQuality(
        fitW: Int,
        fitH: Int,
        shortSide: Int,
        fps: Int,
        kbps: Int,
        yuv444: Boolean,
        autoFps: Boolean,
    ) = command("set_quality") {
        put("fit_w", fitW.coerceIn(0, 65535))
        put("fit_h", fitH.coerceIn(0, 65535))
        put("short_side", shortSide.coerceIn(0, 65535))
        put("fps", fps.coerceIn(0, 255))
        put("kbps", kbps.coerceAtLeast(0))
        put("yuv444", yuv444)
        put("auto_fps", autoFps)
    }
    fun sendUnlock(secret: String, isPin: Boolean, auto: Boolean) = command("send_unlock") {
        put("secret", secret)
        put("is_pin", isPin)
        put("auto", auto)
    }
    fun releaseAll() = command("release_all")
    fun clipboardApplied(sessionToken: Long, fingerprint: ULong) = command("clipboard_applied") {
        put("token", sessionToken.toRpcU64())
        put("fingerprint", fingerprint.toString().toBigInteger())
    }
    fun rememberDevice(idHex: String) = deviceCommand("remember_device", idHex)
    fun forgetDevice(idHex: String) = deviceCommand("forget_device", idHex)
    fun agreeRemember(idHex: String) = deviceCommand("respond_remember", idHex) { put("accept", true) }
    fun refuseRemember(idHex: String) = deviceCommand("respond_remember", idHex) { put("accept", false) }
    fun cancelRemember(idHex: String) = deviceCommand("cancel_remember", idHex)
    fun retryDevice(idHex: String) = deviceCommand("retry_device", idHex)
    fun diagnoseNetwork(netInfoJson: String): String {
        val reply = dispatch("diagnose_network") {
            put("net_info_json", netInfoJson)
            put("platform", "android")
        }
        check(reply.optBoolean("ok", false)) { reply.optString("error", "diagnose_network failed") }
        return reply.getJSONObject("report").toString()
    }
    fun setAudioDeviceRate(rateHz: Int) = command("set_audio_device_rate") { put("rate_hz", rateHz) }
    fun toggleAudioEnabled() = command("toggle_audio_enabled")
    fun setAudioVolume(volume: Int, commit: Boolean) = command("set_audio_volume") {
        put("volume", volume)
        put("commit", commit)
    }
    fun setAudioOptions(lossless: Boolean, channels: Int) = command("set_audio_options") {
        put("lossless", lossless)
        put("channels", channels)
    }
    fun setHostAudioVolume(volume: Int, commit: Boolean) = command("set_host_audio_volume") {
        put("volume", volume)
        put("commit", commit)
    }
    fun toggleHostAudioMute() = command("toggle_host_audio_mute")

    // ---- Zero-JSON hot-path helpers ----

    fun setHevcSupported(supported: Boolean) {
        nativeReportMedia(0L, MEDIA_HEVC_SUPPORT, if (supported) 1L else 0L, 0, 0)
    }
    fun fallbackToH264(sessionToken: Long): Boolean =
        nativeReportMedia(sessionToken, MEDIA_FALLBACK_H264, 0L, 0, 0) == RC_OK
    fun requestKeyframe(sessionToken: Long) {
        nativeReportMedia(sessionToken, MEDIA_KEYFRAME_REQUEST, 0L, 0, 0)
    }
    fun imeTap(token: Long, kind: Int, seq: Long, x: Float, y: Float): Boolean {
        val buf = ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(seq.toInt()).putFloat(x).putFloat(y).array()
        return nativeImeEvent(token, kind, buf) == RC_OK
    }



    fun imeEdit(token: Long, generation: Long, kind: Int, text: String = ""): Boolean {
        val bytes = text.toByteArray(Charsets.UTF_8)
        return nativeImeEvent(token, kind, ByteBuffer.allocate(8 + bytes.size).order(ByteOrder.LITTLE_ENDIAN)
            .putLong(generation).put(bytes).array()) == RC_OK
    }

    external fun imeLift(x: Float, y: Float, height: Float, bottom: Int, margin: Float, hasBar: Boolean,
                         left: Float, top: Float, right: Float, barBottom: Float): Float

    // Preserve the old JNI jlong -> u64 bit pattern as an unquoted JSON integer.
    private fun Long.toRpcU64() = toULong().toString().toBigInteger()

    internal fun dispatch(op: String, fields: JSONObject.() -> Unit = {}): JSONObject {
        val request = JSONObject().put("op", op).apply(fields)
        return JSONObject(dispatchJson(request.toString()))
    }

    private fun commandOk(op: String, fields: JSONObject.() -> Unit = {}): Boolean {
        val reply = dispatch(op, fields)
        val ok = reply.optBoolean("ok", false)
        if (!ok) Log.w("RcNative", "$op: ${reply.optString("error")}")
        return ok
    }

    private fun deviceCommand(op: String, id: String, fields: JSONObject.() -> Unit = {}) =
        command(op) {
            put("id", id)
            fields()
        }

    private fun command(op: String, fields: JSONObject.() -> Unit = {}) {
        commandOk(op, fields)
    }
}
